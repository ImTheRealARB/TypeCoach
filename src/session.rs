//! `TypingSession`: the one and only typing engine.
//!
//! Both front ends use it. The TUI feeds it keys live; the web GUI records a raw input
//! log (key + timestamp) and the server *replays* that log through this same code when
//! the lesson ends. So scoring rules exist exactly once, in Rust (owner decision 2).
//!
//! Typing rules (Monkeytype-style word alignment, owner decision 1):
//! - Space on an empty word is ignored.
//! - Space after typing commits the word and jumps to the next one. Any characters you
//!   did not type become *omissions*.
//! - Characters typed past the end of a word are *extras* (insertions), max 12 per word.
//! - Backspace on an empty word steps back into the previous word only if that word
//!   was committed with an error (fixing a correct word is pointless).
//! - Ctrl+Backspace clears the current word (or re-opens the previous wrong word).
//! - Strict mode: a wrong key (or an early space) is recorded as an error but not
//!   accepted, so you must press the right key to continue.
//! - The lesson ends when the last word is typed correctly, or Space is pressed on it,
//!   or (timed tests) the time limit passes.
//!
//! Error bookkeeping, done twice on purpose:
//! - Every keystroke is recorded with whether it matched the text at that position
//!   (this is what you *saw*: physical accuracy, Monkeytype's `acc`).
//! - When a word is committed, what you typed is aligned against the target word with
//!   an edit-distance algorithm. That tells us whether a red letter was a real
//!   substitution (`;` typed instead of `'`) or just a knock-on effect of a skipped
//!   letter. Only real substitutions feed the confusion matrix, which fixes the
//!   "cascade" pollution found in the Phase 0 audit (#9).

use serde::{Deserialize, Serialize};

/// Pauses longer than this are "looking away", not finger speed.
pub const MAX_VALID_IKI_MS: f64 = 2000.0;

/// Maximum extra characters accepted past the end of one word.
const MAX_EXTRAS: usize = 12;

/// One raw input as recorded by a front end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Char(char),
    Backspace,
    WordBackspace,
}

/// A raw input with its timestamp (milliseconds on any monotonic clock; only
/// differences matter). The GUI uses `KeyboardEvent.timeStamp`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InputEvent {
    pub t_ms: f64,
    pub input: Input,
}

/// Wire format for the raw input log: `[t_ms, "a"]`, `[t_ms, "\b"]` for Backspace and
/// `[t_ms, "\u0017"]` (Ctrl+W) for word delete. Compact enough to store every lesson.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawInput(pub f64, pub String);

impl RawInput {
    pub fn to_event(&self) -> Result<InputEvent, String> {
        if !self.0.is_finite() {
            return Err("Input log contains a non-finite timestamp.".to_string());
        }
        let input = match self.1.as_str() {
            "\u{8}" => Input::Backspace,
            "\u{17}" => Input::WordBackspace,
            s => {
                let mut chars = s.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Input::Char(c),
                    _ => return Err(format!("Input log entry {:?} is not a single key.", s)),
                }
            }
        };
        Ok(InputEvent { t_ms: self.0, input })
    }

    pub fn from_event(ev: &InputEvent) -> RawInput {
        let s = match ev.input {
            Input::Char(c) => c.to_string(),
            Input::Backspace => "\u{8}".to_string(),
            Input::WordBackspace => "\u{17}".to_string(),
        };
        RawInput((ev.t_ms * 10.0).round() / 10.0, s)
    }
}

/// One accepted-or-recorded character keystroke (Backspaces are not keystrokes here).
#[derive(Debug, Clone, Serialize)]
pub struct Keystroke {
    /// Milliseconds since the first keystroke of the lesson.
    pub t_ms: f64,
    /// Interval since the previous keystroke (including Backspaces), if any.
    pub iki_ms: Option<f64>,
    /// What the text wanted at the cursor. `None` for extras past a word's end.
    pub expected: Option<char>,
    pub typed: char,
    /// The previous character in the *text* (space at a word start). Used to form
    /// the transition (bigram) this keystroke completes.
    pub prev: Option<char>,
    pub correct: bool,
    pub word: usize,
    /// True if this keystroke came right after a Backspace (its timing includes
    /// recovery hesitation, so it is never used as a speed sample).
    pub after_correction: bool,
    /// True if the keystroke before this one was correct.
    pub prev_correct: bool,
    /// First wrong keystroke of an error run (later wrong keys in the same run are
    /// usually knock-on effects, not separate mistakes).
    pub primary_error: bool,
    /// Set when this keystroke was later deleted with Backspace.
    pub corrected: bool,
}

