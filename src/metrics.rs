//! Lesson metrics computed from a finished [`TypingSession`]. Pure functions only:
//! no I/O, no clock, so they are easy to test and identical for TUI and GUI.
//!
//! Definitions (Monkeytype-compatible where a standard exists):
//! - Net WPM: characters of correctly typed words (plus one space between words) / 5
//!   per minute. A word with any uncorrected error contributes nothing.
//! - Raw WPM: every character keystroke / 5 per minute.
//! - Accuracy: correct keystrokes / all keystrokes (corrected typos still count).
//! - Consistency: Kogasa curve over per-second raw WPM, `100 * (1 - tanh(cv + cv^3/3 + cv^5/5))`
//!   where `cv` = standard deviation / mean (coefficient of variation).
//! - Burst WPM: the fastest single word (more meaningful than a 1-second bucket, which
//!   can only take values in steps of 12 WPM).

use crate::model::LessonMetrics;
use crate::session::{TypingSession, MAX_VALID_IKI_MS};
use serde::Serialize;

const CHARS_PER_WORD: f64 = 5.0;

/// Converts WPM into milliseconds per keystroke: `60000 / (wpm * 5)`.
pub fn wpm_to_ms(wpm: f64) -> f64 {
    60_000.0 / (wpm.max(1.0) * CHARS_PER_WORD)
}

/// Converts milliseconds per keystroke into WPM.
pub fn ms_to_wpm(ms: f64) -> f64 {
    60_000.0 / (ms.max(1.0) * CHARS_PER_WORD)
}

/// Per-second chart series for the GUI result chart.
#[derive(Debug, Clone, Serialize, Default)]
pub struct ChartSeries {
    pub raw_wpm: Vec<f64>,
    /// Running net WPM (correct keystrokes so far / elapsed).
    pub net_wpm: Vec<f64>,
    pub errors: Vec<usize>,
}

/// Computes the persisted metrics for a finished session.
pub fn compute(session: &TypingSession) -> LessonMetrics {
    let elapsed_ms = session.elapsed_ms().max(250.0);
    let minutes = elapsed_ms / 60_000.0;
    let ks = session.keystrokes();

    // Net WPM from committed words.
    let results = session.word_results();
    let mut correct_chars = 0usize;
    for (i, w) in results.iter().enumerate() {
        if w.is_correct() {
            correct_chars += w.target.chars().count() + usize::from(i + 1 < results.len());
        }
    }
    let net_wpm = (correct_chars as f64 / CHARS_PER_WORD) / minutes;
    let raw_wpm = (ks.len() as f64 / CHARS_PER_WORD) / minutes;

    let correct = ks.iter().filter(|k| k.correct).count();
    let accuracy_pct = if ks.is_empty() {
        100.0
    } else {
        correct as f64 / ks.len() as f64 * 100.0
    };

    let mut longest_streak = 0usize;
    let mut run = 0usize;
    for k in ks {
        if k.correct {
            run += 1;
            longest_streak = longest_streak.max(run);
        } else {
            run = 0;
        }
    }

    let series = chart_series(session);
    // Consistency: ignore idle seconds and a trailing sliver shorter than half a second.
    let full_secs = (elapsed_ms / 1000.0).floor() as usize;
    let consistency_samples: Vec<f64> = series
        .raw_wpm
        .iter()
        .take(full_secs.max(1))
        .copied()
        .filter(|v| *v > 0.0)
        .collect();
    let consistency_pct = consistency(&consistency_samples);

    let burst_wpm = burst_word_wpm(session).max(raw_wpm.min(net_wpm.max(0.0)));

    let active_ms: f64 = ks
        .iter()
        .filter_map(|k| k.iki_ms)
        .filter(|&iki| iki <= MAX_VALID_IKI_MS)
        .sum();
    let effective_typing_secs = if active_ms <= 0.0 {
        elapsed_ms / 1000.0
    } else {
        (active_ms / 1000.0).min(elapsed_ms / 1000.0)
    };

    let clean = ks.iter().filter(|k| k.correct && !k.after_correction).count();
    let clean_pct = if ks.is_empty() {
        100.0
    } else {
        clean as f64 / ks.len() as f64 * 100.0
    };

    LessonMetrics {
        net_wpm,
        raw_wpm,
        burst_wpm,
        accuracy_pct,
        consistency_pct,
        clean_within_pace_pct: clean_pct,
        duration_secs: elapsed_ms / 1000.0,
        total_keystrokes: ks.len(),
        correct_keystrokes: correct,
        error_keystrokes: ks.len() - correct,
        per_second_raw_wpm: series.raw_wpm.clone(),
        clean_keystroke_pace_pct: clean_pct,
        error_seconds: series.errors.iter().map(|&e| e > 0).collect(),
        effective_typing_secs,
        longest_streak,
    }
}

