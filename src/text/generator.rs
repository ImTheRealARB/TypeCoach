//! Lesson text generator v2.
//!
//! A lesson mixes two kinds of text:
//! - **Natural chunks**: whole sentences or code lines from `corpus`, used whenever all
//!   their characters are allowed. This is what makes practice transfer to real typing.
//! - **Targeted units**: words (or small real-world patterns like `(word)` or `14%`) that
//!   contain the items the skill model says cost you the most.
//!
//! The share of characters spent on targeted units follows `density` (the controller in
//! `engine::skill` sets it from your recent accuracy). Every character of the output is
//! guaranteed to be in the allowed set, so a lesson never contains a locked key, and
//! patterns are real shapes people type (no glued "Franken-tokens" like `rate--5`).

use crate::layout::is_typeable;
use crate::text::corpus::{self, zipf_weight, CODE, DOMAIN_WORDS, FINANCE, PROSE, WORDS};
use rand::seq::SliceRandom;
use rand::Rng;
use std::collections::{BTreeSet, HashMap, HashSet};

/// Where natural chunks come from, as weights for (prose, code, finance).
#[derive(Debug, Clone, Copy)]
pub struct DomainWeights(pub f64, pub f64, pub f64);

/// Everything the generator needs for one lesson.
pub struct GenRequest<'a> {
    /// Characters the lesson may contain (Space is always allowed).
    pub allowed: &'a BTreeSet<char>,
    /// Items to target with their share of the targeted text: a key (`"-"`), a
    /// transition (`"th"`), a word start (`" t"`) or a word end (`"e "`). The coach
    /// sets weights from each item's WPM cost, so practice time follows the payoff.
    pub focus: &'a [(String, f64)],
    /// Target share of characters spent on targeted units (0..1).
    pub density: f64,
    pub domains: DomainWeights,
    /// Approximate lesson length in characters.
    pub target_chars: usize,
}

/// One candidate word and its sampling weight.
#[derive(Debug, Clone)]
struct Word {
    text: String,
    weight: f64,
}

/// Builds an adaptive lesson.
pub fn generate<R: Rng>(req: &GenRequest, rng: &mut R) -> String {
    let allowed = |c: char| c == ' ' || req.allowed.contains(&c);
    let words = word_pool(req.allowed, rng);
    let chunks = chunk_pools(&allowed);
    let mut out: Vec<String> = Vec::new();
    let mut used: HashMap<String, u32> = HashMap::new();
    let (mut targeted_chars, mut total_chars) = (0usize, 0usize);
    let mut guard = 0;

    while total_chars < req.target_chars && guard < 500 {
        guard += 1;
        let remaining = req.target_chars - total_chars;
        let want_targeted = !req.focus.is_empty()
            && (total_chars == 0 && req.density > 0.0
                || (targeted_chars as f64) < req.density * total_chars as f64);

        let mut piece: Option<String> = None;
        let mut is_targeted = false;
        if want_targeted {
            let weights: Vec<f64> = req.focus.iter().map(|(_, w)| *w).collect();
            if let Some(i) = weighted_index(&weights, rng) {
                piece = targeted_unit(&req.focus[i].0, &words, &allowed, &used, rng);
                is_targeted = piece.is_some();
            }
        }
        if piece.is_none() {
            piece = natural_chunk(&chunks, req.domains, remaining, &used, rng)
                .or_else(|| word_run(&words, &used, rng));
        }
        let Some(p) = piece else { break };
        if out.last() == Some(&p) {
            continue;
        }
        *used.entry(p.clone()).or_insert(0) += 1;
        total_chars += p.chars().count() + 1;
        if is_targeted {
            targeted_chars += p.chars().count() + 1;
        }
        out.push(p);
    }
    out.join(" ")
}

/// Untargeted benchmark text for timed tests: lowercase words from the 200 most common,
/// like Monkeytype's default English test, so scores stay comparable over time.
pub fn benchmark_text<R: Rng>(target_chars: usize, rng: &mut R) -> String {
    let pool: Vec<&str> = dedup(WORDS).into_iter().take(200).collect();
    let mut out: Vec<&str> = Vec::new();
    let mut len = 0;
    while len < target_chars {
        let w = *pool.choose(rng).expect("word list is not empty");
        if out.last() == Some(&w) {
            continue;
        }
        len += w.len() + 1;
        out.push(w);
    }
    out.join(" ")
}

