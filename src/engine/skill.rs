//! Skill Model v2: what TypeCoach believes about your hands, updated after every lesson.
//!
//! For every key and every transition (bigram, Space included) we keep:
//! - **Timing** as an exponentially weighted mean and variance of the
//!   *difficulty-adjusted log interval*: `ln(iki_ms) - biomech::effect(prev, cur)`.
//!   Subtracting the physics first means a pinky reach is not mistaken for a weakness.
//! - **Accuracy** as Beta-distribution counts (decayed hits and misses).
//! - **Memory** (spaced repetition): a stability in days and the last review date.
//!
//! "Shrinkage": an item with few samples is pulled towards "exactly as expected for
//! you" (residual 0); with many samples its own data wins. This replaces v1's fixed
//! 25-sample confidence ramp and gives an honest uncertainty for every estimate.
//!
//! Memory is updated at most once per item per calendar day (a "review"), never per
//! keystroke. That is the fix for the v1 bug where one long afternoon pushed 13 keys
//! to the 45-day stability cap (Phase 0 audit #2).

use crate::engine::biomech;
use crate::layout::{category_of, curriculum_keys, unlock_key, Scope};
use crate::model::GoalMix;
use crate::session::{AlignOp, TypingSession};
use crate::text::corpus::goal_freq;
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Per-sample forgetting for timing (effective memory about 50 samples).
const TIMING_LAMBDA: f64 = 0.98;
/// Per-attempt forgetting for accuracy (effective memory about 100 attempts).
const ACC_LAMBDA: f64 = 0.99;
/// Calendar half-life: skills not practised for 21 days count half as much evidence.
const HALF_LIFE_DAYS: f64 = 21.0;
/// Prior strength (pseudo-samples) for the timing residual.
pub const K0: f64 = 4.0;
/// Prior spread of an item's adjusted log interval.
const PRIOR_SD: f64 = 0.30;
/// Accuracy prior: Beta(9.6, 0.4) = "96% accurate, worth 10 attempts of evidence".
const ACC_PRIOR_HITS: f64 = 9.6;
const ACC_PRIOR_MISSES: f64 = 0.4;
/// Prior cost of fixing one error (Backspace + retype), until measured.
pub const DEFAULT_CORRECTION_MS: f64 = 450.0;

/// Statistics for one key or transition.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ItemStat {
    /// Decayed number of timing samples.
    pub n: f64,
    /// Weighted mean of the adjusted log interval.
    pub mean: f64,
    /// Weighted sum of squared deviations (variance = m2 / n).
    pub m2: f64,
    pub hits: f64,
    pub misses: f64,
    /// Lifetime counts (never decayed), for display and unlock gates.
    pub samples: u64,
    pub attempts: u64,
    /// Spaced-repetition stability in days (0 = never reviewed).
    pub stability: f64,
    pub last_review: Option<DateTime<Utc>>,
    pub last_seen: Option<DateTime<Utc>>,
    #[serde(default)]
    pub reviews: u32,
}

impl ItemStat {
    fn age_out(&mut self, now: DateTime<Utc>) {
        if let Some(seen) = self.last_seen {
            let days = (now - seen).num_seconds().max(0) as f64 / 86_400.0;
            if days > 0.5 {
                let f = 0.5f64.powf(days / HALF_LIFE_DAYS);
                self.n *= f;
                self.m2 *= f;
                self.hits *= f;
                self.misses *= f;
            }
        }
    }

    /// Weighted Welford update: a numerically stable running mean/variance where old
    /// samples fade by `TIMING_LAMBDA` each time a new one arrives.
    pub fn observe_time(&mut self, x: f64) {
        let n_new = TIMING_LAMBDA * self.n + 1.0;
        let delta = x - self.mean;
        let mean_new = self.mean + delta / n_new;
        self.m2 = TIMING_LAMBDA * self.m2 + delta * (x - mean_new);
        self.mean = mean_new;
        self.n = n_new;
        self.samples += 1;
    }

