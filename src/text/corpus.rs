//! The text TypeCoach draws lessons from. All of it is written for this project.
//!
//! The text itself lives in three plain files that anyone can edit without touching Rust:
//! `corpus/prose.txt`, `corpus/finance.txt` and `corpus/code.txt` (format rules are at the
//! top of each file). They match the goal mix the user sets (prose / code / finance).
//!
//! A file is a list of *passages*; a passage is a list of *sentences* (or code lines) that
//! belong together. Lessons are always built from whole sentences in their original order,
//! because real sentences are what you type in real life.
//!
//! `goal_freq` measures how often every character and every transition (bigram) appears
//! in that text. The skill model ranks what to practise by that frequency.

use crate::model::{Domain, GoalMix};
use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

/// In prose and finance text, this character stands for "any digit". The generator fills
/// it in, so numbers vary between lessons and can lean towards the digits you need.
pub const DIGIT_SLOT: char = '#';

/// One sentence (or code line) of the corpus.
#[derive(Debug, Clone, Copy)]
pub struct Sentence {
    pub text: &'static str,
    /// Stable fingerprint of the text, used to remember what you typed recently.
    pub id: u64,
}

/// Sentences that belong together, in reading order.
#[derive(Debug, Clone)]
pub struct Passage {
    pub sentences: Vec<Sentence>,
}

/// FNV-1a hash. Written out by hand because it is saved in the profile: the standard
/// library's hasher may change between Rust versions, which would scramble the history.
pub fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// All passages of one domain, parsed once per process.
pub fn passages(domain: Domain) -> &'static [Passage] {
    static CELL: OnceLock<[Vec<Passage>; 3]> = OnceLock::new();
    // Same order as `Domain::index`.
    let all = CELL.get_or_init(|| {
        [
            parse_prose(include_str!("corpus/prose.txt")),
            parse_code(include_str!("corpus/code.txt")),
            parse_prose(include_str!("corpus/finance.txt")),
        ]
    });
    &all[domain.index()]
}

fn passage(lines: Vec<&'static str>) -> Passage {
    Passage { sentences: lines.into_iter().map(|text| Sentence { text, id: fingerprint(text) }).collect() }
}

/// Prose format: one passage per line, `//` comments and blank lines skipped.
fn parse_prose(src: &'static str) -> Vec<Passage> {
    src.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .map(|l| passage(split_sentences(l)))
        .collect()
}

/// Code format: blank lines separate snippets, `//!` lines are comments about the file.
fn parse_code(src: &'static str) -> Vec<Passage> {
    let mut out = Vec::new();
    let mut cur: Vec<&'static str> = Vec::new();
    for line in src.lines().map(str::trim) {
        if line.starts_with("//!") {
            continue;
        }
        if line.is_empty() {
            if !cur.is_empty() {
                out.push(passage(std::mem::take(&mut cur)));
            }
        } else {
            cur.push(line);
        }
    }
    if !cur.is_empty() {
        out.push(passage(cur));
    }
    out
}