/// Builds the per-second series. The final partial second is scaled to a full-second
/// rate when it lasted at least 0.5 s, so a quick finish does not look like a slowdown.
pub fn chart_series(session: &TypingSession) -> ChartSeries {
    let elapsed_ms = session.elapsed_ms().max(250.0);
    let buckets = (elapsed_ms / 1000.0).ceil().max(1.0) as usize;
    let mut counts = vec![0usize; buckets];
    let mut correct = vec![0usize; buckets];
    let mut errors = vec![0usize; buckets];
    for k in session.keystrokes() {
        let idx = ((k.t_ms / 1000.0) as usize).min(buckets - 1);
        counts[idx] += 1;
        if k.correct {
            correct[idx] += 1;
        } else {
            errors[idx] += 1;
        }
    }
    let rem_ms = elapsed_ms - (buckets as f64 - 1.0) * 1000.0;
    let mut raw = Vec::with_capacity(buckets);
    let mut net = Vec::with_capacity(buckets);
    let mut cum_correct = 0usize;
    for i in 0..buckets {
        let span = if i + 1 == buckets && rem_ms >= 500.0 { rem_ms } else { 1000.0 };
        raw.push(counts[i] as f64 / CHARS_PER_WORD * (60_000.0 / span));
        cum_correct += correct[i];
        let t = ((i as f64) * 1000.0 + span) / 60_000.0;
        net.push(cum_correct as f64 / CHARS_PER_WORD / t);
    }
    ChartSeries {
        raw_wpm: raw,
        net_wpm: net,
        errors,
    }
}

/// Fastest correctly typed word (at least 3 letters), as WPM including its space.
fn burst_word_wpm(session: &TypingSession) -> f64 {
    let ks = session.keystrokes();
    let mut best = 0.0f64;
    let mut i = 0;
    while i < ks.len() {
        let w = ks[i].word;
        let mut j = i;
        while j < ks.len() && ks[j].word == w {
            j += 1;
        }
        let slice = &ks[i..j];
        if slice.len() >= 3 && slice.iter().all(|k| k.correct && !k.after_correction) {
            let dur: f64 = slice.iter().skip(1).filter_map(|k| k.iki_ms).sum();
            if dur > 0.0 {
                let wpm = ((slice.len() - 1) as f64 / CHARS_PER_WORD) / (dur / 60_000.0);
                best = best.max(wpm);
            }
        }
        i = j;
    }
    best
}

/// Kogasa consistency (Monkeytype's formula). 100 = perfectly even pace.
pub fn consistency(per_second_wpm: &[f64]) -> f64 {
    if per_second_wpm.len() <= 1 {
        return 100.0;
    }
    let n = per_second_wpm.len() as f64;
    let mean = per_second_wpm.iter().sum::<f64>() / n;
    if mean <= f64::EPSILON {
        return 0.0;
    }
    let var = per_second_wpm.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
    let cv = var.sqrt() / mean;
    let x = cv + cv.powi(3) / 3.0 + cv.powi(5) / 5.0;
    ((1.0 - x.tanh()) * 100.0).clamp(0.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Input, InputEvent};

    fn typed(prompt: &str, keys: &str, step_ms: f64) -> TypingSession {
        let log: Vec<InputEvent> = keys
            .chars()
            .enumerate()
            .map(|(i, c)| InputEvent {
                t_ms: i as f64 * step_ms,
                input: if c == '<' { Input::Backspace } else { Input::Char(c) },
            })
            .collect();
        TypingSession::replay(prompt, false, None, &log).unwrap()
    }

    #[test]
    fn conversions_match_standard_definition() {
        assert!((wpm_to_ms(60.0) - 200.0).abs() < 1e-9);
        assert!((ms_to_wpm(80.0) - 150.0).abs() < 1e-9);
    }

    #[test]
    fn net_wpm_counts_only_correct_words() {
        // 12 keystrokes, 100 ms apart -> 1.1 s elapsed.
        let s = typed("hello world", "hello wrold", 100.0);
        let m = compute(&s);
        // "hello " = 6 chars correct; "wrold" wrong (finished by... not finished: last word wrong)
        assert!(m.net_wpm > 0.0);
        assert!(m.accuracy_pct < 100.0);
    }

    #[test]
    fn perfect_steady_run_is_consistent_and_accurate() {
        let text = "aaaa bbbb cccc dddd eeee ffff";
        let s = typed(text, text, 200.0);
        let m = compute(&s);
        assert!((m.accuracy_pct - 100.0).abs() < 1e-9);
        assert!(m.consistency_pct > 90.0, "consistency {}", m.consistency_pct);
        // 200 ms per key = 60 WPM.
        assert!((m.raw_wpm - 60.0).abs() < 3.0, "raw {}", m.raw_wpm);
    }

    #[test]
    fn kogasa_curve_orders_steady_above_erratic() {
        assert!((consistency(&[120.0, 120.0, 120.0]) - 100.0).abs() < 1e-9);
        assert!(consistency(&[100.0, 105.0, 95.0, 100.0]) > consistency(&[180.0, 20.0, 170.0, 30.0]));
    }
}