    pub fn observe_hit(&mut self, hit: bool) {
        self.hits = ACC_LAMBDA * self.hits + f64::from(u8::from(hit));
        self.misses = ACC_LAMBDA * self.misses + f64::from(u8::from(!hit));
        self.attempts += 1;
    }

    /// Posterior mean residual (log scale) relative to your base: >0 means slower than
    /// the physics predicts for you. Shrunk towards 0 when evidence is thin.
    pub fn residual(&self, base: f64) -> f64 {
        if self.n <= 0.0 {
            return 0.0;
        }
        self.n * (self.mean - base) / (self.n + K0)
    }

    /// Posterior standard deviation of the residual (uncertainty of our estimate).
    pub fn residual_sd(&self) -> f64 {
        let var = (self.m2.max(0.0) + K0 * PRIOR_SD * PRIOR_SD) / (self.n + K0);
        (var / (self.n + K0)).sqrt()
    }

    /// Posterior mean error probability.
    pub fn error_rate(&self) -> f64 {
        (self.misses + ACC_PRIOR_MISSES) / (self.hits + self.misses + ACC_PRIOR_HITS + ACC_PRIOR_MISSES)
    }

    pub fn accuracy(&self) -> f64 {
        1.0 - self.error_rate()
    }

    /// Probability you would still type this as well today (forgetting curve).
    /// Items never reviewed have nothing to forget yet (1.0).
    pub fn retrievability(&self, now: DateTime<Utc>) -> f64 {
        match self.last_review {
            Some(last) if self.stability > 0.0 => {
                let days = (now - last).num_seconds().max(0) as f64 / 86_400.0;
                (-days / self.stability).exp()
            }
            _ => 1.0,
        }
    }

    pub fn is_due(&self, now: DateTime<Utc>) -> bool {
        self.stability > 0.0 && self.retrievability(now) < 0.85
    }
}

/// Everything v2 knows about the user's typing. Lives inside `UserProfile.skill`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillModel {
    pub keys: BTreeMap<char, ItemStat>,
    pub bigrams: BTreeMap<String, ItemStat>,
    /// Decaying substitution counts, keyed `"expected>typed"`.
    pub confusions: BTreeMap<String, f64>,
    /// Unlocked curriculum keys (lowercase letters, digits, symbols; never Space).
    pub unlocked: BTreeSet<char>,
    /// Unlock history in order (newest last).
    pub unlock_log: Vec<(char, DateTime<Utc>)>,
    /// Your overall adjusted log interval: the "par" every item is compared with.
    pub base: Option<f64>,
    pub base_n: f64,
    /// Measured average cost of one corrected error, in ms.
    pub correction_ms: Option<f64>,
    /// Share of a lesson spent on targeted items (controlled by recent accuracy).
    pub focus_density: f64,
    /// Accuracy of the last few steering lessons (for the controller).
    pub recent_accuracy: Vec<f64>,
    pub lessons: u32,
    /// True once v1 data has been folded in (so migration never runs twice).
    pub migrated_v1: bool,
    /// Real lesson time divided by the time the model predicted for the same text
    /// (moving average). Per-key timings leave out hesitations, reading and the odd slow
    /// key, so without this the projection was about 20 WPM too optimistic.
    #[serde(default)]
    pub time_factor: Option<f64>,
}

impl Default for SkillModel {
    fn default() -> Self {
        Self {
            keys: BTreeMap::new(),
            bigrams: BTreeMap::new(),
            confusions: BTreeMap::new(),
            unlocked: BTreeSet::new(),
            unlock_log: Vec::new(),
            base: None,
            base_n: 0.0,
            correction_ms: None,
            focus_density: 0.35,
            recent_accuracy: Vec::new(),
            lessons: 0,
            migrated_v1: false,
            time_factor: None,
        }
    }
}

/// Default "par" for a brand-new user: ln(240 ms) ≈ 50 WPM.
pub const DEFAULT_BASE: f64 = 5.48;

