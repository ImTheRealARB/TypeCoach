//! Simulation harness (Phase 2 gate): synthetic typists practise with TypeCoach and we
//! check that the adaptive loop actually helps, compared with untargeted practice.
//!
//! Each synthetic typist has a hidden "true" slowness per key (log scale) and error
//! rate. Practice reduces slowness on a power-law learning curve
//! (`slowness x (1 + reps)^-0.35`), so the question is simply: does TypeCoach steer
//! practice towards the keys that need it, and does that make the typist faster?
//!
//! Everything is seeded, so results are deterministic.

use chrono::{DateTime, Duration, Utc};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use std::collections::{BTreeSet, HashMap};
use typecoach::coach::{complete_lesson, next_lesson, LessonRequest};
use typecoach::engine::{biomech, priority};
use typecoach::model::{GoalMix, UserProfile};
use typecoach::session::RawInput;
use typecoach::storage::new_profile;
use typecoach::text::corpus::goal_freq;

struct Typist {
    base: f64,
    slow: HashMap<char, f64>,
    err: HashMap<char, f64>,
    reps: HashMap<char, u32>,
}

impl Typist {
    fn new(base_ms: f64, weak: &[(char, f64, f64)]) -> Self {
        let mut slow = HashMap::new();
        let mut err = HashMap::new();
        for &(c, s, e) in weak {
            slow.insert(c, s);
            err.insert(c, e);
        }
        Typist { base: base_ms.ln(), slow, err, reps: HashMap::new() }
    }

    fn slowness(&self, c: char) -> f64 {
        let s = self.slow.get(&c).copied().unwrap_or(0.0);
        let r = f64::from(*self.reps.get(&c).unwrap_or(&0));
        s * (1.0 + r / 20.0).powf(-0.35)
    }

    /// Types `prompt`, returning the raw input log.
    fn type_text(&mut self, prompt: &str, rng: &mut StdRng) -> Vec<RawInput> {
        let mut t = 1000.0;
        let mut log = Vec::new();
        let mut prev: Option<char> = None;
        for c in prompt.chars() {
            let noise: f64 = rng.gen_range(-0.15..0.15);
            let ms = (self.base + biomech::effect(prev, c) + self.slowness(c) + noise).exp();
            t += ms;
            let p_err = self.err.get(&c).copied().unwrap_or(0.01)
                * (1.0 + f64::from(*self.reps.get(&c).unwrap_or(&0)) / 30.0).powf(-0.3);
            if c != ' ' && rng.gen_bool(p_err.min(0.9)) {
                let wrong = if c == 'x' { 'z' } else { 'x' };
                log.push(RawInput(t, wrong.to_string()));
                t += 250.0;
                log.push(RawInput(t, "\u{8}".to_string()));
                t += 250.0;
            }
            log.push(RawInput(t, c.to_string()));
            *self.reps.entry(c).or_insert(0) += 1;
            prev = Some(c);
        }
        log
    }

    /// True average ms per character on the goal text (the thing we want to shrink).
    fn true_ms(&self, goal: &GoalMix, keys: &BTreeSet<char>) -> f64 {
        let f = goal_freq(goal);
        let mut sum = 0.0;
        let mut w = 0.0;
        for (c, share) in &f.chars {
            if keys.contains(c) {
                sum += share * (self.base + biomech::key_effect(*c) + self.slowness(*c)).exp();
                w += share;
            }
        }
        sum / w
    }
}

struct RunStats {
    /// Share of lesson text made of weak keys, in lessons where they were unlocked.
    weak_share: f64,
    /// Share of all keystrokes over the whole run that were weak keys.
    weak_reps_share: f64,
    final_true_ms: f64,
    densities: Vec<f64>,
    unlock_sizes: Vec<usize>,
    profile: UserProfile,
    now: DateTime<Utc>,
}

/// Runs `lessons` adaptive lessons (or untargeted ones when `adaptive` is false).
fn run(mut typist: Typist, weak: &[char], lessons: usize, adaptive: bool, seed: u64) -> RunStats {
    let mut rng = StdRng::seed_from_u64(seed);
    let mut profile = new_profile();
    let mut now = Utc::now();
    let (mut weak_chars, mut all_chars) = (0usize, 0usize);
    let mut densities = Vec::new();
    let mut unlock_sizes = Vec::new();
    let mut last_unlocked = BTreeSet::new();
    for i in 0..lessons {
        if !adaptive {
            profile.skill.focus_density = 0.0;
        }
        let plan = next_lesson(&mut profile, &LessonRequest::default(), now, &mut rng).unwrap();
        // Only lessons that *could* contain the weak keys count (both runs alike).
        if weak.iter().all(|c| profile.skill.unlocked.contains(c)) {
            weak_chars += plan.prompt.chars().filter(|c| weak.contains(c)).count();
            all_chars += plan.prompt.chars().filter(|c| *c != ' ').count();
        }
        let log = typist.type_text(&plan.prompt, &mut rng);
        complete_lesson(&mut profile, &plan, &log, now).unwrap();
        assert!(profile.skill.unlocked.is_superset(&last_unlocked), "unlocks must never go down");
        last_unlocked = profile.skill.unlocked.clone();
        unlock_sizes.push(last_unlocked.len());
        densities.push(profile.skill.focus_density);
        // Two lessons a day.
        now += if i % 2 == 1 { Duration::hours(20) } else { Duration::hours(4) };
    }
    let goal = profile.goal;
    // Speed is compared on a fixed key set (all letters) so both runs are judged alike.
    let letters: BTreeSet<char> = ('a'..='z').collect();
    let final_true_ms = typist.true_ms(&goal, &letters);
    let total_reps: u32 = typist.reps.iter().filter(|(c, _)| **c != ' ').map(|(_, n)| *n).sum();
    let weak_reps: u32 = weak.iter().map(|c| *typist.reps.get(c).unwrap_or(&0)).sum();
    RunStats {
        weak_share: weak_chars as f64 / all_chars.max(1) as f64,
        weak_reps_share: f64::from(weak_reps) / f64::from(total_reps.max(1)),
        final_true_ms,
        densities,
        unlock_sizes,
        profile,
        now,
    }
}