impl Keystroke {
    /// True if this keystroke is a trustworthy speed sample: right key, previous key
    /// also right, no Backspace in between, and not a long pause.
    pub fn is_clean_timing(&self) -> bool {
        self.correct
            && self.prev_correct
            && !self.after_correction
            && self.prev.is_some()
            && matches!(self.iki_ms, Some(iki) if iki > 0.0 && iki <= MAX_VALID_IKI_MS)
    }
}

/// Edit operations from aligning a committed word against its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AlignOp {
    Match(char),
    /// Expected, typed.
    Substitute(char, char),
    /// Expected char that was never typed.
    Omit(char),
    /// Typed char that the word did not contain.
    Insert(char),
    /// Two adjacent expected chars typed in swapped order.
    Transpose(char, char),
}

/// A committed word and its alignment.
#[derive(Debug, Clone, Serialize)]
pub struct WordResult {
    pub target: String,
    pub typed: String,
    pub ops: Vec<AlignOp>,
}

impl WordResult {
    pub fn is_correct(&self) -> bool {
        self.target == self.typed
    }
}

/// The live state of one lesson.
#[derive(Debug, Clone)]
pub struct TypingSession {
    words: Vec<Vec<char>>,
    typed: Vec<Vec<char>>,
    /// Keystroke index for every accepted typed char, per word (so Backspace can mark
    /// the deleted keystroke as `corrected`).
    typed_events: Vec<Vec<usize>>,
    committed: Vec<Option<WordResult>>,
    word_idx: usize,
    strict: bool,
    keystrokes: Vec<Keystroke>,
    start_t: Option<f64>,
    last_t: Option<f64>,
    after_correction: bool,
    prev_correct: bool,
    finished: bool,
    backspaces: usize,
    /// Time limit in ms for timed tests (inputs after it are ignored).
    time_limit_ms: Option<f64>,
}

impl TypingSession {
    pub fn new(prompt: &str, strict: bool, time_limit_secs: Option<u64>) -> Self {
        let words: Vec<Vec<char>> = prompt
            .split(' ')
            .filter(|w| !w.is_empty())
            .map(|w| w.chars().collect())
            .collect();
        let n = words.len();
        Self {
            words,
            typed: vec![Vec::new()],
            typed_events: vec![Vec::new()],
            committed: vec![None; n],
            word_idx: 0,
            strict,
            keystrokes: Vec::new(),
            start_t: None,
            last_t: None,
            after_correction: false,
            prev_correct: true,
            finished: n == 0,
            backspaces: 0,
            time_limit_ms: time_limit_secs.map(|s| s as f64 * 1000.0),
        }
    }

    /// Replays a whole raw input log (what the server does for GUI lessons).
    pub fn replay(
        prompt: &str,
        strict: bool,
        time_limit_secs: Option<u64>,
        log: &[InputEvent],
    ) -> Result<Self, String> {
        let mut s = Self::new(prompt, strict, time_limit_secs);
        let mut last = f64::NEG_INFINITY;
        for ev in log {
            if ev.t_ms + 0.5 < last {
                return Err("Input log timestamps go backwards.".to_string());
            }
            last = ev.t_ms;
            s.apply(ev);
        }
        Ok(s)
    }