/// What one lesson changed, for the result screen.
#[derive(Debug, Clone, Serialize, Default)]
pub struct LessonUpdate {
    pub unlocked: Option<char>,
    pub reviewed: Vec<String>,
    pub density_before: f64,
    pub density_after: f64,
}

pub fn bigram_key(a: char, b: char) -> String {
    let mut s = String::with_capacity(2);
    s.push(a);
    s.push(b);
    s
}

impl SkillModel {
    pub fn base(&self) -> f64 {
        self.base.unwrap_or(DEFAULT_BASE)
    }

    pub fn correction_cost(&self) -> f64 {
        self.correction_ms.unwrap_or(DEFAULT_CORRECTION_MS)
    }

    pub fn time_factor(&self) -> f64 {
        self.time_factor.unwrap_or(1.0)
    }

    /// Learns from one lesson how far reality is from the model's prediction.
    pub fn observe_total_time(&mut self, predicted_ms: f64, actual_ms: f64) {
        if predicted_ms <= 0.0 || actual_ms <= 0.0 {
            return;
        }
        let ratio = (actual_ms / predicted_ms).clamp(0.7, 2.5);
        let old = self.time_factor.unwrap_or(ratio);
        self.time_factor = Some(old + 0.15 * (ratio - old));
    }

    /// True once every letter is unlocked, which is when real sentences become possible.
    pub fn alphabet_complete(&self) -> bool {
        ('a'..='z').all(|c| self.unlocked.contains(&c))
    }

    /// Characters a generated lesson may contain. While the alphabet is incomplete: the
    /// unlocked keys, Space, and capitals of unlocked letters once 18 keys are unlocked
    /// (the "Shift milestone"). With the full alphabet: everything, because real text
    /// uses every key. From then on "unlocked" means "may be targeted".
    pub fn allowed_chars(&self) -> BTreeSet<char> {
        if self.alphabet_complete() {
            return (' '..='~').collect();
        }
        let mut out: BTreeSet<char> = self.unlocked.clone();
        out.insert(' ');
        if self.unlocked.len() >= 18 {
            for c in self.unlocked.iter().filter(|c| c.is_ascii_lowercase()) {
                out.insert(c.to_ascii_uppercase());
            }
        }
        out
    }

    /// Makes sure a brand-new model has its starter keys.
    pub fn ensure_started(&mut self, goal: &GoalMix, now: DateTime<Utc>) {
        if self.unlocked.is_empty() {
            for ch in unlock_order(goal).into_iter().take(6) {
                self.unlock(ch, now);
            }
        }
    }

    pub fn unlock(&mut self, ch: char, now: DateTime<Utc>) {
        if self.unlocked.insert(ch) {
            self.unlock_log.push((ch, now));
        }
    }

    /// Opening a scope with nothing unlocked in it unlocks that scope's first key, so
    /// "practise numbers" always works without waiting for the global curriculum.
    pub fn ensure_scope_open(&mut self, scope: Scope, goal: &GoalMix, now: DateTime<Utc>) {
        if scope == Scope::All || self.unlocked.iter().any(|&c| scope.contains(c)) {
            return;
        }
        if let Some(first) = unlock_order(goal).into_iter().find(|&c| scope.contains(c)) {
            self.unlock(first, now);
        }
    }