/// Splits after `.`, `?` or `!` (plus closing quotes or brackets) when a new sentence
/// clearly starts. `"Really?" she asked.` stays whole because `she` is lowercase.
pub fn split_sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, _) in text.match_indices(' ') {
        let ends = text[start..i].trim_end_matches(['"', '\'', ')']).ends_with(['.', '?', '!']);
        let next = text[i + 1..].chars().next();
        let begins = next.is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '"' || c == '(');
        if ends && begins {
            out.push(&text[start..i]);
            start = i + 1;
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Common English words, most frequent first (all lowercase, letters and apostrophes).
pub const WORDS: &[&str] = &[
    "the", "be", "to", "of", "and", "a", "in", "that", "have", "i", "it", "for", "not", "on",
    "with", "he", "as", "you", "do", "at", "this", "but", "his", "by", "from", "they", "we",
    "say", "her", "she", "or", "an", "will", "my", "one", "all", "would", "there", "their",
    "what", "so", "up", "out", "if", "about", "who", "get", "which", "go", "me", "when",
    "make", "can", "like", "time", "no", "just", "him", "know", "take", "people", "into",
    "year", "your", "good", "some", "could", "them", "see", "other", "than", "then", "now",
    "look", "only", "come", "its", "over", "think", "also", "back", "after", "use", "two",
    "how", "our", "work", "first", "well", "way", "even", "new", "want", "because", "any",
    "these", "give", "day", "most", "us", "is", "was", "are", "been", "has", "had", "were",
    "said", "did", "very", "much", "more", "many", "where", "long", "down", "own", "still",
    "find", "here", "thing", "tell", "need", "great", "high", "small", "large", "next",
    "early", "young", "important", "few", "public", "same", "able", "last", "life", "world",
    "hand", "part", "child", "eye", "woman", "place", "week", "case", "point", "number",
    "group", "problem", "fact", "home", "water", "room", "mother", "area", "money", "story",
    "month", "lot", "right", "study", "book", "job", "word", "business", "issue", "side",
    "kind", "head", "house", "service", "friend", "father", "power", "hour", "game", "line",
    "end", "member", "law", "car", "city", "name", "team", "minute", "idea", "kid", "body",
    "information", "school", "face", "others", "level", "office", "door", "health", "person",
    "art", "war", "history", "party", "result", "change", "morning", "reason", "research",
    "girl", "guy", "moment", "air", "teacher", "force", "education", "foot", "boy", "age",
    "policy", "music", "market", "sense", "nation", "plan", "college", "interest", "death",
    "experience", "effect", "class", "control", "care", "field", "development", "role",
    "effort", "rate", "heart", "drug", "show", "leader", "light", "voice", "wife", "police",
    "mind", "price", "report", "decision", "son", "view", "relationship", "town", "road",
    "arm", "difference", "value", "building", "action", "model", "season", "society", "tax",
    "director", "position", "player", "record", "paper", "space", "ground", "form", "event",
    "official", "matter", "center", "couple", "site", "project", "activity", "star", "table",
    "need", "court", "oil", "situation", "cost", "industry", "figure", "street", "image",
    "phone", "data", "picture", "practice", "piece", "land", "product", "doctor", "wall",
    "patient", "worker", "news", "test", "movie", "north", "love", "support", "technology",
    "step", "baby", "computer", "type", "attention", "film", "tree", "source", "organization",
    "track", "keep", "begin", "seem", "help", "talk", "turn", "start", "might", "show",
    "hear", "play", "run", "move", "live", "believe", "hold", "bring", "happen", "write",
    "provide", "sit", "stand", "lose", "pay", "meet", "include", "continue", "set", "learn",
    "lead", "understand", "watch", "follow", "stop", "create", "speak", "read", "allow",
    "add", "spend", "grow", "open", "walk", "win", "offer", "remember", "consider", "appear",
    "buy", "wait", "serve", "die", "send", "expect", "build", "stay", "fall", "cut", "reach",
    "kill", "remain", "suggest", "raise", "pass", "sell", "require", "decide", "pull",
    "quick", "quiet", "quite", "quote", "quality", "question", "equal", "require", "square",
    "jump", "just", "join", "judge", "major", "object", "project", "enjoy", "injury",
    "zero", "size", "zone", "prize", "amazing", "organize", "realize", "lazy", "crazy",
    "box", "six", "fix", "mix", "next", "text", "tax", "index", "exit", "expert", "example",
    "very", "voice", "value", "visit", "level", "over", "seven", "give", "move", "drive",
    "knew", "know", "keep", "kind", "key", "make", "take", "work", "week", "check",
    "why", "way", "yes", "yet", "yellow", "year", "young", "away", "every", "body",
    "ok", "into", "onto", "note", "tone", "neat", "ten", "tea", "eat", "ate", "tie", "toe",
    "net", "nine", "tent", "teen", "intent", "notion", "nation", "eaten", "aside", "stone",
    "toast", "taste", "state", "seat", "east", "test", "nest", "rest", "rate", "tear",
    "late", "tale", "steal", "least", "list", "lion", "loan", "lean", "real", "earn",
];

/// Sampling weight for a word at `rank` (0 = most common). Zipf's law: frequency is
/// roughly proportional to 1 / rank. The +2 keeps "the" from swamping everything.
pub fn zipf_weight(rank: usize) -> f64 {
    1.0 / (rank as f64 + 2.0)
}

/// Normalised character and transition frequencies of a text distribution.
#[derive(Debug, Clone, Default)]
pub struct Freq {
    /// Share of each character (Space included). Sums to 1.
    pub chars: BTreeMap<char, f64>,
    /// Share of each two-character transition (`"th"`, `"e "`, `" t"`). Sums to 1.
    pub bigrams: BTreeMap<String, f64>,
}

impl Freq {
    /// Counts `text`. With `slots`, a `#` counts as one tenth of each digit.
    fn add_text(&mut self, text: &str, slots: bool) {
        let options = |c: char| -> Vec<(char, f64)> {
            if slots && c == DIGIT_SLOT {
                ('0'..='9').map(|d| (d, 0.1)).collect()
            } else {
                vec![(c, 1.0)]
            }
        };
        let mut prev: Vec<(char, f64)> = Vec::new();
        for c in text.chars() {
            let cur = options(c);
            for &(ch, w) in &cur {
                *self.chars.entry(ch).or_insert(0.0) += w;
                for &(p, pw) in &prev {
                    *self.bigrams.entry([p, ch].iter().collect()).or_insert(0.0) += w * pw;
                }
            }
            prev = cur;
        }
    }

    fn normalised(mut self) -> Freq {
        let tc: f64 = self.chars.values().sum();
        let tb: f64 = self.bigrams.values().sum();
        if tc > 0.0 {
            self.chars.values_mut().for_each(|v| *v /= tc);
        }
        if tb > 0.0 {
            self.bigrams.values_mut().for_each(|v| *v /= tb);
        }
        self
    }

    fn blend(parts: &[(&Freq, f64)]) -> Freq {
        let mut out = Freq::default();
        for (f, w) in parts.iter().filter(|(_, w)| *w > 0.0) {
            for (c, v) in &f.chars {
                *out.chars.entry(*c).or_insert(0.0) += v * w;
            }
            for (b, v) in &f.bigrams {
                *out.bigrams.entry(b.clone()).or_insert(0.0) += v * w;
            }
        }
        out.normalised()
    }
}

/// Frequencies of one domain, computed once per process (the corpus never changes).
pub fn domain_freq(domain: Domain) -> &'static Freq {
    static CELL: OnceLock<[Freq; 3]> = OnceLock::new();
    let all = CELL.get_or_init(|| {
        Domain::ALL.map(|d| {
            let mut f = Freq::default();
            for s in passages(d).iter().flat_map(|p| &p.sentences) {
                // The spaces around it count the first and last letters as a word start
                // and a word end.
                f.add_text(&format!(" {} ", s.text), d != Domain::Code);
            }
            f.normalised()
        })
    });
    &all[domain.index()]
}

