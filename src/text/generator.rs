//! Lesson text generator v3: choose real sentences, never build fake ones.
//!
//! v2 hit your weak spots by dropping single words between sentences ("patient. leader,
//! server. 4 be;"). It practised the right keys in text nobody ever types. v3 turns the
//! idea around: the text is always whole sentences in their original order, and the
//! targeting happens in *which* sentences are chosen.
//!
//! How a lesson is built:
//! 1. Collect candidates: every run of 1 to 4 consecutive sentences (or code lines) whose
//!    characters are all allowed.
//! 2. Score each one by how much more than usual it exercises the focus items. The score
//!    is a z-score: "how many standard deviations richer than the average candidate".
//! 3. Draw candidates at random, weighted by `exp(strength x score)`, by freshness (text
//!    typed recently is unlikely) and by coherence (two or more sentences beat one).
//! 4. After each draw, items that are now well covered count for less, so one lesson
//!    covers several weak spots.
//!
//! Before the whole alphabet is unlocked, complete sentences do not exist yet. Then the
//! candidates are real phrases cut from those sentences ("in the rest of"), and only when
//! even those are scarce, frequency-weighted words.

use crate::layout::is_typeable;
use crate::model::Domain;
use crate::text::corpus::{self, bare_word, domain_freq, fingerprint, passages, zipf_weight, Sentence, DIGIT_SLOT, WORDS};
use rand::Rng;
use std::collections::{BTreeSet, HashSet};

/// Below this many usable sentences, phrases are added to the candidates.
const MIN_SENTENCES: usize = 40;
/// Below this many phrases, plain word runs are added too.
const MIN_PHRASES: usize = 40;
/// Longest run of sentences served from one passage.
const MAX_RUN: usize = 4;

/// Everything the generator needs for one lesson.
pub struct GenRequest<'a> {
    /// Characters the lesson may contain (Space is always allowed).
    pub allowed: &'a BTreeSet<char>,
    /// Items to target with their importance: a key (`"-"`), a transition (`"th"`), a word
    /// start (`" t"`), a word end (`"e "`) or a whole word (`"because"`). The coach sets
    /// weights from each item's WPM cost, so practice time follows the payoff.
    pub focus: &'a [(String, f64)],
    /// How strongly to prefer text rich in the focus items (0 = ignore them, 1 = maximum).
    pub strength: f64,
    pub domain: Domain,
    /// Approximate lesson length in characters.
    pub target_chars: usize,
    /// Fingerprints of recently typed sentences, oldest first.
    pub recent: &'a [u64],
}

/// The finished text and what it is made of.
#[derive(Debug, Clone, Default)]
pub struct Generated {
    pub text: String,
    /// Word indexes after which the display starts a new row.
    pub breaks: Vec<usize>,
    /// Fingerprints of the sentences used.
    pub used: Vec<u64>,
}

/// A piece of text that could go into the lesson.
struct Candidate {
    /// One entry per row (several for code, one for prose).
    rows: Vec<String>,
    ids: Vec<u64>,
    /// Preference that has nothing to do with the focus (coherence, word frequency).
    weight: f64,
    chars: usize,
}

impl Candidate {
    fn new(rows: Vec<String>, ids: Vec<u64>, weight: f64) -> Self {
        let chars = rows.iter().map(|r| r.chars().count() + 1).sum();
        Self { rows, ids, weight, chars }
    }

    fn text(&self) -> String {
        self.rows.join(" ")
    }
}

/// Builds an adaptive lesson.
pub fn generate<R: Rng>(req: &GenRequest, rng: &mut R) -> Generated {
    let mut pool = sentence_runs(req);
    if pool.iter().flat_map(|c| &c.ids).collect::<HashSet<_>>().len() < MIN_SENTENCES {
        let phrases = phrases(req);
        if phrases.len() < MIN_PHRASES {
            pool.extend(word_runs(req, 150, rng));
        }
        pool.extend(phrases);
    }
    assemble(req, pool, rng)
}