    /// Folds one finished lesson into the model and returns what changed.
    pub fn observe_lesson(
        &mut self,
        session: &TypingSession,
        goal: &GoalMix,
        steer: bool,
        now: DateTime<Utc>,
    ) -> LessonUpdate {
        // Per-lesson tallies for the once-a-day memory review.
        #[derive(Default)]
        struct Tally {
            hits: u32,
            misses: u32,
            resid_sum: f64,
            resid_n: u32,
        }
        let mut tallies: HashMap<String, Tally> = HashMap::new();

        // Fade evidence for items not seen for a while (calendar decay) before adding.
        for st in self.keys.values_mut().chain(self.bigrams.values_mut()) {
            st.age_out(now);
        }

        let ks = session.keystrokes();
        // 1. Timing from clean keystrokes only.
        for k in ks.iter().filter(|k| k.is_clean_timing()) {
            let (Some(cur), Some(prev), Some(iki)) = (k.expected, k.prev, k.iki_ms) else {
                continue;
            };
            let x = iki.max(15.0).ln() - biomech::effect(Some(prev), cur);
            // Global base: slowly moving average of every adjusted sample.
            let n_new = 0.998 * self.base_n + 1.0;
            let b = self.base();
            self.base = Some(b + (x - b) / n_new);
            self.base_n = n_new;

            let key = self.keys.entry(cur).or_default();
            key.observe_time(x);
            key.last_seen = Some(now);
            let bg = self.bigrams.entry(bigram_key(prev, cur)).or_default();
            bg.observe_time(x);
            bg.last_seen = Some(now);
            let base = self.base();
            for name in [cur.to_string(), bigram_key(prev, cur)] {
                let t = tallies.entry(name).or_default();
                t.resid_sum += x - base;
                t.resid_n += 1;
            }
        }

        // 2. Transition accuracy from keystrokes; corrected typos count as misses.
        for k in ks {
            // A letter where a space belonged ("ofthe") is a missed Space. Keystrokes past
            // the end of a word have no expected character, so count it here.
            if k.expected.is_none() && k.primary_error {
                self.keys.entry(' ').or_default().observe_hit(false);
            }
            let (Some(cur), Some(prev)) = (k.expected, k.prev) else { continue };
            if k.correct && !k.after_correction {
                self.bigrams.entry(bigram_key(prev, cur)).or_default().observe_hit(true);
            } else if k.primary_error {
                self.bigrams.entry(bigram_key(prev, cur)).or_default().observe_hit(false);
                tallies.entry(bigram_key(prev, cur)).or_default().misses += 1;
            }
            // Corrected primary errors: the committed word hides them, so count here.
            if k.primary_error && k.corrected && k.typed != ' ' && cur != ' ' {
                let st = self.keys.entry(cur).or_default();
                st.observe_hit(false);
                tallies.entry(cur.to_string()).or_default().misses += 1;
                *self.confusions.entry(format!("{}>{}", cur, k.typed)).or_insert(0.0) += 1.0;
            }
            if cur == ' ' && k.typed == ' ' && k.correct {
                self.keys.entry(' ').or_default().observe_hit(true);
            }
        }

        // 3. Key accuracy from the committed-word alignment (no cascade errors).
        for w in session.word_results() {
            for op in &w.ops {
                match *op {
                    AlignOp::Match(c) => {
                        self.keys.entry(c).or_default().observe_hit(true);
                        tallies.entry(c.to_string()).or_default().hits += 1;
                    }
                    AlignOp::Substitute(e, t) => {
                        self.keys.entry(e).or_default().observe_hit(false);
                        tallies.entry(e.to_string()).or_default().misses += 1;
                        if t != ' ' {
                            *self.confusions.entry(format!("{}>{}", e, t)).or_insert(0.0) += 1.0;
                        }
                    }
                    AlignOp::Omit(e) => {
                        self.keys.entry(e).or_default().observe_hit(false);
                        tallies.entry(e.to_string()).or_default().misses += 1;
                    }
                    AlignOp::Transpose(a, b) => {
                        self.bigrams.entry(bigram_key(a, b)).or_default().observe_hit(false);
                        tallies.entry(bigram_key(a, b)).or_default().misses += 1;
                    }
                    AlignOp::Insert(_) => {}
                }
            }
        }
        // Confusions fade so old habits you have fixed stop dominating.
        for v in self.confusions.values_mut() {
            *v *= 0.97;
        }
        self.confusions.retain(|_, v| *v >= 0.25);

        // 4. Correction cost: time from a typo to the next accepted correct key.
        for (i, k) in ks.iter().enumerate() {
            if !(k.primary_error && k.corrected) {
                continue;
            }
            if let Some(next) = ks[i + 1..].iter().find(|n| n.correct && n.after_correction) {
                let cost = (next.t_ms - k.t_ms).clamp(100.0, 3000.0);
                let c = self.correction_cost();
                self.correction_ms = Some(c + 0.1 * (cost - c));
            }
        }

        // 5. Spaced-repetition reviews (at most once per item per local day).
        let mut reviewed = Vec::new();
        let today = now.with_timezone(&Local).date_naive();
        for (name, t) in &tallies {
            let attempts = t.hits + t.misses;
            if attempts < 3 && t.resid_n < 3 {
                continue;
            }
            let st = if name.chars().count() == 1 {
                self.keys.get_mut(&name.chars().next().unwrap_or(' '))
            } else {
                self.bigrams.get_mut(name)
            };
            let Some(st) = st else { continue };
            st.last_seen = Some(now);
            if st.last_review.map(|d| d.with_timezone(&Local).date_naive()) == Some(today) {
                continue;
            }
            let acc = if attempts == 0 { 1.0 } else { t.hits as f64 / attempts as f64 };
            let resid = if t.resid_n == 0 { 0.0 } else { t.resid_sum / t.resid_n as f64 };
            review(st, acc >= 0.9 && resid <= 0.30, now);
            reviewed.push(name.clone());
        }
        reviewed.sort();

        // 6. Controller and curriculum.
        let density_before = self.focus_density;
        if steer {
            let acc = crate::metrics::compute(session).accuracy_pct / 100.0;
            self.recent_accuracy.push(acc);
            if self.recent_accuracy.len() > 3 {
                self.recent_accuracy.remove(0);
            }
            if self.recent_accuracy.len() >= 2 {
                let m = self.recent_accuracy.iter().sum::<f64>() / self.recent_accuracy.len() as f64;
                // Dead band 94-97%: inside it, hold (hysteresis against noise).
                if m < 0.94 {
                    self.focus_density = (self.focus_density - 0.05).max(0.15);
                } else if m > 0.97 {
                    self.focus_density = (self.focus_density + 0.05).min(0.60);
                }
            }
        }
        let unlocked = self.try_unlock_next(goal, now);
        self.lessons += 1;

        LessonUpdate {
            unlocked,
            reviewed,
            density_before,
            density_after: self.focus_density,
        }
    }

