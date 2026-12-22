//! Return on practice: which keys and transitions cost you the most speed on the text
//! you actually want to type (your goal mix), and the WPM you would gain by fixing each.
//!
//! The model, in plain terms:
//! - Your expected time for transition `p -> c` is `exp(base + effect(p, c) + r(p, c))`
//!   where `effect` is the physics prior (`biomech`) and `r` is your personal residual.
//! - `r(p, c)` is hierarchical: it starts from the key's residual `r(c)` and moves
//!   towards the transition's own data as samples accumulate (shrinkage again).
//! - Each error costs `correction_ms` (measured Backspace + retype time).
//! - Average milliseconds per character `M` = sum over goal transitions of
//!   `frequency x (expected time + error rate x correction cost) x time factor`.
//!   WPM = 12000 / M. The time factor is learned from whole lessons: it covers what
//!   per-key timings cannot see (hesitation, reading, the occasional very slow key).
//! - An item's "WPM cost" is the WPM you would gain if that item alone were typed at
//!   par (residual 0, error rate at most 2%). Ranking by it is the ROI ordering.

use crate::engine::biomech::{self, Relation};
use crate::engine::skill::{ItemStat, SkillModel, K0};
use crate::layout::{key_info, Row};
use crate::model::GoalMix;
use crate::text::corpus::{goal_freq, Freq};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::BTreeMap;

/// Error rate treated as "par" (nobody types at 100%).
const PAR_ERROR: f64 = 0.02;

/// One ranked key or transition, as shown in analytics and used to pick lesson focus.
#[derive(Debug, Clone, Serialize)]
pub struct ItemReport {
    /// `"e"` for a key, `"th"` for a transition, `" t"` word start, `"e "` word end.
    pub item: String,
    pub is_key: bool,
    /// Share of the goal text this item makes up.
    pub freq: f64,
    /// Your expected time for it (ms) and the time at par.
    pub ms: f64,
    pub par_ms: f64,
    /// Posterior accuracy (0..1) and how much evidence there is.
    pub accuracy: f64,
    pub residual: f64,
    pub residual_sd: f64,
    pub samples: u64,
    pub attempts: u64,
    /// Spaced-repetition state.
    pub stability_days: f64,
    pub retrievability: f64,
    pub due: bool,
    /// WPM gained on the goal mix if this item were at par.
    pub wpm_cost: f64,
    /// Ranking score: WPM cost plus an exploration bonus for uncertain items and a
    /// boost for due reviews.
    pub priority: f64,
}

/// Measured cost per motion class ("you are 34% slower than par on same-finger
/// transitions"), computed from your own data. This is where your hands differ from
/// the textbook priors.
#[derive(Debug, Clone, Serialize)]
pub struct FeatureCost {
    pub label: String,
    /// Mean residual (log scale) and the same as "percent slower than par".
    pub residual: f64,
    pub pct_slower: f64,
    pub samples: f64,
}

fn key_residual(skill: &SkillModel, c: char, base: f64) -> f64 {
    skill.keys.get(&c).map(|s| s.residual(base)).unwrap_or(0.0)
}

/// Transition residual shrunk towards its key residual.
fn bigram_residual(skill: &SkillModel, p: char, c: char, base: f64) -> f64 {
    let rk = key_residual(skill, c, base);
    match skill.bigrams.get(&pair(p, c)) {
        Some(s) if s.n > 0.0 => rk + s.n * (s.mean - base - rk) / (s.n + K0),
        _ => rk,
    }
}

fn pair(p: char, c: char) -> String {
    let mut s = String::with_capacity(2);
    s.push(p);
    s.push(c);
    s
}

fn key_error(skill: &SkillModel, c: char) -> f64 {
    skill.keys.get(&c).map(ItemStat::error_rate).unwrap_or(PAR_ERROR)
}

/// Expected milliseconds for one transition, errors included, before the time factor.
fn transition_ms(skill: &SkillModel, p: char, c: char) -> f64 {
    let base = skill.base();
    let t = (base + biomech::effect(Some(p), c) + bigram_residual(skill, p, c, base)).exp();
    t + key_error(skill, c) * skill.correction_cost()
}