/// Character and transition frequencies of the user's goal text (the goal mix blend).
///
/// The goal mix is validated when it is set and when the profile loads, so an invalid
/// one here is a programming error and fails loudly.
pub fn goal_freq(goal: &GoalMix) -> Freq {
    let g = goal
        .normalized()
        .expect("goal mix is validated at load and on every change");
    Freq::blend(&Domain::ALL.map(|d| (domain_freq(d), g.share(d))))
}

/// Every word that appears in prose or finance text, lowercase. Used to tell whether a
/// word can be drilled in a real sentence.
pub fn vocabulary() -> &'static HashSet<String> {
    static CELL: OnceLock<HashSet<String>> = OnceLock::new();
    CELL.get_or_init(|| {
        [Domain::Prose, Domain::Finance]
            .into_iter()
            .flat_map(passages)
            .flat_map(|p| &p.sentences)
            .flat_map(|s| s.text.split(' '))
            .map(bare_word)
            .filter(|w| !w.is_empty())
            .collect()
    })
}

/// A word without the punctuation around it, lowercase: `"Taller,"` becomes `taller`.
pub fn bare_word(token: &str) -> String {
    token.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{curriculum_keys, is_typeable};

    fn sentences(d: Domain) -> impl Iterator<Item = &'static Sentence> {
        passages(d).iter().flat_map(|p| &p.sentences)
    }

    #[test]
    fn corpus_is_fully_typeable_and_single_spaced() {
        for s in Domain::ALL.into_iter().flat_map(sentences) {
            assert!(s.text.chars().all(is_typeable), "untypeable char in {:?}", s.text);
            assert!(!s.text.contains("  ") && s.text.trim() == s.text, "bad spacing in {:?}", s.text);
        }
        assert!(WORDS.iter().all(|w| w.chars().all(is_typeable)));
    }

    #[test]
    fn corpus_is_large_and_never_repeats_a_sentence() {
        let count = |d| sentences(d).count();
        println!("sentences: prose {} code {} finance {}", count(Domain::Prose), count(Domain::Code), count(Domain::Finance));
        assert!(count(Domain::Prose) >= 450);
        assert!(count(Domain::Finance) >= 110);
        assert!(count(Domain::Code) >= 170);
        // Code may repeat a line such as "}", prose must not repeat anything.
        let mut seen = HashSet::new();
        for s in sentences(Domain::Prose).chain(sentences(Domain::Finance)) {
            assert!(seen.insert(s.id), "repeated: {:?}", s.text);
        }
    }

    #[test]
    fn prose_reads_as_sentences() {
        for s in sentences(Domain::Prose).chain(sentences(Domain::Finance)) {
            let first = s.text.trim_start_matches(['"', '(']).chars().next().unwrap();
            assert!(first.is_ascii_uppercase() || first.is_ascii_digit(), "starts oddly: {:?}", s.text);
            assert!(s.text.trim_end_matches(['"', ')']).ends_with(['.', '?', '!']), "ends oddly: {:?}", s.text);
            assert!(s.text.len() <= 170, "too long to be a comfortable unit: {:?}", s.text);
        }
    }

    #[test]
    fn sentence_splitting_keeps_dialogue_together() {
        assert_eq!(
            split_sentences("\"Are you sure?\" she asked. It cost $4.50 (a lot). \"Yes.\" Fine."),
            ["\"Are you sure?\" she asked.", "It cost $4.50 (a lot).", "\"Yes.\"", "Fine."]
        );
    }

    #[test]
    fn every_key_appears_in_the_default_goal_text() {
        let f = goal_freq(&GoalMix::default());
        for c in curriculum_keys() {
            assert!(f.chars.contains_key(&c), "no text ever uses {c:?}");
        }
    }

    #[test]
    fn goal_freq_sums_to_one_and_space_is_common() {
        let f = goal_freq(&GoalMix::default());
        let total: f64 = f.chars.values().sum();
        assert!((total - 1.0).abs() < 1e-9);
        let space = f.chars[&' '];
        let e = f.chars[&'e'];
        assert!(space > e && e > f.chars[&'z']);
    }
}