/// A short drill: phrases of real sentences (or whole code lines), each containing at
/// least one of the items. Empty text if nothing in the corpus contains any of them.
pub fn drill<R: Rng>(req: &GenRequest, rng: &mut R) -> Generated {
    let mut pool = Vec::new();
    for d in Domain::ALL {
        for s in passages(d).iter().flat_map(|p| &p.sentences) {
            if !usable(s.text, d, req.allowed) {
                continue;
            }
            if d == Domain::Code {
                pool.push(Candidate::new(vec![s.text.to_string()], vec![s.id], 0.3));
                continue;
            }
            let words: Vec<&str> = s.text.split(' ').collect();
            let n = words.len().min(6);
            for w in words.windows(n) {
                pool.push(Candidate::new(vec![w.join(" ")], vec![s.id], 1.0));
            }
        }
    }
    pool.retain(|c| {
        let t = c.text();
        req.focus.iter().any(|(item, _)| count_item(&t, item) > 0.0)
    });
    // A beginner has no complete sentences yet: use the same phrases and words as lessons.
    if pool.is_empty() {
        return generate(req, rng);
    }
    assemble(req, pool, rng)
}

/// Untargeted text for timed tests: ordinary prose, so the score is your real-world speed.
pub fn benchmark<R: Rng>(target_chars: usize, recent: &[u64], rng: &mut R) -> Generated {
    let allowed: BTreeSet<char> = (' '..='~').collect();
    generate(
        &GenRequest { allowed: &allowed, focus: &[], strength: 0.0, domain: Domain::Prose, target_chars, recent },
        rng,
    )
}

/// True if a drill on this item can be built from real text.
pub fn is_drillable(item: &str) -> bool {
    match item.chars().count() {
        0 => false,
        1 | 2 => Domain::ALL.into_iter().any(|d| {
            let f = domain_freq(d);
            f.bigrams.contains_key(item) || item.chars().count() == 1 && f.chars.keys().any(|c| item.starts_with(*c))
        }),
        _ => corpus::vocabulary().contains(item),
    }
}

/// How often `text` contains a focus item. Digit slots count as a third of a digit,
/// because `fill_slots` leans towards the digits you need.
pub fn count_item(text: &str, item: &str) -> f64 {
    if item.chars().count() > 2 {
        return text.split(' ').filter(|w| bare_word(w) == item).count() as f64;
    }
    let padded = format!(" {} ", text);
    // Counted by position, not with `matches`, so "ll" is found twice in "lll".
    let mut n = padded.char_indices().filter(|(i, _)| padded[*i..].starts_with(item)).count() as f64;
    if item.len() == 1 && item.as_bytes()[0].is_ascii_digit() {
        n += padded.matches(DIGIT_SLOT).count() as f64 / 3.0;
    }
    n
}

// ---------------------------------------------------------------------------
// Candidates.
// ---------------------------------------------------------------------------

/// True if every character of a sentence is allowed (a digit slot needs enough digits to
/// make plausible numbers).
fn usable(text: &str, domain: Domain, allowed: &BTreeSet<char>) -> bool {
    text.chars().all(|c| {
        if c == DIGIT_SLOT && domain != Domain::Code {
            allowed.iter().filter(|d| ('2'..='9').contains(*d)).count() >= 3
        } else {
            c == ' ' || allowed.contains(&c)
        }
    })
}

/// Every run of consecutive usable sentences, up to `MAX_RUN` long. Code runs may be
/// longer, because code lines are short.
fn sentence_runs(req: &GenRequest) -> Vec<Candidate> {
    let code = req.domain == Domain::Code;
    let max_run = if code { 9 } else { MAX_RUN };
    let mut out = Vec::new();
    for p in passages(req.domain) {
        for start in 0..p.sentences.len() {
            let mut run: Vec<&Sentence> = Vec::new();
            for s in p.sentences[start..].iter().take(max_run) {
                if !usable(s.text, req.domain, req.allowed) {
                    break;
                }
                run.push(s);
                let texts = run.iter().map(|s| s.text.to_string());
                let rows: Vec<String> = if code { texts.collect() } else { vec![texts.collect::<Vec<_>>().join(" ")] };
                // The whole passage reads best. A lone sentence, a run that starts in the
                // middle, or code that stops half way loses its context. Those stay
                // possible (they fill gaps and target well), but they are the exception.
                let whole = run.len() == p.sentences.len();
                let mut coherence = match run.len() {
                    1 if !whole => 0.05,
                    2 if !whole => 0.4,
                    _ => 1.0,
                };
                if start > 0 {
                    coherence *= if code { 0.05 } else { 0.25 };
                }
                if code && !whole {
                    coherence *= 0.3;
                }
                out.push(Candidate::new(rows, run.iter().map(|s| s.id).collect(), coherence));
            }
        }
    }
    out
}