/// Average milliseconds per character on the goal text.
fn ms_per_char(skill: &SkillModel, freq: &Freq) -> f64 {
    let sum: f64 = freq
        .bigrams
        .iter()
        .filter_map(|(bg, f)| {
            let mut cs = bg.chars();
            Some(f * transition_ms(skill, cs.next()?, cs.next()?))
        })
        .sum();
    sum * skill.time_factor()
}

/// What the per-key model alone predicts for typing `text`, in milliseconds. Comparing
/// this with the real lesson time gives the time factor.
pub fn predicted_ms(skill: &SkillModel, text: &str) -> f64 {
    text.chars().zip(text.chars().skip(1)).map(|(p, c)| transition_ms(skill, p, c)).sum()
}

/// Your projected WPM on the goal mix, from the skill model alone.
pub fn projected_wpm(skill: &SkillModel, goal: &GoalMix) -> f64 {
    let m = ms_per_char(skill, &goal_freq(goal));
    if m > 0.0 {
        12_000.0 / m
    } else {
        0.0
    }
}

/// Every key and transition that appears in the goal text, ranked by priority.
pub fn rank(skill: &SkillModel, goal: &GoalMix, now: DateTime<Utc>) -> Vec<ItemReport> {
    let freq = goal_freq(goal);
    let base = skill.base();
    let corr = skill.correction_cost();
    let m = ms_per_char(skill, &freq);
    let wpm = |ms: f64| if ms > 0.0 { 12_000.0 / ms } else { 0.0 };
    let factor = skill.time_factor();
    let gain_to_wpm = |saved: f64| (wpm(m - (saved * factor).min(m * 0.9)) - wpm(m)).max(0.0);

    // Per-key aggregates over all transitions into the key.
    let mut key_saving: BTreeMap<char, f64> = BTreeMap::new();
    // (sum of f, sum of f*par, sum of f*ms) over transitions into each key.
    let mut key_par: BTreeMap<char, (f64, f64, f64)> = BTreeMap::new();
    let mut out = Vec::new();

    for (bg, f) in &freq.bigrams {
        let mut cs = bg.chars();
        let (Some(p), Some(c)) = (cs.next(), cs.next()) else { continue };
        let eff = biomech::effect(Some(p), c);
        let rk = key_residual(skill, c, base);
        let rb = bigram_residual(skill, p, c, base);
        let par = (base + eff).exp();
        let ms = (base + eff + rb).exp();
        // Fixing the key removes the key-level part of the residual everywhere.
        let without_key = (base + eff + rb - rk.max(0.0)).exp();
        *key_saving.entry(c).or_insert(0.0) += f * (ms - without_key).max(0.0);
        let e = key_par.entry(c).or_insert((0.0, 0.0, 0.0));
        e.0 += f;
        e.1 += f * par;
        e.2 += f * ms;

        // The transition-specific part (beyond its key).
        let st = skill.bigrams.get(bg).cloned().unwrap_or_default();
        let specific = (ms - (base + eff + rk).exp()).max(0.0);
        let err_excess = (st.error_rate() - key_error(skill, c).max(PAR_ERROR)).max(0.0);
        let saving = f * (specific + err_excess * corr);
        let cost = gain_to_wpm(saving);
        let sd = st.residual_sd();
        let explore = gain_to_wpm(f * par * (sd.exp() - 1.0)) * 0.5;
        out.push(report(bg.clone(), false, *f, ms, par, &st, rb, cost, explore, now));
    }

    for (c, f) in &freq.chars {
        if *c == ' ' {
            continue;
        }
        let st = skill.keys.get(c).cloned().unwrap_or_default();
        // Frequency-weighted average over every transition into this key.
        let (sum_f, sum_par, sum_ms) = key_par.get(c).copied().unwrap_or((0.0, 0.0, 0.0));
        let (par, ms) = if sum_f > 0.0 { (sum_par / sum_f, sum_ms / sum_f) } else { (0.0, 0.0) };
        let err_excess = (st.error_rate() - PAR_ERROR).max(0.0);
        let saving = key_saving.get(c).copied().unwrap_or(0.0) + f * err_excess * corr;
        let cost = gain_to_wpm(saving);
        let explore = gain_to_wpm(f * par * (st.residual_sd().exp() - 1.0)) * 0.5;
        let r = key_residual(skill, *c, base);
        out.push(report(c.to_string(), true, *f, ms, par, &st, r, cost, explore, now));
    }

    out.sort_by(|a, b| b.priority.partial_cmp(&a.priority).unwrap_or(std::cmp::Ordering::Equal));
    out
}