fn dedup(list: &[&'static str]) -> Vec<&'static str> {
    let mut seen = HashSet::new();
    list.iter().copied().filter(|w| seen.insert(*w)).collect()
}

/// Allowed real words (Zipf-weighted), capitalised variants once capitals are allowed,
/// and pronounceable pseudo-words when a beginner has too few letters for real words.
fn word_pool<R: Rng>(allowed: &BTreeSet<char>, rng: &mut R) -> Vec<Word> {
    let ok = |w: &str| w.chars().all(|c| allowed.contains(&c));
    let mut out: Vec<Word> = Vec::new();
    for (rank, w) in dedup(WORDS).into_iter().enumerate() {
        if ok(w) {
            out.push(Word { text: w.to_string(), weight: zipf_weight(rank) });
        }
    }
    for w in dedup(DOMAIN_WORDS) {
        if ok(w) && !out.iter().any(|x| x.text == w) {
            out.push(Word { text: w.to_string(), weight: zipf_weight(150) });
        }
    }
    let caps: Vec<Word> = out
        .iter()
        .filter_map(|w| {
            let mut cs = w.text.chars();
            let first = cs.next()?.to_ascii_uppercase();
            if first.is_ascii_uppercase() && allowed.contains(&first) {
                Some(Word { text: format!("{}{}", first, cs.as_str()), weight: w.weight * 0.15 })
            } else {
                None
            }
        })
        .collect();
    out.extend(caps);
    if out.len() < 15 {
        for p in pseudo_words(allowed, 30, rng) {
            if !out.iter().any(|x| x.text == p) {
                out.push(Word { text: p, weight: zipf_weight(100) });
            }
        }
    }
    out
}

/// Pronounceable letter strings for beginners (keybr-style): a Markov chain over real
/// English letter transitions, restricted to the allowed letters.
fn pseudo_words<R: Rng>(allowed: &BTreeSet<char>, n: usize, rng: &mut R) -> Vec<String> {
    let letters: Vec<char> = allowed.iter().copied().filter(|c| c.is_ascii_lowercase()).collect();
    if letters.len() < 2 {
        return letters.iter().map(|c| c.to_string().repeat(2)).collect();
    }
    let freq = corpus::goal_freq(&crate::model::GoalMix { prose: 1.0, code: 0.0, finance: 0.0 });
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

/// Sentences / code lines per domain whose characters are all allowed.
fn chunk_pools(allowed: &dyn Fn(char) -> bool) -> [Vec<&'static str>; 3] {
    let f = |list: &[&'static str]| -> Vec<&'static str> {
        list.iter().copied().filter(|s| s.chars().all(allowed)).collect()
    };
    [f(PROSE), f(CODE), f(FINANCE)]
}

fn natural_chunk<R: Rng>(
    pools: &[Vec<&'static str>; 3],
    w: DomainWeights,
    remaining: usize,
    used: &HashMap<String, u32>,
    rng: &mut R,
) -> Option<String> {
    if remaining < 25 {
        return None;
    }
    let weights: Vec<f64> = [w.0, w.1, w.2]
        .iter()
        .zip(pools.iter())
        .map(|(wt, p)| if p.iter().any(|s| !used.contains_key(*s)) { *wt } else { 0.0 })
        .collect();
    let d = weighted_index(&weights, rng)?;
    let fresh: Vec<&&str> = pools[d].iter().filter(|s| !used.contains_key(**s)).collect();
    fresh.choose(rng).map(|s| s.to_string())
}

/// 3 to 6 frequency-weighted words (used when no natural chunk fits).
fn word_run<R: Rng>(words: &[Word], used: &HashMap<String, u32>, rng: &mut R) -> Option<String> {
    if words.is_empty() {
        return None;
    }
    let n = rng.gen_range(3..=6);
    let mut run: Vec<String> = Vec::new();
    for _ in 0..n {
        let weights: Vec<f64> = words
            .iter()
            .map(|w| w.weight / (1.0 + *used.get(&w.text).unwrap_or(&0) as f64 * 3.0))
            .collect();
        let i = weighted_index(&weights, rng)?;
        if run.last() != Some(&words[i].text) {
            run.push(words[i].text.clone());
        }
    }
    Some(run.join(" "))
}

/// A unit that contains the focus item, or `None` if no allowed unit can contain it.
fn targeted_unit<R: Rng>(
    item: &str,
    words: &[Word],
    allowed: &dyn Fn(char) -> bool,
    used: &HashMap<String, u32>,
    rng: &mut R,
) -> Option<String> {
    let chars: Vec<char> = item.chars().collect();
    let letterish = |c: char| c.is_ascii_alphabetic();
    // Which words fit, judged on the word itself.
    let fits: Box<dyn Fn(&str) -> bool> = match chars.as_slice() {
        [c] if letterish(*c) => {
            let c = *c;
            Box::new(move |w: &str| w.contains(c))
        }
        [' ', c] if letterish(*c) => {
            let c = *c;
            Box::new(move |w: &str| w.starts_with(c))
        }
        [p, ' '] if letterish(*p) => {
            let p = *p;
            Box::new(move |w: &str| w.ends_with(p))
        }
        [a, b] if letterish(*a) && letterish(*b) => {
            let s = item.to_string();
            Box::new(move |w: &str| w.contains(&s))
        }
        _ => {
            // Item involves a digit or symbol: build real-world patterns around words
            // and keep one that contains the item.
            for _ in 0..80 {
                if let Some(tok) = symbol_token(&chars, words, rng) {
                    if tok.contains(item.trim()) && tok.chars().all(allowed) && fits_edges(&tok, item) {
                        return Some(tok);
                    }
                }
            }
            return None;
        }
    };
    let candidates: Vec<&Word> = words.iter().filter(|w| fits(&w.text)).collect();
    if candidates.is_empty() {
        return None;
    }
    // Score = naturalness x (1 + gamma x target density): common words are preferred,
    // but a word made mostly of the target ("error" for r) beats one where it is a
    // small part ("information"). Words already used this lesson are penalised.
    let target = item.trim();
    let weights: Vec<f64> = candidates
        .iter()
        .map(|w| {
            let n = *used.get(&w.text).unwrap_or(&0) as f64;
            let hits = w.text.matches(target).count().max(1) as f64;
            let density = hits * target.chars().count() as f64 / w.text.chars().count() as f64;
            w.weight.sqrt() * (1.0 + 10.0 * density) / (1.0 + 4.0 * n)
        })
        .collect();
    weighted_index(&weights, rng).map(|i| candidates[i].text.clone())
}

/// For word-start / word-end items involving a symbol (`" ("`, `"; "`), the token must
/// begin / end with the right character.
fn fits_edges(tok: &str, item: &str) -> bool {
    let cs: Vec<char> = item.chars().collect();
    match cs.as_slice() {
        [' ', c] => tok.starts_with(*c),
        [c, ' '] => tok.ends_with(*c),
        _ => true,
    }
}

const CONTRACTIONS: &[&str] = &[
    "don't", "it's", "can't", "isn't", "we're", "you're", "that's", "let's", "won't",
    "didn't", "there's", "i'm", "they're", "doesn't",
];

/// Builds one real-world pattern token for the non-letter characters in `item`.
fn symbol_token<R: Rng>(item: &[char], words: &[Word], rng: &mut R) -> Option<String> {
    let sym = *item.iter().find(|c| !c.is_ascii_alphabetic() && **c != ' ')?;
    let short: Vec<&Word> = words.iter().filter(|w| w.text.len() <= 7).collect();
    let pick = |rng: &mut R| -> Option<String> {
        let weights: Vec<f64> = short.iter().map(|w| w.weight.sqrt()).collect();
        weighted_index(&weights, rng).map(|i| short[i].text.clone())
    };
    // Words are random; the caller retries until the token contains the whole item
    // (e.g. `"e;"` needs a word ending in `e`), which is cheap for short items.
    let word = pick(rng)?;
    let word2 = pick(rng).unwrap_or_else(|| word.clone());
    let num = |rng: &mut R, must: Option<char>| -> String { number(rng, must) };
    let tok = match sym {
        ',' | '.' | ';' | ':' | '?' | '!' => format!("{}{}", word, sym),
        '\'' => {
            if rng.gen_bool(0.7) {
                CONTRACTIONS.choose(rng)?.to_string()
            } else {
                format!("'{}'", word)
            }
        }
        '"' => format!("\"{}\"", word),
        '-' => format!("{}-{}", word, word2),
        '(' | ')' => format!("({})", word),
        '[' | ']' => format!("[{}]", word),
        '{' | '}' => format!("{{{}}}", word),
        '<' | '>' => format!("<{}>", word),
        '_' => format!("{}_{}", word, word2),
        '=' => format!("{}={}", word, num(rng, None)),
        '+' => format!("{}+{}", num(rng, None), num(rng, None)),
        '*' => format!("{}*{}", word, num(rng, None)),
        '/' => format!("{}/{}", word, word2),
        '\\' => format!("{}\\{}", word, word2),
        '|' => format!("{}|{}", word, word2),
        '&' => format!("{}&{}", word, word2),
        '#' => format!("#{}", word),
        '@' => format!("@{}", word),
        '$' => format!("${}", num(rng, None)),
        '%' => format!("{}%", num(rng, None)),
        '^' => format!("{}^2", word),
        '~' => format!("~/{}", word),
        '`' => format!("`{}`", word),
        d if d.is_ascii_digit() => num(rng, Some(d)),
        _ => return None,
    };
    Some(tok)
}

/// A realistic number (a year, a price, a count) that contains `must` if given.
fn number<R: Rng>(rng: &mut R, must: Option<char>) -> String {
    let len = rng.gen_range(1..=4);
    let mut s: String = (0..len)
        .map(|i| {
            let lo = if i == 0 && len > 1 { 1 } else { 0 };
            char::from(b'0' + rng.gen_range(lo..10) as u8)
        })
        .collect();
    if let Some(d) = must {
        if !s.contains(d) {
            let pos = rng.gen_range(0..s.len());
            if !(pos == 0 && d == '0' && s.len() > 1) {
                s.replace_range(pos..pos + 1, &d.to_string());
            } else {
                s.push(d);
            }
        }
    }
    s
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

    #[test]
    fn output_never_contains_locked_keys() {
        let mut rng = StdRng::seed_from_u64(7);
        for allowed in ["etaoin", "etaoinshrdlu", "etaoinshrdlucmfwypvbgkjqxz,.-'(;"] {
            let allowed = set(allowed);
            let focus: Vec<(String, f64)> = ["-", "e;", " t", "th"].iter().map(|s| (s.to_string(), 1.0)).collect();
            for _ in 0..30 {
                let req = GenRequest {
                    allowed: &allowed,
                    focus: &focus,
                    density: 0.5,
                    domains: DomainWeights(0.5, 0.3, 0.2),
                    target_chars: 200,
                };
                let text = generate(&req, &mut rng);
                assert!(!text.is_empty());
                assert!(!text.contains("  ") && text.trim() == text);
                for c in text.chars() {
                    assert!(c == ' ' || allowed.contains(&c), "locked {:?} in {:?}", c, text);
                }
            }
        }
    }

    #[test]
    fn density_controls_targeted_share() {
        let mut rng = StdRng::seed_from_u64(3);
        let allowed: BTreeSet<char> = ('a'..='z').chain(",.'".chars()).collect();
        let focus = vec![("q".to_string(), 1.0)];
        let req = |d| GenRequest {
            allowed: &allowed,
            focus: &focus,
            density: d,
            domains: DomainWeights(1.0, 0.0, 0.0),
            target_chars: 600,
        };
        let count = |t: &str| t.matches('q').count();
        let lo = count(&generate(&req(0.1), &mut rng));
        let hi = count(&generate(&req(0.6), &mut rng));
        assert!(hi > lo * 2, "lo {lo} hi {hi}");
    }

    #[test]
    fn symbol_targets_use_real_patterns() {
        let mut rng = StdRng::seed_from_u64(11);
        let allowed: BTreeSet<char> = ('a'..='z').chain("()%0123456789".chars()).collect();
        let focus = vec![("(".to_string(), 1.0), ("%".to_string(), 1.0)];
        let req = GenRequest {
            allowed: &allowed,
            focus: &focus,
            density: 0.6,
            domains: DomainWeights(1.0, 0.0, 0.0),
            target_chars: 300,
        };
        let text = generate(&req, &mut rng);
        assert!(text.contains('(') && text.contains('%'), "{text}");
        for tok in text.split(' ').filter(|t| t.contains('(')) {
            assert!(tok.starts_with('(') && tok.ends_with(')'), "{tok}");
        }
    }

    #[test]
    fn beginners_get_pronounceable_pseudo_words() {
        let mut rng = StdRng::seed_from_u64(1);
        let allowed = set("etaoin");
        let words = word_pool(&allowed, &mut rng);
        assert!(words.len() >= 15);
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