/// Real phrases for people who have not unlocked everything: each sentence is reduced to
/// what they can type, then cut wherever a word is still impossible.
fn phrases(req: &GenRequest) -> Vec<Candidate> {
    let ok = |c: char| req.allowed.contains(&c);
    // Without a full stop, a capital in the middle of a row would look like a mistake.
    let keep_case = ok('.') && ok('T');
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    // Prose is always used as well: code reduced to its letters is not worth typing.
    let domains: &[Domain] = if req.domain == Domain::Finance { &[Domain::Finance, Domain::Prose] } else { &[Domain::Prose] };
    for s in domains.iter().flat_map(|d| passages(*d)).flat_map(|p| &p.sentences) {
        let text = if keep_case { s.text.to_string() } else { s.text.to_ascii_lowercase() };
        // Locked punctuation around words is dropped; a locked hyphen becomes a space.
        let reduced: String = text
            .chars()
            .filter_map(|c| match c {
                '-' if !ok('-') => Some(' '),
                ',' | '.' | ';' | ':' | '?' | '!' | '"' | '(' | ')' if !ok(c) => None,
                c => Some(c),
            })
            .collect();
        let words: Vec<&str> = reduced.split_whitespace().collect();
        for run in words.split(|w| !usable(w, Domain::Prose, req.allowed)) {
            if run.len() < 3 && run.len() < words.len() {
                continue;
            }
            // Cut long runs into comfortable pieces.
            for piece in run.chunks(12).filter(|p| p.len() >= 3) {
                let t = piece.join(" ");
                let id = fingerprint(&t);
                if seen.insert(id) {
                    let weight = (piece.len() as f64 / 6.0).min(1.5);
                    out.push(Candidate::new(vec![t], vec![id], weight));
                }
            }
        }
    }
    out
}

/// Frequency-weighted word runs, for the first few unlocked letters only.
fn word_runs<R: Rng>(req: &GenRequest, n: usize, rng: &mut R) -> Vec<Candidate> {
    let allowed = req.allowed;
    let mut seen = HashSet::new();
    let mut words: Vec<(String, f64)> = WORDS
        .iter()
        .filter(|w| seen.insert(**w))
        .enumerate()
        .filter(|(_, w)| w.chars().all(|c| allowed.contains(&c)))
        // The square root flattens the curve, or "to a to the" fills every row.
        .map(|(rank, w)| (w.to_string(), zipf_weight(rank).sqrt()))
        .collect();
    if words.len() < 15 {
        words.extend(pseudo_words(allowed, 30, rng).into_iter().map(|w| (w, zipf_weight(100).sqrt())));
    }
    // There is no sentence to protect here, so lean towards words with the focus items.
    let weights: Vec<f64> = words
        .iter()
        .map(|(t, w)| w * if req.focus.iter().any(|(f, _)| count_item(t, f) > 0.0) { 1.0 + 4.0 * req.strength } else { 1.0 })
        .collect();
    (0..n)
        .filter_map(|_| {
            let mut run: Vec<&str> = Vec::new();
            for _ in 0..rng.gen_range(4..=7) {
                let w = words[weighted_index(&weights, rng)?].0.as_str();
                if run.last() != Some(&w) {
                    run.push(w);
                }
            }
            let t = run.join(" ");
            let id = fingerprint(&t);
            Some(Candidate::new(vec![t], vec![id], 0.4))
        })
        .collect()
}

