//! History analytics: what your past lessons say, computed from the files on disk
//! (`sessions.jsonl` rows and `keylog.jsonl` input logs). The skill model answers "what
//! should I practise?"; this module answers "is it working?" and "which words trip me up?".
//!
//! Pure functions only: the caller loads the files and passes them in.

use crate::engine::biomech;
use crate::model::{Domain, DrillMode, SessionRecord};
use crate::session::TypingSession;
use crate::storage::KeylogEntry;
use crate::text::corpus::bare_word;
use crate::text::generator::is_drillable;
use chrono::Local;
use serde::Serialize;
use std::collections::BTreeMap;

/// How many lessons "recently" means.
pub const RECENT: usize = 10;

/// Your speed now, compared with the lessons just before.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Summary {
    /// Median Net WPM and accuracy of the last `RECENT` lessons (`None` before the first).
    pub wpm: Option<f64>,
    pub accuracy: Option<f64>,
    /// The same for the `RECENT` lessons before those (`None` until there are enough).
    pub prev_wpm: Option<f64>,
    pub prev_accuracy: Option<f64>,
    /// Median Net WPM of the last `RECENT` lessons per kind of text.
    pub by_domain: Vec<(Domain, f64, usize)>,
}

/// One day of practice.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Day {
    /// Local date, `2026-12-23`.
    pub date: String,
    pub secs: f64,
    pub lessons: u32,
}

/// A word you type slowly or get wrong, over all logged lessons.
#[derive(Debug, Clone, Serialize)]
pub struct TroubleWord {
    pub word: String,
    pub count: u32,
    /// Percent slower than your own par for the same key movements.
    pub pct_slower: f64,
    /// How many of those times had at least one typo (fixed or not).
    pub typos: u32,
    /// Average extra milliseconds per time you type it (the sort key).
    pub cost_ms: f64,
}

/// Middle value. Medians ignore the odd interrupted lesson, unlike averages.
pub fn median(mut xs: Vec<f64>) -> Option<f64> {
    if xs.is_empty() {
        return None;
    }
    xs.sort_by(f64::total_cmp);
    let mid = xs.len() / 2;
    Some(if xs.len() % 2 == 1 { xs[mid] } else { (xs[mid - 1] + xs[mid]) / 2.0 })
}

/// Drills are deliberately hard and custom text can be anything, so neither says how fast
/// you type.
fn measures_speed(r: &SessionRecord) -> bool {
    !matches!(r.mode, DrillMode::Drill | DrillMode::Custom)
}

pub fn summary(rows: &[SessionRecord]) -> Summary {
    let rows: Vec<&SessionRecord> = rows.iter().filter(|r| measures_speed(r)).collect();
    let split = rows.len().saturating_sub(RECENT);
    let (older, recent) = rows.split_at(split);
    // Comparing with fewer lessons than that would mostly show noise.
    let before = if older.len() >= RECENT { &older[older.len() - RECENT..] } else { &[] };
    let wpm = |rs: &[&SessionRecord]| median(rs.iter().map(|r| r.metrics.net_wpm).collect());
    let acc = |rs: &[&SessionRecord]| median(rs.iter().map(|r| r.metrics.accuracy_pct).collect());
    let by_domain = Domain::ALL
        .into_iter()
        .filter_map(|d| {
            let last: Vec<f64> =
                rows.iter().rev().filter(|r| r.domain == Some(d)).take(RECENT).map(|r| r.metrics.net_wpm).collect();
            let n = last.len();
            median(last).map(|m| (d, m, n))
        })
        .collect();
    Summary {
        wpm: wpm(recent),
        accuracy: acc(recent),
        prev_wpm: wpm(before),
        prev_accuracy: acc(before),
        by_domain,
    }
}

/// Practice per local calendar day, oldest first. Days without practice are left out.
pub fn days(rows: &[SessionRecord]) -> Vec<Day> {
    let mut out: BTreeMap<String, (f64, u32)> = BTreeMap::new();
    for r in rows {
        let date = r.timestamp.with_timezone(&Local).format("%Y-%m-%d").to_string();
        let e = out.entry(date).or_default();
        e.0 += r.metrics.duration_secs;
        e.1 += 1;
    }
    out.into_iter().map(|(date, (secs, lessons))| Day { date, secs, lessons }).collect()
}

