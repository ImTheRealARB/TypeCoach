//! One-time warm start of the v2 skill model from v1 data (owner decision 3).
//!
//! What carries over, and why:
//! - **Speed averages** (v1 per-key and per-bigram EMAs) become v2 timing means, but
//!   with limited trust: at most 10 pseudo-samples each, so a few new lessons can
//!   overturn them. v1 measured raw intervals, so the physics prior is subtracted.
//! - **Accuracy** becomes Beta counts worth at most 30 attempts.
//! - **Memory stability is reset** to 1 day. v1 grew stability on every keystroke,
//!   which inflated 13 of 41 keys to the 45-day cap (Phase 0 audit #2).
//! - **Confusions**: pairs involving Space were cascade artefacts and are dropped; the
//!   rest are halved.
//! - **Unlocked keys** are kept (capitals map to their letter).
//!
//! Nothing is deleted: the v1 fields stay in `profile.json` as a frozen snapshot, and
//! `storage` writes `profile.v1.backup.json` before the first v2 save.

use crate::engine::biomech;
use crate::engine::skill::{bigram_key, ItemStat};
use crate::layout::{curriculum_keys, is_typeable, unlock_key};
use crate::model::UserProfile;
use chrono::{DateTime, Utc};

/// Assumed spread of v1 log intervals (v1 did not store a variance).
const V1_SD: f64 = 0.25;

/// Folds v1 data into `profile.skill` once. Returns true if anything was migrated.
pub fn migrate_v1(profile: &mut UserProfile, now: DateTime<Utc>) -> bool {
    if profile.skill.migrated_v1 {
        return false;
    }
    profile.skill.migrated_v1 = true;
    if profile.keys.is_empty() && profile.bigrams.is_empty() {
        return false;
    }
    let curriculum = curriculum_keys();
    let skill = &mut profile.skill;
    let mut base_sum = 0.0;
    let mut base_n = 0.0;

    for (&c, ks) in &profile.keys {
        if ks.unlocked && c != ' ' {
            let k = unlock_key(c);
            if curriculum.contains(&k) {
                skill.unlock(k, ks.last_practiced.unwrap_or(now));
            }
        }
        if !is_typeable(c) {
            continue;
        }
        let mut st = ItemStat::default();
        let ts = ks.effective_timing_samples();
        if ts > 0 && ks.ema_iki_ms > 0.0 {
            let x = ks.ema_iki_ms.max(15.0).ln() - biomech::key_effect(c);
            st.n = f64::from(ts.min(20)) / 2.0;
            st.mean = x;
            st.m2 = st.n * V1_SD * V1_SD;
            st.samples = u64::from(ts);
            // Your "par" is the average over everything you typed, so weight by real
            // sample counts: frequent letters dominate, rare symbols barely move it.
            base_sum += x * f64::from(ts);
            base_n += f64::from(ts);
        }
        fill_accuracy(&mut st, ks.effective_attempts(), ks.ema_accuracy);
        st.stability = if ks.last_practiced.is_some() { 1.0 } else { 0.0 };
        st.last_review = ks.last_practiced;
        st.last_seen = ks.last_practiced;
        skill.keys.insert(c, st);
    }

    for (bg, bs) in &profile.bigrams {
        let cs: Vec<char> = bg.chars().collect();
        let [p, c] = cs.as_slice() else { continue };
        if !is_typeable(*p) || !is_typeable(*c) {
            continue;
        }
        let mut st = ItemStat::default();
        let ts = bs.effective_timing_samples();
        if ts > 0 && bs.ema_iki_ms > 0.0 {
            st.n = f64::from(ts.min(20)) / 2.0;
            st.mean = bs.ema_iki_ms.max(15.0).ln() - biomech::effect(Some(*p), *c);
            st.m2 = st.n * V1_SD * V1_SD;
            st.samples = u64::from(ts);
        }
        fill_accuracy(&mut st, bs.samples, bs.ema_accuracy);
        st.last_seen = bs.last_practiced;
        skill.bigrams.insert(bigram_key(*p, *c), st);
    }

    for (pair, n) in &profile.confusions {
        // v1 format: "expected->typed".
        let Some((e, t)) = pair.split_once("->") else { continue };
        if e == " " || t == " " || e.chars().count() != 1 || t.chars().count() != 1 {
            continue;
        }
        let v = f64::from(*n) / 2.0;
        if v >= 0.25 {
            skill.confusions.insert(format!("{}>{}", e, t), v);
        }
    }

    if base_n > 0.0 {
        skill.base = Some(base_sum / base_n);
        // Worth about two lessons of evidence: real typing soon outweighs v1.
        skill.base_n = base_n.min(500.0);
    }
    true
}

fn fill_accuracy(st: &mut ItemStat, attempts: u32, ema_acc: f64) {
    let a = f64::from(attempts.min(30));
    let acc = ema_acc.clamp(0.0, 1.0);
    st.hits = a * acc;
    st.misses = a * (1.0 - acc);
    st.attempts = u64::from(attempts);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::KeyStats;

    fn v1_profile() -> UserProfile {
        let json = r#"{"version":1,"keys":{
            "e":{"unlocked":true,"samples":400,"errors":10,"ema_iki_ms":180.0,"ema_accuracy":0.97,"stability_days":45.0,"last_practiced":"2026-12-07T15:50:56Z","timing_samples":400,"attempts":420},
            "\"":{"unlocked":false,"samples":76,"errors":30,"ema_iki_ms":736.0,"ema_accuracy":0.76,"stability_days":0.58,"last_practiced":"2026-12-07T21:19:56Z"}},
            "bigrams":{"th":{"samples":50,"errors":1,"ema_iki_ms":150.0,"ema_accuracy":0.98,"last_practiced":null}},
            "confusions":{" ->e":5,"\"->'":8}}"#;
        serde_json::from_str(json).expect("v1 profile parses")
    }

    #[test]
    fn warm_start_keeps_averages_with_limited_trust_and_resets_stability() {
        let mut p = v1_profile();
        assert!(migrate_v1(&mut p, Utc::now()));
        let e = &p.skill.keys[&'e'];
        assert!(e.n <= 10.0 && e.stability == 1.0);
        assert!((e.accuracy() - 0.97).abs() < 0.03);
        assert!(p.skill.unlocked.contains(&'e') && !p.skill.unlocked.contains(&'"'));
        assert_eq!(p.skill.confusions.len(), 1, "space confusions dropped");
        assert!((p.skill.confusions["\">'"] - 4.0).abs() < 1e-9);
        // The v1 snapshot is untouched.
        let ks: &KeyStats = &p.keys[&'e'];
        assert_eq!(ks.stability_days, 45.0);
        // Idempotent.
        assert!(!migrate_v1(&mut p, Utc::now()));
    }
}