/// Pronounceable letter strings for beginners (keybr-style): a Markov chain over real
/// English letter transitions, restricted to the allowed letters.
fn pseudo_words<R: Rng>(allowed: &BTreeSet<char>, n: usize, rng: &mut R) -> Vec<String> {
    let letters: Vec<char> = allowed.iter().copied().filter(|c| c.is_ascii_lowercase()).collect();
    if letters.len() < 2 {
        return letters.iter().map(|c| c.to_string().repeat(2)).collect();
    }
    let freq = domain_freq(Domain::Prose);
    let bg = |a: char, b: char| -> f64 {
        let mut k = String::new();
        k.push(a);
        k.push(b);
        freq.bigrams.get(&k).copied().unwrap_or(0.0) + 1e-5
    };
    let mut out = BTreeSet::new();
    let mut tries = 0;
    while out.len() < n && tries < n * 20 {
        tries += 1;
        let len = rng.gen_range(2..=5);
        let starts: Vec<f64> = letters.iter().map(|&c| bg(' ', c)).collect();
        let mut cur = letters[weighted_index(&starts, rng).unwrap_or(0)];
        let mut w = String::from(cur);
        for _ in 1..len {
            let next: Vec<f64> = letters.iter().map(|&c| bg(cur, c)).collect();
            cur = letters[weighted_index(&next, rng).unwrap_or(0)];
            w.push(cur);
        }
        out.insert(w);
    }
    out.into_iter().collect()
}

// ---------------------------------------------------------------------------
// Scoring and assembly.
// ---------------------------------------------------------------------------

/// Draws candidates until the lesson is long enough, then fills in the digits.
fn assemble<R: Rng>(req: &GenRequest, pool: Vec<Candidate>, rng: &mut R) -> Generated {
    // hits[i][k]: how often candidate i contains focus item k.
    let hits: Vec<Vec<f64>> = pool
        .iter()
        .map(|c| {
            let t = c.text();
            req.focus.iter().map(|(item, _)| count_item(&t, item)).collect()
        })
        .collect();
    let scores = z_scores(&pool, &hits);
    let freshness: Vec<f64> = pool.iter().map(|c| freshness(&c.ids, req.recent)).collect();

    let mut covered = vec![0.0f64; req.focus.len()];
    let mut taken: HashSet<u64> = HashSet::new();
    let mut picks: Vec<usize> = Vec::new();
    let mut total = 0usize;
    // Stop at 85%: one more passage would overshoot by more than it adds.
    while (total as f64) < req.target_chars as f64 * 0.85 {
        let room = req.target_chars.saturating_sub(total) + 40;
        // Items you have already met several times in this lesson matter less now.
        let need: Vec<f64> = req.focus.iter().zip(&covered).map(|((_, w), n)| w / (1.0 + n / 4.0)).collect();
        // Averaging several z-scores shrinks their spread (highs and lows cancel out).
        // Dividing by the root of the summed squares instead of the sum undoes that, so
        // `strength` means the same thing with one focus item as with four.
        let need_norm = need.iter().map(|n| n * n).sum::<f64>().sqrt();
        let weights = |limit: usize| -> Vec<f64> {
            pool.iter()
                .enumerate()
                .map(|(i, c)| {
                    if c.chars > limit || c.ids.iter().any(|id| taken.contains(id)) {
                        return 0.0;
                    }
                    let score = if need_norm > 0.0 {
                        scores[i].iter().zip(&need).map(|(z, n)| z * n).sum::<f64>() / need_norm
                    } else {
                        0.0
                    };
                    // Longer pieces fill the lesson with fewer jumps between topics.
                    let fill = (c.chars as f64 / room as f64).min(1.0).sqrt();
                    c.weight * fill * freshness[i] * (STRENGTH_SCALE * req.strength * score).exp()
                })
                .collect()
        };
        // If nothing short enough is left, take anything rather than end early.
        let Some(i) = weighted_index(&weights(room), rng).or_else(|| weighted_index(&weights(usize::MAX), rng)) else {
            break;
        };
        for (n, h) in covered.iter_mut().zip(&hits[i]) {
            *n += h;
        }
        taken.extend(&pool[i].ids);
        total += pool[i].chars;
        picks.push(i);
    }

    let mut rows: Vec<String> = Vec::new();
    let mut breaks = Vec::new();
    let mut words = 0usize;
    for row in picks.iter().flat_map(|i| &pool[*i].rows) {
        words += row.split(' ').count();
        breaks.push(words - 1);
        rows.push(row.clone());
    }
    breaks.pop(); // no break after the last row
    let text = rows.join(" ");
    // Code and the beginner texts contain no slots, only literal characters.
    let text = if req.domain == Domain::Code { text } else { fill_slots(&text, req, rng) };
    Generated { text, breaks, used: picks.iter().flat_map(|i| pool[*i].ids.clone()).collect() }
}