    /// The most recently unlocked key that is still in the curriculum.
    pub fn newest_key(&self) -> Option<char> {
        self.unlock_log.iter().rev().map(|(c, _)| *c).find(|c| self.unlocked.contains(c))
    }

    /// Progress (0..1) of the newest key towards unlocking the next one, plus the
    /// next key. Gates: 30 attempts (12 for digits and symbols, which are rare in real
    /// text), 93% accuracy, residual <= 0.35 (at most ~40% slower than par), and every
    /// practised unlocked key at least 85% accurate.
    pub fn unlock_progress(&self, goal: &GoalMix) -> (f64, Option<char>) {
        let next = unlock_order(goal).into_iter().find(|c| !self.unlocked.contains(c));
        let Some(next) = next else { return (1.0, None) };
        let Some(newest) = self.newest_key() else { return (1.0, Some(next)) };
        let base = self.base();
        let st = self.keys.get(&newest).cloned().unwrap_or_default();
        let gate = if newest.is_ascii_alphabetic() { 30 } else { 12 };
        let attempts_p = (st.attempts as f64 / gate as f64).min(1.0);
        let acc_p = ((st.accuracy() - 0.80) / 0.13).clamp(0.0, 1.0);
        let resid = st.residual(base);
        let speed_p = if resid <= 0.35 { 1.0 } else { (1.0 - (resid - 0.35) / 0.65).clamp(0.0, 1.0) };
        let floor_ok = self
            .unlocked
            .iter()
            .filter_map(|c| self.keys.get(c))
            .filter(|s| s.attempts >= 15)
            .all(|s| s.accuracy() >= 0.85);
        let ready = st.attempts >= gate && st.accuracy() >= 0.93 && resid <= 0.35 && floor_ok;
        if ready {
            (1.0, Some(next))
        } else {
            let p = (attempts_p + acc_p + speed_p) / 3.0;
            (p.min(0.99) * if floor_ok { 1.0 } else { 0.8 }, Some(next))
        }
    }

