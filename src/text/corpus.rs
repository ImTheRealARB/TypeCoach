//! The text TypeCoach draws lessons from. All of it is written for this project.
//!
//! Three "domains" match the goal mix the user sets (prose / code / finance):
//! - `WORDS`: common English words in rough frequency order. A word's position is its
//!   "rank"; `zipf_weight(rank)` turns rank into a sampling weight, because word use
//!   follows Zipf's law (the 2nd most common word appears about half as often as the 1st).
//! - `PROSE`, `CODE`, `FINANCE`: whole sentences or code lines. Real text is the point:
//!   practising natural chunks transfers to real typing far better than random strings.
//!
//! `goal_freq` measures how often every character and every transition (bigram) appears
//! in the user's goal text. The skill model ranks what to practise by that frequency.

use crate::model::GoalMix;
use std::collections::BTreeMap;
use std::sync::OnceLock;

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

/// Extra domain vocabulary (tech and finance), used for words and goal frequencies.
pub const DOMAIN_WORDS: &[&str] = &[
    "function", "variable", "string", "array", "object", "module", "import", "export",
    "return", "struct", "enum", "trait", "impl", "async", "await", "const", "static",
    "server", "client", "request", "response", "error", "result", "option", "vector",
    "buffer", "parser", "token", "commit", "branch", "merge", "deploy", "config", "cache",
    "query", "schema", "index", "thread", "process", "memory", "pointer", "compile",
    "equity", "revenue", "margin", "earnings", "dividend", "valuation", "multiple", "growth",
    "capital", "inflation", "yield", "bond", "coupon", "liquidity", "leverage", "debt",
    "asset", "balance", "sheet", "cash", "flow", "forecast", "guidance", "quarter", "fiscal",
    "basis", "spread", "hedge", "option", "futures", "volatility", "portfolio", "allocation",
    "benchmark", "index", "sector", "listing", "offer", "shares", "stake", "merger",
    "acquisition", "premium", "discount", "rupee", "dollar", "budget", "deficit", "policy",
];

/// Natural English sentences (prose goal).
pub const PROSE: &[&str] = &[
    "The best way to learn a skill is to practise the parts you find hard.",
    "She opened the window and let the cold morning air into the room.",
    "We walked along the river until the lights of the town came into view.",
    "Most people overestimate what they can do in a day and underestimate a year.",
    "He wrote the first draft in one sitting and spent a week fixing it.",
    "A good question is often worth more than a quick answer.",
    "The train was late again, so I read a few pages of my book.",
    "Keep your wrists relaxed and let your fingers return to the home row.",
    "Small daily habits add up to results that look sudden from the outside.",
    "They argued about the plan for an hour and then agreed on the first idea.",
    "If the meeting has no clear goal, it should probably be an email.",
    "My grandmother taught me to play the violin when I was seven.",
    "The library stays open late during the exam season.",
    "Reading widely is the quickest way to become a clearer writer.",
    "I left my phone at home and had a surprisingly calm afternoon.",
    "Every expert was once a beginner who refused to give up.",
    "The quiet street came alive when the market opened at dawn.",
    "Write down the decision and the reason, so you can check it later.",
    "We should test the idea with ten real users before building more.",
    "The final chapter answers the question the first page asked.",
    "Speed comes from accuracy, and accuracy comes from calm attention.",
    "Our team shipped the update on Friday and fixed two bugs on Monday.",
    "The chess club meets every Thursday in the old science building.",
    "Please send me the notes from yesterday's call when you get a chance.",
    "It was a long journey, but the view from the top was worth every step.",
    "A clear plan makes hard work feel lighter.",
    "The quiz had twelve rounds, and our team won by a single point.",
    "Practice slowly at first; speed follows once the movement is automatic.",
    "The coffee shop on the corner serves the best filter coffee in town.",
    "Nobody remembers the excuses, only the work you actually finished.",
    "Check the facts twice before you share a strong opinion.",
    "The rain stopped just as the football match was about to begin.",
    "Learning in public forces you to explain what you think you know.",
    "Most mistakes are cheap if you catch them early.",
    "She kept a notebook of new words and reviewed it every Sunday.",
    "Good design is invisible until something goes wrong.",
    "I prefer short meetings with a written agenda and a clear owner.",
    "The festival lasted three days and drew crowds from every nearby city.",
    "Ask for feedback early, while changes are still cheap.",
    "He jumped at the chance to lead the new project.",
    "The old bridge was closed for repairs during the monsoon.",
    "Your future self will thank you for the notes you take today.",
];