/// Turns the score into odds: at strength 0.6 a candidate one standard deviation richer
/// than average is about 6 times as likely.
const STRENGTH_SCALE: f64 = 3.0;

/// Per candidate and focus item: how many standard deviations its hit rate lies above the
/// pool's average. Rates are per character, so long and short candidates compare fairly,
/// and dividing by the spread lets a rare `%` and a common `e` count alike.
fn z_scores(pool: &[Candidate], hits: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let items = hits.first().map_or(0, Vec::len);
    let n = pool.len().max(1) as f64;
    let rate = |i: usize, k: usize| hits[i][k] / pool[i].chars as f64;
    let stats: Vec<(f64, f64)> = (0..items)
        .map(|k| {
            let mean = (0..pool.len()).map(|i| rate(i, k)).sum::<f64>() / n;
            let var = (0..pool.len()).map(|i| (rate(i, k) - mean).powi(2)).sum::<f64>() / n;
            (mean, var.sqrt())
        })
        .collect();
    (0..pool.len())
        .map(|i| {
            stats
                .iter()
                .enumerate()
                .map(|(k, (mean, sd))| if *sd > 1e-12 { ((rate(i, k) - mean) / sd).clamp(-3.0, 3.0) } else { 0.0 })
                .collect()
        })
        .collect()
}

/// 1.0 for text you have not typed lately, close to 0 for something you just typed,
/// recovering as other sentences come after it.
fn freshness(ids: &[u64], recent: &[u64]) -> f64 {
    ids.iter()
        .filter_map(|id| recent.iter().rposition(|r| r == id))
        .map(|pos| {
            let age = (recent.len() - pos) as f64 / RECENT_LIMIT as f64;
            0.01 + 0.4 * age * age
        })
        .fold(1.0, f64::min)
}

/// How many served sentences the profile remembers.
pub const RECENT_LIMIT: usize = 500;

/// Replaces every `#` with a digit. Half the time it is one of the focus digits (if there
/// are any), so practising "4" means meeting it in real-looking numbers.
fn fill_slots<R: Rng>(text: &str, req: &GenRequest, rng: &mut R) -> String {
    let digits: Vec<char> = req.allowed.iter().copied().filter(char::is_ascii_digit).collect();
    let wanted: Vec<char> = req
        .focus
        .iter()
        .flat_map(|(item, _)| item.chars())
        .filter(|c| digits.contains(c))
        .collect();
    let template: Vec<char> = text.chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(template.len());
    for (i, &c) in template.iter().enumerate() {
        if c != DIGIT_SLOT {
            out.push(c);
            continue;
        }
        // The first digit of a number is never 0, and a number on its own is never 1
        // ("about 1 months").
        let first = i == 0 || !matches!(template[i - 1], '.' | ',' | '#' | '0'..='9');
        let alone = first && !template.get(i + 1).is_some_and(|n| *n == DIGIT_SLOT || n.is_ascii_digit());
        let fits = |d: &&char| !(first && **d == '0' || alone && **d == '1');
        let pick = |list: &[char], rng: &mut R| -> Option<char> {
            let ok: Vec<&char> = list.iter().filter(fits).collect();
            if ok.is_empty() { None } else { Some(*ok[rng.gen_range(0..ok.len())]) }
        };
        let digit = if rng.gen_bool(0.5) { pick(&wanted, rng) } else { None };
        out.push(digit.or_else(|| pick(&digits, rng)).expect("`usable` guarantees digits for a slot"));
    }
    out.into_iter().collect()
}