fn sign_changes(xs: &[f64]) -> usize {
    let deltas: Vec<f64> = xs.windows(2).map(|w| w[1] - w[0]).filter(|d| d.abs() > 1e-9).collect();
    deltas.windows(2).filter(|w| w[0].signum() != w[1].signum()).count()
}

#[test]
fn adaptive_practice_targets_weak_keys_and_learns_faster() {
    // A typist who is slow and error-prone on 'r' and 'h' (both in the first letters).
    let weak = [('r', 0.7, 0.10), ('h', 0.6, 0.08)];
    let weak_keys = ['r', 'h'];
    // Four seeds, because one run of 30 short lessons is noisy.
    let runs: Vec<(RunStats, RunStats)> = (1..=4)
        .map(|seed| {
            let go = |adaptive| run(Typist::new(170.0, &weak), &weak_keys, 30, adaptive, seed);
            (go(true), go(false))
        })
        .collect();
    let mean = |f: &dyn Fn(&(RunStats, RunStats)) -> f64| runs.iter().map(f).sum::<f64>() / runs.len() as f64;
    let (share, base_share) = (mean(&|r| r.0.weak_share), mean(&|r| r.1.weak_share));
    let (ms, base_ms) = (mean(&|r| r.0.final_true_ms), mean(&|r| r.1.final_true_ms));
    println!("weak share adaptive {share:.3} vs baseline {base_share:.3}; true ms {ms:.1} vs {base_ms:.1}");
    // r and h are already 16% of ordinary English, so there is little room above that.
    // v2 reached 1.30x by inserting lists of words; v3 only chooses among real phrases and
    // reaches 1.14x here. With the full keyboard the effect is far larger (see
    // `stronger_targeting_means_more_practice` in text/generator.rs).
    assert!(share >= 1.1 * base_share, "adaptive should practise weak keys more");
    assert!(ms < base_ms, "adaptive should end faster");
    for (adaptive, _) in &runs {
        assert!(sign_changes(&adaptive.densities) <= 6, "density oscillates: {:?}", adaptive.densities);
    }
}

#[test]
fn a_clean_typist_unlocks_new_keys() {
    let typist = Typist::new(150.0, &[]);
    let stats = run(typist, &[], 30, true, 2);
    let first = stats.unlock_sizes[0];
    let last = *stats.unlock_sizes.last().unwrap();
    println!("unlocked {} -> {}", first, last);
    assert!(last >= first + 3, "expected steady unlocks, got {} -> {}", first, last);
}

#[test]
fn sloppy_typist_gets_lower_density() {
    // Fast but error-prone everywhere: the controller should back off targeting.
    let weak: Vec<(char, f64, f64)> = "etaoinshrdlu".chars().map(|c| (c, 0.0, 0.12)).collect();
    let stats = run(Typist::new(120.0, &weak), &[], 12, true, 3);
    let last = *stats.densities.last().unwrap();
    assert!(last < 0.35, "density should drop for a sloppy typist, got {:?}", stats.densities);
}

#[test]
fn rusty_returning_user_has_due_reviews() {
    let typist = Typist::new(160.0, &[('t', 0.3, 0.03)]);
    let stats = run(typist, &['t'], 10, true, 4);
    let later = stats.now + Duration::days(30);
    let ranked = priority::rank(&stats.profile.skill, &stats.profile.goal, later);
    let due = ranked.iter().filter(|r| r.due).count();
    assert!(due > 0, "after a month away, practised items should be due for review");
}

#[test]
fn adaptive_practice_on_rarer_weak_keys() {
    let weak = [('d', 0.7, 0.10), ('l', 0.6, 0.08)];
    let keys = ['d', 'l'];
    let adaptive = run(Typist::new(170.0, &weak), &keys, 30, true, 5);
    let baseline = run(Typist::new(170.0, &weak), &keys, 30, false, 5);
    println!(
        "rare weak reps share adaptive {:.3} vs baseline {:.3}; true ms {:.1} vs {:.1}",
        adaptive.weak_reps_share, baseline.weak_reps_share, adaptive.final_true_ms, baseline.final_true_ms
    );
    // Without targeting, a newly unlocked rare key is barely typed, so its unlock gate
    // (30 attempts) stalls: targeting matters for progress, not just for speed.
    assert!(adaptive.weak_reps_share >= 2.0 * baseline.weak_reps_share);
    assert!(adaptive.final_true_ms < baseline.final_true_ms);
}