    fn try_unlock_next(&mut self, goal: &GoalMix, now: DateTime<Utc>) -> Option<char> {
        let (p, next) = self.unlock_progress(goal);
        match next {
            Some(ch) if p >= 1.0 => {
                self.unlock(ch, now);
                Some(ch)
            }
            _ => None,
        }
    }
}

/// FSRS-lite memory update. Reviewing after a longer gap (lower retrievability R)
/// grows stability more: that is the spacing effect in one line.
pub fn review(st: &mut ItemStat, good: bool, now: DateTime<Utc>) {
    if st.stability <= 0.0 {
        st.stability = if good { 1.0 } else { 0.5 };
    } else {
        let r = st.retrievability(now);
        st.stability = if good {
            (st.stability * (1.2 + 2.0 * (1.0 - r))).min(365.0)
        } else {
            (st.stability * 0.5).max(0.5)
        };
    }
    st.last_review = Some(now);
    st.reviews += 1;
}

/// The unified curriculum order for a goal mix: ten common letters to start with, then the
/// rest of the alphabet and `. , '` (what real sentences need), then every other key your
/// goal text uses. Each group is ordered by how often the key appears.
pub fn unlock_order(goal: &GoalMix) -> Vec<char> {
    let freq = goal_freq(goal);
    let mut keys = curriculum_keys();
    let f = |c: &char| -> f64 {
        // Capitals count towards their lowercase key.
        freq.chars
            .iter()
            .filter(|(k, _)| unlock_key(**k) == *c)
            .map(|(_, v)| *v)
            .sum()
    };
    keys.sort_by(|a, b| f(b).partial_cmp(&f(a)).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(b)));
    let sentence_key = |c: &char| category_of(*c) == Some(Scope::Letters) || matches!(c, '.' | ',' | '\'');
    // A key the goal text never uses would block the curriculum for ever: it can neither
    // be practised nor passed.
    keys.retain(|c| sentence_key(c) || f(c) > 0.0);
    let first: Vec<char> = keys.iter().copied().filter(char::is_ascii_lowercase).take(10).collect();
    // `sort_by_key` is stable, so the frequency order inside each group survives.
    keys.sort_by_key(|c| if first.contains(c) { 0 } else if sentence_key(c) { 1 } else { 2 });
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn shrinkage_pulls_thin_evidence_towards_par() {
        let mut st = ItemStat::default();
        st.observe_time(DEFAULT_BASE + 0.5);
        let thin = st.residual(DEFAULT_BASE);
        for _ in 0..40 {
            st.observe_time(DEFAULT_BASE + 0.5);
        }
        let thick = st.residual(DEFAULT_BASE);
        assert!(thin < 0.15 && thick > 0.4, "thin {thin} thick {thick}");
        assert!(st.residual_sd() < 0.1);
    }

    #[test]
    fn spaced_reviews_grow_stability_more_than_massed() {
        let now = Utc::now();
        let mut spaced = ItemStat::default();
        review(&mut spaced, true, now);
        review(&mut spaced, true, now + Duration::days(3));
        let mut massed = ItemStat::default();
        review(&mut massed, true, now);
        review(&mut massed, true, now + Duration::minutes(5));
        assert!(spaced.stability > massed.stability);
    }

    #[test]
    fn unlock_order_starts_with_letters_and_covers_curriculum() {
        let order = unlock_order(&GoalMix::default());
        assert_eq!(order.len(), 68);
        assert!(order[..10].iter().all(|c| c.is_ascii_lowercase()));
        assert_eq!(order[0], 'e');
    }

    #[test]
    fn accuracy_prior_is_96_percent() {
        let st = ItemStat::default();
        assert!((st.accuracy() - 0.96).abs() < 1e-9);
    }
}