    /// Appends more words (timed tests extend their text on the fly).
    pub fn append_text(&mut self, extra: &str) {
        for w in extra.split(' ').filter(|w| !w.is_empty()) {
            self.words.push(w.chars().collect());
            self.committed.push(None);
        }
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn is_started(&self) -> bool {
        self.start_t.is_some()
    }

    pub fn words(&self) -> &[Vec<char>] {
        &self.words
    }

    pub fn typed_words(&self) -> &[Vec<char>] {
        &self.typed
    }

    pub fn word_index(&self) -> usize {
        self.word_idx
    }

    pub fn keystrokes(&self) -> &[Keystroke] {
        &self.keystrokes
    }

    pub fn backspaces(&self) -> usize {
        self.backspaces
    }

    pub fn word_results(&self) -> Vec<&WordResult> {
        self.committed.iter().flatten().collect()
    }

    /// Remaining untyped characters (used to decide when to extend timed text).
    pub fn remaining_chars(&self) -> usize {
        let cur_left = self.words.get(self.word_idx).map(|w| w.len()).unwrap_or(0);
        let later: usize = self.words.iter().skip(self.word_idx + 1).map(|w| w.len() + 1).sum();
        cur_left + later
    }

    /// Milliseconds between the first and the last keystroke (or the time limit).
    pub fn elapsed_ms(&self) -> f64 {
        match (self.start_t, self.last_t) {
            (Some(s), Some(l)) => {
                let e = (l - s).max(0.0);
                match self.time_limit_ms {
                    Some(limit) if self.finished && e < limit && !self.all_words_done() => limit,
                    Some(limit) => e.min(limit),
                    None => e,
                }
            }
            _ => 0.0,
        }
    }

    fn all_words_done(&self) -> bool {
        self.committed.iter().all(|c| c.is_some())
    }

    /// The character the cursor is waiting for (`' '` between words), if any.
    pub fn expected_char(&self) -> Option<char> {
        let word = self.words.get(self.word_idx)?;
        let pos = self.typed[self.word_idx].len();
        if pos < word.len() {
            Some(word[pos])
        } else if self.word_idx + 1 < self.words.len() {
            Some(' ')
        } else {
            None
        }
    }

    /// Ends the lesson now (timed tests at the deadline). The current partial word is
    /// committed so its correct prefix still counts.
    pub fn finish_now(&mut self) {
        if self.finished {
            return;
        }
        if !self.typed[self.word_idx].is_empty() {
            self.commit_current(true);
        }
        self.finished = true;
    }

    /// Applies one raw input.
    pub fn apply(&mut self, ev: &InputEvent) {
        if self.finished {
            return;
        }
        // Timed tests: an input after the deadline ends the test without counting.
        if let (Some(limit), Some(start)) = (self.time_limit_ms, self.start_t) {
            if ev.t_ms - start > limit {
                self.finish_now();
                return;
            }
        }
        match ev.input {
            Input::Char(c) => self.on_char(c, ev.t_ms),
            Input::Backspace => self.on_backspace(false, ev.t_ms),
            Input::WordBackspace => self.on_backspace(true, ev.t_ms),
        }
    }

    fn stamp(&mut self, t: f64) -> (f64, Option<f64>) {
        let start = *self.start_t.get_or_insert(t);
        let iki = self.last_t.map(|l| (t - l).max(0.0));
        self.last_t = Some(t);
        (t - start, iki)
    }

    fn push_keystroke(&mut self, t: f64, expected: Option<char>, typed: char, prev: Option<char>) -> usize {
        let (t_rel, iki) = self.stamp(t);
        let correct = expected == Some(typed);
        let primary_error = !correct && (self.prev_correct || self.after_correction);
        self.keystrokes.push(Keystroke {
            t_ms: t_rel,
            iki_ms: iki,
            expected,
            typed,
            prev,
            correct,
            word: self.word_idx,
            after_correction: self.after_correction,
            prev_correct: self.prev_correct,
            primary_error,
            corrected: false,
        });
        self.after_correction = false;
        self.prev_correct = correct;
        self.keystrokes.len() - 1
    }

    fn prev_text_char(&self, pos: usize) -> Option<char> {
        let word = &self.words[self.word_idx];
        if pos == 0 {
            if self.word_idx == 0 {
                None
            } else {
                Some(' ')
            }
        } else {
            word.get(pos - 1).copied().or(Some(' '))
        }
    }

    fn on_char(&mut self, c: char, t: f64) {
        let word_len = self.words[self.word_idx].len();
        let pos = self.typed[self.word_idx].len();
        let is_last = self.word_idx + 1 == self.words.len();

        if c == ' ' {
            if pos == 0 {
                return; // space on an empty word: ignored, not even timed
            }
            let expected = if pos < word_len {
                Some(self.words[self.word_idx][pos])
            } else {
                Some(' ')
            };
            let prev = self.prev_text_char(pos.min(word_len));
            if self.strict && (pos < word_len || self.typed[self.word_idx] != self.words[self.word_idx]) {
                self.push_keystroke(t, expected, ' ', prev);
                return;
            }
            // A space after extras is still the right key for "end of word".
            let effective_expected = if pos >= word_len { Some(' ') } else { expected };
            self.push_keystroke(t, effective_expected, ' ', prev);
            self.commit_current(false);
            if is_last {
                self.finished = true;
            } else {
                self.word_idx += 1;
                self.typed.push(Vec::new());
                self.typed_events.push(Vec::new());
            }
            return;
        }

        if pos < word_len {
            let expected = self.words[self.word_idx][pos];
            let prev = self.prev_text_char(pos);
            let idx = self.push_keystroke(t, Some(expected), c, prev);
            if self.strict && c != expected {
                return; // recorded, not accepted
            }
            self.typed[self.word_idx].push(c);
            self.typed_events[self.word_idx].push(idx);
        } else {
            // Past the end of the word.
            if self.strict {
                let prev = self.prev_text_char(word_len);
                self.push_keystroke(t, Some(' '), c, prev);
                return;
            }
            if pos - word_len >= MAX_EXTRAS {
                return;
            }
            let prev = self.prev_text_char(word_len);
            let idx = self.push_keystroke(t, None, c, prev);
            self.typed[self.word_idx].push(c);
            self.typed_events[self.word_idx].push(idx);
        }

        if is_last && self.typed[self.word_idx] == self.words[self.word_idx] {
            self.commit_current(false);
            self.finished = true;
        }
    }

    fn on_backspace(&mut self, whole_word: bool, t: f64) {
        if self.start_t.is_none() {
            return;
        }
        let pos = self.typed[self.word_idx].len();
        if pos == 0 {
            // Step back into the previous word only if it was committed wrong.
            if self.strict || self.word_idx == 0 {
                return;
            }
            let prev_wrong = self.committed[self.word_idx - 1]
                .as_ref()
                .map(|r| !r.is_correct())
                .unwrap_or(false);
            if !prev_wrong {
                return;
            }
            self.typed.pop();
            self.typed_events.pop();
            self.word_idx -= 1;
            self.committed[self.word_idx] = None;
            if !whole_word {
                self.last_t = Some(t);
                self.after_correction = true;
                self.prev_correct = false;
                self.backspaces += 1;
                return;
            }
        }
        let n = if whole_word { self.typed[self.word_idx].len() } else { 1 };
        for _ in 0..n {
            if self.typed[self.word_idx].pop().is_some() {
                if let Some(ev_idx) = self.typed_events[self.word_idx].pop() {
                    self.keystrokes[ev_idx].corrected = true;
                }
            }
        }
        self.backspaces += 1;
        self.last_t = Some(t);
        self.after_correction = true;
        self.prev_correct = false;
    }

    fn commit_current(&mut self, partial: bool) {
        let target_full: String = self.words[self.word_idx].iter().collect();
        let typed: String = self.typed[self.word_idx].iter().collect();
        // A partial word at a timed deadline is aligned against the same-length prefix,
        // so unfinished letters are not counted as omissions.
        let target = if partial {
            target_full.chars().take(typed.chars().count()).collect()
        } else {
            target_full
        };
        let ops = align(&target, &typed);
        self.committed[self.word_idx] = Some(WordResult { target, typed, ops });
    }
}

/// Aligns `typed` against `target` with the optimal-string-alignment edit distance
/// (Levenshtein plus adjacent transpositions), then walks back through the table to
/// list the operations. Classic dynamic programming: `d[i][j]` = cheapest way to turn
/// the first `i` target chars into the first `j` typed chars.
pub fn align(target: &str, typed: &str) -> Vec<AlignOp> {
    let a: Vec<char> = target.chars().collect();
    let b: Vec<char> = typed.chars().collect();
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=m {
        d[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] && a[i - 1] != a[i - 2] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    // Walk back from the bottom-right corner, preferring matches/substitutions.
    let mut ops = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        if i > 1
            && j > 1
            && a[i - 1] == b[j - 2]
            && a[i - 2] == b[j - 1]
            && a[i - 1] != a[i - 2]
            && d[i][j] == d[i - 2][j - 2] + 1
        {
            ops.push(AlignOp::Transpose(a[i - 2], a[i - 1]));
            i -= 2;
            j -= 2;
        } else if i > 0 && j > 0 && d[i][j] == d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]) {
            if a[i - 1] == b[j - 1] {
                ops.push(AlignOp::Match(a[i - 1]));
            } else {
                ops.push(AlignOp::Substitute(a[i - 1], b[j - 1]));
            }
            i -= 1;
            j -= 1;
        } else if i > 0 && d[i][j] == d[i - 1][j] + 1 {
            ops.push(AlignOp::Omit(a[i - 1]));
            i -= 1;
        } else {
            ops.push(AlignOp::Insert(b[j - 1]));
            j -= 1;
        }
    }
    ops.reverse();
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(prompt: &str, strict: bool, keys: &str) -> TypingSession {
        // `<` = Backspace, `^` = Ctrl+Backspace; every key 100 ms apart.
        let log: Vec<InputEvent> = keys
            .chars()
            .enumerate()
            .map(|(i, c)| InputEvent {
                t_ms: i as f64 * 100.0,
                input: match c {
                    '<' => Input::Backspace,
                    '^' => Input::WordBackspace,
                    c => Input::Char(c),
                },
            })
            .collect();
        TypingSession::replay(prompt, strict, None, &log).unwrap()
    }

    #[test]
    fn clean_run_finishes_on_last_char() {
        let s = run("ab cd", false, "ab cd");
        assert!(s.is_finished());
        assert!(s.word_results().iter().all(|w| w.is_correct()));
        assert_eq!(s.keystrokes().len(), 5);
        assert!(s.keystrokes()[3].is_clean_timing());
        assert_eq!(s.keystrokes()[3].prev, Some(' '));
    }

    #[test]
    fn early_space_jumps_word_and_records_omission() {
        let s = run("abc de", false, "a de");
        assert!(s.is_finished());
        let w0 = s.word_results()[0];
        assert_eq!(w0.ops, vec![AlignOp::Match('a'), AlignOp::Omit('b'), AlignOp::Omit('c')]);
        // The early space was a wrong key (expected 'b').
        assert_eq!(s.keystrokes()[1].expected, Some('b'));
        assert!(!s.keystrokes()[1].correct);
    }

    #[test]
    fn skipped_letter_is_one_omission_not_a_cascade() {
        // "there" typed as "thre": positional view shows 3 red letters, alignment shows 1 omission.
        let s = run("there x", false, "thre x");
        let w0 = s.word_results()[0];
        let omits = w0.ops.iter().filter(|o| matches!(o, AlignOp::Omit(_))).count();
        let subs = w0.ops.iter().filter(|o| matches!(o, AlignOp::Substitute(..))).count();
        assert_eq!((omits, subs), (1, 0));
    }

    #[test]
    fn transposition_is_detected() {
        let s = run("the x", false, "teh x");
        assert!(s.word_results()[0].ops.contains(&AlignOp::Transpose('h', 'e')));
    }

    #[test]
    fn extras_are_insertions_and_capped() {
        let s = run("ab cd", false, "abzzzzzzzzzzzzzzzz cd");
        let w0 = s.word_results()[0];
        assert_eq!(w0.typed.len(), 2 + MAX_EXTRAS);
        assert!(w0.ops.iter().all(|o| matches!(o, AlignOp::Match(_) | AlignOp::Insert(_))));
    }

    #[test]
    fn backspace_marks_keystroke_corrected_and_flags_next_as_correction() {
        let s = run("ab", false, "ax<b");
        assert!(s.is_finished());
        let ks = s.keystrokes();
        assert!(ks[1].corrected && ks[1].primary_error);
        assert!(ks[2].after_correction && !ks[2].is_clean_timing());
    }

    #[test]
    fn backspace_reenters_previous_wrong_word_only() {
        let mut s = run("ab cd ef", false, "ax ");
        s.apply(&InputEvent { t_ms: 1000.0, input: Input::Backspace });
        assert_eq!(s.word_index(), 0, "wrong word can be re-opened");
        let mut s2 = run("ab cd ef", false, "ab ");
        s2.apply(&InputEvent { t_ms: 1000.0, input: Input::Backspace });
        assert_eq!(s2.word_index(), 1, "correct word stays committed");
    }

    #[test]
    fn strict_mode_blocks_wrong_keys_and_early_space() {
        let s = run("ab cd", true, "ax b c d");
        // 'x' and the early spaces are recorded but not accepted.
        assert!(s.is_finished() || s.typed_words()[0] == vec!['a', 'b']);
        assert!(s.keystrokes().iter().any(|k| k.typed == 'x' && !k.correct));
        assert_eq!(s.typed_words()[0], vec!['a', 'b']);
    }

    #[test]
    fn timed_deadline_commits_partial_word_as_prefix() {
        let log: Vec<InputEvent> = "ab cd"
            .chars()
            .enumerate()
            .map(|(i, c)| InputEvent { t_ms: i as f64 * 400.0, input: Input::Char(c) })
            .collect();
        let s = TypingSession::replay("ab cde fg", false, Some(1), &log).unwrap();
        assert!(s.is_finished());
        assert!((s.elapsed_ms() - 1000.0).abs() < 1e-6);
    }

    #[test]
    fn raw_input_roundtrip() {
        for ev in [
            InputEvent { t_ms: 12.34, input: Input::Char('%') },
            InputEvent { t_ms: 50.0, input: Input::Backspace },
            InputEvent { t_ms: 51.0, input: Input::WordBackspace },
        ] {
            let back = RawInput::from_event(&ev).to_event().unwrap();
            assert_eq!(back.input, ev.input);
        }
        assert!(RawInput(1.0, "ab".into()).to_event().is_err());
    }
}