/// Picks an index with probability proportional to its weight.
pub fn weighted_index<R: Rng>(weights: &[f64], rng: &mut R) -> Option<usize> {
    let total: f64 = weights.iter().filter(|w| w.is_finite() && **w > 0.0).sum();
    if total <= 0.0 {
        return None;
    }
    let mut x = rng.gen_range(0.0..total);
    for (i, w) in weights.iter().enumerate() {
        if !(w.is_finite() && *w > 0.0) {
            continue;
        }
        if x < *w {
            return Some(i);
        }
        x -= w;
    }
    weights.iter().rposition(|w| w.is_finite() && *w > 0.0)
}

// ---------------------------------------------------------------------------
// Custom text.
// ---------------------------------------------------------------------------

/// Result of cleaning pasted text.
#[derive(Debug, Clone)]
pub struct CleanText {
    pub text: String,
    /// Typographic characters that were mapped to ASCII (`'’' -> '\''`), for the UI.
    pub replaced: Vec<(char, char)>,
}

/// Maps typographic punctuation to what a keyboard can type, collapses whitespace, and
/// fails loudly (listing the characters) if anything is still untypeable.
pub fn clean_custom_text(raw: &str) -> Result<CleanText, String> {
    let mut replaced: Vec<(char, char)> = Vec::new();
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        let m = match c {
            '\u{2018}' | '\u{2019}' | '\u{201B}' | '\u{2032}' => Some('\''),
            '\u{201C}' | '\u{201D}' | '\u{201F}' | '\u{2033}' => Some('"'),
            '\u{2013}' | '\u{2014}' | '\u{2212}' | '\u{2010}' | '\u{2011}' => Some('-'),
            '\u{00A0}' | '\t' | '\n' | '\r' | '\u{2009}' | '\u{202F}' => Some(' '),
            _ => None,
        };
        match m {
            Some(r) => {
                if !c.is_whitespace() && !replaced.iter().any(|(a, _)| *a == c) {
                    replaced.push((c, r));
                }
                out.push(r);
            }
            None if c == '\u{2026}' => {
                if !replaced.iter().any(|(a, _)| *a == c) {
                    replaced.push((c, '.'));
                }
                out.push_str("...");
            }
            None => out.push(c),
        }
    }
    let text = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let bad: BTreeSet<char> = text.chars().filter(|c| !is_typeable(*c)).collect();
    if !bad.is_empty() {
        let list: Vec<String> = bad.iter().map(|c| format!("'{}' (U+{:04X})", c, *c as u32)).collect();
        return Err(format!(
            "Custom text has characters a US keyboard cannot type: {}. Remove or replace them.",
            list.join(", ")
        ));
    }
    if text.is_empty() {
        return Err("Custom text is empty.".to_string());
    }
    Ok(CleanText { text, replaced })
}