/// Replays the input logs and ranks the words that cost you the most time per use.
///
/// Each word is compared with your pace in the same lesson. Comparing with your current
/// pace would call every word of an older, slower lesson a trouble word.
/// `correction_ms` is what one typo costs you, from the skill model.
pub fn trouble_words(logs: &[KeylogEntry], correction_ms: f64) -> Result<Vec<TroubleWord>, String> {
    #[derive(Default)]
    struct Tally {
        count: u32,
        with_typo: u32,
        extra_ms: f64,
        actual_ms: f64,
        par_ms: f64,
    }
    let mut words: BTreeMap<String, Tally> = BTreeMap::new();
    for entry in logs {
        let events = entry.log.iter().map(|r| r.to_event()).collect::<Result<Vec<_>, _>>()?;
        let session = TypingSession::replay(&entry.prompt, entry.strict, entry.time_limit_secs, &events)?;
        // Per word position: clean time, time the finger movements predict (relative, the
        // lesson's pace is applied below), and whether there was a typo.
        let mut by_word: BTreeMap<usize, (f64, f64, bool)> = BTreeMap::new();
        for k in session.keystrokes() {
            let e = by_word.entry(k.word).or_default();
            e.2 |= !k.correct;
            if let (true, Some(p), Some(c), Some(ms)) = (k.is_clean_timing(), k.prev, k.expected, k.iki_ms) {
                // The space after a word belongs to the pause, not to the word.
                if c != ' ' {
                    e.0 += ms;
                    e.1 += biomech::effect(Some(p), c).exp();
                }
            }
        }
        // The median word sets the pace, so a few awful words cannot raise the bar.
        let ratios: Vec<f64> = by_word.values().filter(|(_, p, _)| *p > 0.0).map(|(ms, p, _)| ms / p).collect();
        let Some(pace) = median(ratios) else { continue };
        for (i, target) in session.words().iter().enumerate() {
            let Some(&(ms, par, typo)) = by_word.get(&i) else { continue };
            let par = par * pace;
            let word = bare_word(&target.iter().collect::<String>());
            // Short words are ranked as transitions already, and code is not words.
            if word.len() < 3 || !word.chars().all(|c| c.is_ascii_lowercase() || c == '\'') {
                continue;
            }
            let t = words.entry(word).or_default();
            t.count += 1;
            t.with_typo += u32::from(typo);
            t.extra_ms += ms - par;
            t.actual_ms += ms;
            t.par_ms += par;
        }
    }
    let mut out: Vec<TroubleWord> = words
        .into_iter()
        // Twice can be a coincidence.
        .filter(|(_, t)| t.count >= 3)
        // Words that never come up in practice text cannot be practised, so listing them
        // would be a dead end.
        .filter(|(word, _)| is_drillable(word))
        .map(|(word, t)| {
            let n = f64::from(t.count);
            let error = f64::from(t.with_typo) / n;
            TroubleWord {
                count: t.count,
                pct_slower: if t.par_ms > 0.0 { (t.actual_ms / t.par_ms - 1.0) * 100.0 } else { 0.0 },
                typos: t.with_typo,
                cost_ms: t.extra_ms / n + error * correction_ms,
                word,
            }
        })
        .filter(|w| w.cost_ms > 0.0)
        .collect();
    out.sort_by(|a, b| b.cost_ms.total_cmp(&a.cost_ms));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LessonMetrics;
    use crate::session::RawInput;
    use chrono::{Duration, Utc};

    fn row(mode: DrillMode, domain: Option<Domain>, wpm: f64, days_ago: i64) -> SessionRecord {
        let mut r: SessionRecord = serde_json::from_value(serde_json::json!({
            "timestamp": Utc::now() - Duration::days(days_ago),
            "prompt": "",
            "metrics": LessonMetrics { net_wpm: wpm, accuracy_pct: 97.0, duration_secs: 60.0, ..Default::default() },
        }))
        .unwrap();
        r.mode = mode;
        r.domain = domain;
        r
    }

    #[test]
    fn summary_compares_recent_lessons_with_the_ones_before() {
        let mut rows: Vec<SessionRecord> = (0..10).map(|_| row(DrillMode::Adaptive, None, 60.0, 5)).collect();
        assert_eq!(summary(&rows).prev_wpm, None, "ten lessons have nothing to compare with");
        rows.extend((0..10).map(|_| row(DrillMode::Adaptive, Some(Domain::Prose), 70.0, 1)));
        // A slow drill must not drag the number down.
        rows.push(row(DrillMode::Drill, None, 20.0, 0));
        let s = summary(&rows);
        assert_eq!((s.wpm, s.prev_wpm), (Some(70.0), Some(60.0)));
        assert_eq!(s.by_domain, vec![(Domain::Prose, 70.0, 10)]);
        assert_eq!(summary(&[]), Summary::default());
    }

    #[test]
    fn days_add_up_lessons_of_the_same_date() {
        let rows = [row(DrillMode::Adaptive, None, 60.0, 2), row(DrillMode::Adaptive, None, 60.0, 2), row(DrillMode::Adaptive, None, 60.0, 0)];
        let d = days(&rows);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].lessons, d[0].secs), (2, 120.0));
    }

    #[test]
    fn slow_and_mistyped_words_rank_first() {
        // "quick" is typed at 300 ms per key, everything else at 100 ms.
        let prompt = "the quick dog and the quick cat ran, the quick dog and the cat ran";
        let mut t = 0.0;
        let mut log = Vec::new();
        for (i, w) in prompt.split(' ').enumerate() {
            for c in (if i > 0 { " " } else { "" }).chars().chain(w.chars()) {
                t += if w == "quick" && c != ' ' { 300.0 } else { 100.0 };
                log.push(RawInput(t, c.to_string()));
            }
        }
        let entry = KeylogEntry { id: "x".into(), prompt: prompt.into(), strict: false, time_limit_secs: None, log };
        let words = trouble_words(&[entry], 400.0).unwrap();
        assert_eq!(words[0].word, "quick");
        assert_eq!(words[0].count, 3);
        assert!(words[0].pct_slower > 80.0 && words[0].typos == 0);
    }
}