#[allow(clippy::too_many_arguments)]
fn report(
    item: String,
    is_key: bool,
    freq: f64,
    ms: f64,
    par: f64,
    st: &ItemStat,
    residual: f64,
    cost: f64,
    explore: f64,
    now: DateTime<Utc>,
) -> ItemReport {
    let due = st.is_due(now);
    // Reviews only matter for things you have actually practised.
    let due_boost = if due { 0.15 } else { 0.0 };
    ItemReport {
        item,
        is_key,
        freq,
        ms,
        par_ms: par,
        accuracy: st.accuracy(),
        residual,
        residual_sd: st.residual_sd(),
        samples: st.samples,
        attempts: st.attempts,
        stability_days: st.stability,
        retrievability: st.retrievability(now),
        due,
        wpm_cost: cost,
        priority: cost + explore + due_boost,
    }
}

/// Your measured cost per motion class, compared with your average transition.
///
/// The average comes from the same statistics, not from `skill.base()`: base follows your
/// latest lessons, while a transition you rarely type still remembers older, slower ones.
/// Against base, nearly every class of an improving typist would look slow.
pub fn feature_costs(skill: &SkillModel) -> Vec<FeatureCost> {
    let (sum, n) = skill
        .bigrams
        .values()
        .filter(|st| st.n >= 1.0)
        .fold((0.0, 0.0), |(sum, n), st| (sum + st.mean * st.n, n + st.n));
    if n == 0.0 {
        return Vec::new();
    }
    let average = sum / n;
    let mut groups: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    let mut add = |label: &str, r: f64, n: f64| {
        let e = groups.entry(label.to_string()).or_insert((0.0, 0.0));
        e.0 += r * n;
        e.1 += n;
    };
    for (bg, st) in &skill.bigrams {
        if st.n < 1.0 {
            continue;
        }
        let mut cs = bg.chars();
        let (Some(p), Some(c)) = (cs.next(), cs.next()) else { continue };
        let r = st.mean - average;
        if let Some(rel) = biomech::relation(p, c) {
            add(rel.label(), r, st.n);
            if rel == Relation::WordStart {
                continue;
            }
        }
        if let Some(info) = key_info(c) {
            if info.shift {
                add("shifted keys", r, st.n);
            }
            if info.row == Row::Number {
                add("number row", r, st.n);
            }
        }
    }
    groups
        .into_iter()
        .filter(|(_, (_, n))| *n >= 3.0)
        .map(|(label, (sum, n))| {
            let r = sum / n;
            FeatureCost { label, residual: r, pct_slower: (r.exp() - 1.0) * 100.0, samples: n }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slow_key(skill: &mut SkillModel, c: char, extra: f64) {
        let st = skill.keys.entry(c).or_default();
        for _ in 0..60 {
            st.observe_time(skill_base() + biomech::key_effect(c) + extra);
            st.observe_hit(true);
        }
    }

    fn skill_base() -> f64 {
        crate::engine::skill::DEFAULT_BASE
    }

    #[test]
    fn a_slow_common_key_outranks_a_slow_rare_key() {
        let mut skill = SkillModel::default();
        slow_key(&mut skill, 'e', 0.5);
        slow_key(&mut skill, 'z', 0.5);
        let ranked = rank(&skill, &GoalMix::default(), Utc::now());
        let pos = |s: &str| ranked.iter().position(|r| r.item == s).unwrap();
        assert!(pos("e") < pos("z"));
        let e = ranked.iter().find(|r| r.item == "e").unwrap();
        assert!(e.wpm_cost > 0.5, "e cost {}", e.wpm_cost);
    }

    #[test]
    fn fixing_weaknesses_raises_projected_wpm() {
        let fresh = SkillModel::default();
        let mut slow = SkillModel::default();
        slow_key(&mut slow, 'e', 0.6);
        assert!(projected_wpm(&slow, &GoalMix::default()) < projected_wpm(&fresh, &GoalMix::default()));
    }
}