/// The next passage of a pack starting at `pos` (about `max_chars` long, cut at a
/// sentence end when possible). Returns the passage and the position after it.
pub fn next_passage(text: &str, pos: usize, max_chars: usize) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let start = if pos >= chars.len() { 0 } else { pos };
    let rest: String = chars[start..].iter().collect();
    if rest.chars().count() <= max_chars {
        return (rest.trim().to_string(), chars.len());
    }
    let window: Vec<char> = rest.chars().take(max_chars).collect();
    let mut cut = None;
    for i in (max_chars / 2..window.len()).rev() {
        if matches!(window[i], '.' | '?' | '!') && window.get(i + 1) == Some(&' ') {
            cut = Some(i + 1);
            break;
        }
    }
    let cut = cut.unwrap_or_else(|| window.iter().rposition(|c| *c == ' ').unwrap_or(window.len()));
    let passage: String = window[..cut].iter().collect();
    (passage.trim().to_string(), start + cut + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    fn set(s: &str) -> BTreeSet<char> {
        s.chars().collect()
    }

    fn everything() -> BTreeSet<char> {
        (' '..='~').collect()
    }

    fn focus(items: &[&str]) -> Vec<(String, f64)> {
        items.iter().map(|s| (s.to_string(), 1.0)).collect()
    }

    fn request<'a>(allowed: &'a BTreeSet<char>, focus: &'a [(String, f64)], strength: f64, domain: Domain) -> GenRequest<'a> {
        GenRequest { allowed, focus, strength, domain, target_chars: 280, recent: &[] }
    }

    #[test]
    fn output_never_contains_locked_keys() {
        let mut rng = StdRng::seed_from_u64(7);
        let targets = focus(&["-", "e;", " t", "th"]);
        for allowed in ["etaoin", "etaoinshrdlu", "abcdefghijklmnopqrstuvwxyz", "etaoinshrdlucmfwypvbgkjqxz,.-'(;"] {
            let allowed = set(allowed);
            for domain in Domain::ALL {
                for _ in 0..10 {
                    let g = generate(&request(&allowed, &targets, 0.5, domain), &mut rng);
                    assert!(!g.text.is_empty());
                    assert!(!g.text.contains("  ") && g.text.trim() == g.text);
                    for c in g.text.chars() {
                        assert!(c == ' ' || allowed.contains(&c), "locked {:?} in {:?}", c, g.text);
                    }
                }
            }
        }
    }

    /// The point of v3: with the alphabet unlocked, every row is a run of whole sentences.
    #[test]
    fn full_keyboard_lessons_are_only_whole_sentences() {
        let mut rng = StdRng::seed_from_u64(21);
        let all = everything();
        let targets = focus(&[")", "th", "q", "%"]);
        for domain in [Domain::Prose, Domain::Finance] {
            // Compare with digits blanked out, because slots are filled at random.
            let blank = |s: &str| s.chars().map(|c| if c.is_ascii_digit() || c == '#' { '#' } else { c }).collect::<String>();
            let known: HashSet<String> = passages(domain).iter().flat_map(|p| &p.sentences).map(|s| blank(s.text)).collect();
            for _ in 0..40 {
                let g = generate(&request(&all, &targets, 0.6, domain), &mut rng);
                assert!(!g.text.contains(DIGIT_SLOT), "unfilled slot in {:?}", g.text);
                assert!((200..=400).contains(&g.text.len()), "length {} for {:?}", g.text.len(), g.text);
                let words: Vec<&str> = g.text.split(' ').collect();
                let mut start = 0;
                for end in g.breaks.iter().map(|b| b + 1).chain([words.len()]) {
                    let row = words[start..end].join(" ");
                    for s in corpus::split_sentences(&row) {
                        assert!(known.contains(&blank(s)), "not a corpus sentence: {s:?}");
                    }
                    start = end;
                }
            }
        }
    }

    #[test]
    fn stronger_targeting_means_more_practice() {
        let mut rng = StdRng::seed_from_u64(3);
        let all = everything();
        for item in ["q", "th", "(", " w", ";", "7"] {
            let f = focus(&[item]);
            let mut rate = |strength: f64| -> f64 {
                let texts: Vec<String> = (0..60).map(|_| generate(&request(&all, &f, strength, Domain::Prose), &mut rng).text).collect();
                texts.iter().map(|t| count_item(t, item)).sum::<f64>() / texts.iter().map(|t| t.len()).sum::<usize>() as f64
            };
            let (none, full) = (rate(0.0), rate(0.6));
            println!("{item:?}: {:.2} -> {:.2} per 100 characters ({:.1}x)", none * 100.0, full * 100.0, full / none);
            assert!(full > none * 1.25, "{item:?} {none} -> {full}");
        }
    }

    #[test]
    fn recently_typed_sentences_do_not_come_back_soon() {
        let mut rng = StdRng::seed_from_u64(5);
        let all = everything();
        let f = focus(&["th", ")"]);
        let mut recent: Vec<u64> = Vec::new();
        let mut repeats = 0;
        for _ in 0..40 {
            let g = generate(&GenRequest { recent: &recent, ..request(&all, &f, 0.6, Domain::Prose) }, &mut rng);
            repeats += g.used.iter().filter(|id| recent.iter().rev().take(80).any(|r| r == *id)).count();
            recent.extend(&g.used);
        }
        assert!(repeats <= 3, "{repeats} sentences came back within 80");
    }

    #[test]
    fn code_lessons_keep_lines_apart() {
        let mut rng = StdRng::seed_from_u64(13);
        let all = everything();
        let g = generate(&request(&all, &[], 0.0, Domain::Code), &mut rng);
        assert!(!g.breaks.is_empty());
        assert!(*g.breaks.last().unwrap() < g.text.split(' ').count() - 1);
    }

    #[test]
    fn drills_are_real_phrases_full_of_the_target() {
        let mut rng = StdRng::seed_from_u64(9);
        let all = everything();
        for item in ["x", "ex", ";", "because", "="] {
            let f = focus(&[item]);
            let g = drill(&GenRequest { target_chars: 120, ..request(&all, &f, 1.0, Domain::Prose) }, &mut rng);
            println!("{item}: {}", g.text);
            assert!(count_item(&g.text, item) >= 3.0, "{item}: {}", g.text);
        }
    }

    #[test]
    fn digit_slots_make_plausible_numbers() {
        let mut rng = StdRng::seed_from_u64(2);
        let all = everything();
        let f = focus(&["4"]);
        for _ in 0..200 {
            let t = fill_slots("$#.# in # days, ##0 of #,###", &request(&all, &f, 0.5, Domain::Finance), &mut rng);
            assert!(!t.contains("$0") && !t.contains("in 1 days") && !t.contains(", 0"), "{t}");
        }
    }

    #[test]
    fn counting_handles_edges_overlaps_and_words() {
        assert_eq!(count_item("the lll tent", " t"), 2.0);
        assert_eq!(count_item("the tent", "t "), 1.0);
        assert_eq!(count_item("lll", "ll"), 2.0);
        assert_eq!(count_item("\"Because,\" he said, because.", "because"), 2.0);
    }

    #[test]
    fn beginners_get_pronounceable_pseudo_words() {
        let mut rng = StdRng::seed_from_u64(1);
        assert!(pseudo_words(&set("etaoin"), 30, &mut rng).len() >= 15);
    }

    #[test]
    #[ignore = "prints sample lessons to read by eye: cargo test samples -- --ignored --nocapture"]
    fn samples() {
        let mut rng = StdRng::seed_from_u64(99);
        for letters in ["etaoin", "etaoinshrdlu", "etaoinshrdlucmfwyp.,"] {
            println!("[{letters}] {}\n", generate(&request(&set(letters), &focus(&["h", "o "]), 0.35, Domain::Prose), &mut rng).text);
        }
        for d in Domain::ALL {
            for _ in 0..3 {
                println!("[{d:?}] {}\n", generate(&request(&everything(), &focus(&[")", "de", ",", "4"]), 0.6, d), &mut rng).text);
            }
        }
    }

    #[test]
    fn custom_text_maps_smart_quotes_and_rejects_untypeable() {
        let c = clean_custom_text("It\u{2019}s \u{201C}fine\u{201D}\u{2014}really\u{2026}\n ok").unwrap();
        assert_eq!(c.text, "It's \"fine\"-really... ok");
        assert_eq!(c.replaced.len(), 5);
        assert!(clean_custom_text("na\u{00EF}ve caf\u{00E9}").is_err());
        assert!(clean_custom_text("   ").is_err());
    }

    #[test]
    fn passages_cut_at_sentence_ends_and_wrap() {
        let text = "One two three. Four five six. Seven eight nine ten.";
        let (p, next) = next_passage(text, 0, 32);
        assert_eq!(p, "One two three. Four five six.");
        let (p2, end) = next_passage(text, next, 32);
        assert_eq!(p2, "Seven eight nine ten.");
        assert_eq!(end, text.chars().count());
        let (p3, _) = next_passage(text, end, 32);
        assert_eq!(p3, "One two three. Four five six.");
    }
}