/// Real-looking code lines (code goal). Single spaces only, no tabs or indentation.
pub const CODE: &[&str] = &[
    "let total = items.iter().map(|x| x.price).sum::<f64>();",
    "fn main() { println!(\"hello, world\"); }",
    "if user.is_active && !user.is_banned { grant_access(&user); }",
    "for (i, line) in lines.enumerate() { println!(\"{}: {}\", i, line); }",
    "const API_URL = \"https://api.example.com/v1\";",
    "export function sum(a, b) { return a + b; }",
    "def mean(xs): return sum(xs) / len(xs)",
    "import pandas as pd",
    "df = pd.read_csv(\"prices.csv\", parse_dates=[\"date\"])",
    "df[\"returns\"] = df[\"close\"].pct_change()",
    "print(f\"Sharpe ratio: {sharpe:.2f}\")",
    "const [count, setCount] = useState(0);",
    "useEffect(() => { document.title = `${count} clicks`; }, [count]);",
    "match result { Ok(v) => v, Err(e) => return Err(e.into()), }",
    "let mut map: HashMap<String, u32> = HashMap::new();",
    "*map.entry(word.to_string()).or_insert(0) += 1;",
    "git commit -m \"fix: handle empty input\"",
    "git push origin main",
    "cargo test --release",
    "npm install --save-dev typescript",
    "SELECT name, SUM(amount) FROM orders GROUP BY name;",
    "WHERE created_at >= '2026-01-01' AND status = 'paid'",
    "x = [i ** 2 for i in range(10) if i % 2 == 0]",
    "with open(path, \"r\") as f: data = json.load(f)",
    "while (left < right) { mid = (left + right) >> 1; }",
    "return a.length > 0 ? a[0] : null;",
    "pub struct Point { pub x: f64, pub y: f64 }",
    "impl Default for Config { fn default() -> Self { Self::new() } }",
    "assert_eq!(parse(\"42\"), Ok(42));",
    "type Result<T> = std::result::Result<T, Error>;",
    "const user = await fetch(`/api/users/${id}`).then(r => r.json());",
    "if err != nil { return fmt.Errorf(\"load: %w\", err) }",
    "model.fit(X_train, y_train)",
    "scores = cross_val_score(clf, X, y, cv=5)",
    "let words: Vec<&str> = text.split_whitespace().collect();",
    "#[derive(Debug, Clone, PartialEq)]",
    "self.cache.insert(key, value);",
    "throw new Error(\"invalid state: \" + state);",
    "docker run -p 8080:80 nginx",
    "ls -la ~/projects | grep rust",
];

/// Finance sentences with real-world numbers and symbols (finance goal).
pub const FINANCE: &[&str] = &[
    "Revenue grew 18% year on year to $4.2 billion in the third quarter.",
    "The company guided for EBITDA margins of 22-24% in FY27.",
    "Net debt fell to 1.3x EBITDA after the rights issue.",
    "The IPO was priced at Rs 540 per share, a 12% discount to peers.",
    "Bond yields rose 15 basis points after the inflation print.",
    "The stock trades at 28x forward earnings versus a 5-year average of 22x.",
    "Free cash flow of $860 million covered the dividend 2.4 times.",
    "The central bank held the repo rate at 6.50% for the fourth meeting.",
    "Operating leverage lifted EPS by 31% despite flat volumes.",
    "Promoters pledged 9.8% of their stake as collateral.",
    "The deal values the target at an enterprise value of $12.5 billion.",
    "Gross margin expanded 140 bps to 41.2% on lower input costs.",
    "The fund returned 14.6% against a benchmark return of 11.9%.",
    "Working capital days improved from 74 to 61 over two years.",
    "Management expects capex of Rs 3,200 crore over the next 3 years.",
    "The 10-year Treasury yield closed at 4.27% on Friday.",
    "Return on equity (ROE) averaged 17% across the cycle.",
    "The acquisition adds about 6% to earnings in year one.",
    "Retail investors bought 2.1 crore shares in the offer for sale.",
    "Inflation eased to 4.1% in October from 4.9% a month earlier.",
    "The board approved a buyback of up to $2 billion at a 10% premium.",
    "Its P/E ratio of 45 assumes growth of at least 25% a year.",
    "Interest cover dropped below 2x as rates climbed.",
    "Segment profit rose to Rs 1,045 crore on strong export demand.",
    "The rupee weakened to 84.3 against the dollar.",
    "Credit spreads widened by 40 bps during the sell-off.",
    "Cost of equity = risk-free rate + beta * equity risk premium.",
    "WACC of 11.5% and terminal growth of 5% give a value of Rs 1,280.",
    "Same-store sales grew 7.5%, ahead of the 6% consensus.",
    "The anchor book was subscribed 3.4 times on day one.",
    "Dividend yield is 2.8% at the current price of $63.40.",
    "Q2 order inflows of Rs 18,400 crore were up 26% q/q.",
    "Short interest rose to 6.2% of the free float.",
    "Book value per share is $41.75, so the stock trades at 1.6x book.",
    "Fees fell 0.25% after the regulator capped expense ratios.",
    "The company raised $750 million via a 5-year note at 6.125%.",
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
    fn add_text(&mut self, text: &str, weight: f64) {
        let mut prev: Option<char> = None;
        for c in text.chars() {
            *self.chars.entry(c).or_insert(0.0) += weight;
            if let Some(p) = prev {
                let mut k = String::with_capacity(2);
                k.push(p);
                k.push(c);
                *self.bigrams.entry(k).or_insert(0.0) += weight;
            }
            prev = Some(c);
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
        for (f, w) in parts {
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

/// Per-domain frequencies, computed once per process (the corpus never changes).
fn domain_freqs() -> &'static [Freq; 3] {
    static CELL: OnceLock<[Freq; 3]> = OnceLock::new();
    CELL.get_or_init(|| {
        // Prose: sentences plus Zipf-weighted words (each word followed by a space so
        // word-start and word-end transitions are counted).
        let mut prose = Freq::default();
        for s in PROSE {
            prose.add_text(s, 1.0);
            prose.add_text(" ", 1.0);
        }
        for (rank, w) in WORDS.iter().enumerate() {
            let text = format!(" {} ", w);
            prose.add_text(&text, 40.0 * zipf_weight(rank));
        }
        let mut code = Freq::default();
        for l in CODE {
            code.add_text(&format!("{} ", l), 1.0);
        }
        let mut finance = Freq::default();
        for s in FINANCE {
            finance.add_text(&format!("{} ", s), 1.0);
        }
        for w in DOMAIN_WORDS {
            finance.add_text(&format!(" {} ", w), 0.3);
        }
        [prose.normalised(), code.normalised(), finance.normalised()]
    })
}

/// Character and transition frequencies of the user's goal text (the goal mix blend).
///
/// The goal mix is validated when it is set and when the profile loads, so an invalid
/// one here is a programming error and fails loudly.
pub fn goal_freq(goal: &GoalMix) -> Freq {
    let g = goal
        .normalized()
        .expect("goal mix is validated at load and on every change");
    let [p, c, f] = domain_freqs();
    Freq::blend(&[(p, g.prose), (c, g.code), (f, g.finance)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::is_typeable;

    #[test]
    fn corpus_is_fully_typeable_and_single_spaced() {
        for s in PROSE.iter().chain(CODE).chain(FINANCE).chain(WORDS).chain(DOMAIN_WORDS) {
            assert!(s.chars().all(is_typeable), "untypeable char in {:?}", s);
            assert!(!s.contains("  ") && s.trim() == *s, "bad spacing in {:?}", s);
        }
    }

    #[test]
    fn every_letter_has_words() {
        for c in 'a'..='z' {
            let n = WORDS.iter().filter(|w| w.contains(c)).count();
            assert!(n >= 5, "letter {} has only {} words", c, n);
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
