//! Persisted data shapes for TypeCoach (`profile.json` and `sessions.jsonl`).
//!
//! Compatibility rule (owner invariant #1): every file written by TypeCoach v1 must
//! keep loading. So the v1 structs below are kept *field for field*. The v1 per-key
//! statistics (`keys`, `bigrams`, `tracks`) are now a frozen snapshot: v2 reads them
//! once to warm-start the new skill model (`engine::migrate`) and never updates them,
//! so nothing the user earned in v1 is ever thrown away.
//!
//! `#[serde(default)]` on a field means "if the JSON has no such key (an older file),
//! use the type's default value instead of failing". That is how new fields are added
//! without breaking old files.

use crate::engine::skill::SkillModel;
use crate::layout::{LayoutId, Scope};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Current profile schema version written by this build.
pub const PROFILE_VERSION: u32 = 2;

fn default_true() -> bool {
    true
}

fn default_profile_name() -> String {
    "ARB".to_string()
}

/// v1 skill tracks. Kept for reading old profiles and labelling old sessions; v2 uses
/// one unified curriculum and [`Scope`] filters instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Track {
    Letters,
    RightSymbols,
    Numbers,
    TopSymbols,
}

impl Track {
    pub fn label(self) -> &'static str {
        match self {
            Track::Letters => "Letters",
            Track::RightSymbols => "Right Symbols",
            Track::Numbers => "Numbers",
            Track::TopSymbols => "Top Symbols",
        }
    }
}

/// Colour theme (names kept from v1 so saved choices still load).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeName {
    #[default]
    SerikaDark,
    NordFrost,
    GruvboxWarm,
    CatppuccinMocha,
    HighContrast,
}

impl ThemeName {
    pub const ALL: [ThemeName; 5] = [
        ThemeName::SerikaDark,
        ThemeName::NordFrost,
        ThemeName::GruvboxWarm,
        ThemeName::CatppuccinMocha,
        ThemeName::HighContrast,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemeName::SerikaDark => "Serika Dark",
            ThemeName::NordFrost => "Nord Frost",
            ThemeName::GruvboxWarm => "Gruvbox Warm",
            ThemeName::CatppuccinMocha => "Catppuccin Mocha",
            ThemeName::HighContrast => "High Contrast",
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }
}

/// The three kinds of text a lesson can be made of (the goal mix is a blend of them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Domain {
    Prose,
    Code,
    Finance,
}

impl Domain {
    pub const ALL: [Domain; 3] = [Domain::Prose, Domain::Code, Domain::Finance];

    /// Position in per-domain arrays such as `UserProfile::domain_credit`.
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Lesson modes. Variant names are persisted, so v1 names stay valid.
/// - `Adaptive`: practise what costs you the most WPM on your goal mix.
/// - `Prose` / `Code` / `Finance`: adaptive, but only that kind of text.
/// - `Sniper`: v1 name, now treated as adaptive with maximum focus density.
/// - `Timed*`: untargeted natural text, used as the real-world benchmark.
/// - `Custom`: the user's own text.
/// - `Drill`: a 20-second micro-drill on the previous lesson's worst items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DrillMode {
    #[default]
    Adaptive,
    Code,
    Finance,
    Sniper,
    Timed15,
    Timed30,
    Timed60,
    Custom,
    Drill,
    Prose,
}

impl DrillMode {
    pub fn label(self) -> &'static str {
        match self {
            DrillMode::Adaptive => "adaptive",
            DrillMode::Code => "code",
            DrillMode::Finance => "finance",
            DrillMode::Sniper => "sniper",
            DrillMode::Timed15 => "test 15s",
            DrillMode::Timed30 => "test 30s",
            DrillMode::Timed60 => "test 60s",
            DrillMode::Custom => "custom",
            DrillMode::Drill => "drill",
            DrillMode::Prose => "prose",
        }
    }

    pub fn is_timed(self) -> bool {
        matches!(self, DrillMode::Timed15 | DrillMode::Timed30 | DrillMode::Timed60)
    }

    pub fn duration_secs(self) -> Option<u64> {
        match self {
            DrillMode::Timed15 => Some(15),
            DrillMode::Timed30 => Some(30),
            DrillMode::Timed60 => Some(60),
            _ => None,
        }
    }

    /// True for modes whose result should steer the focus-density controller.
    pub fn steers_controller(self) -> bool {
        matches!(
            self,
            DrillMode::Adaptive | DrillMode::Prose | DrillMode::Code | DrillMode::Finance | DrillMode::Sniper
        )
    }
}

/// How mistakes behave while typing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum InputMode {
    /// Monkeytype-style: mistakes advance, space jumps to the next word.
    #[default]
    Normal,
    /// Stop-on-error: a wrong key is recorded but not accepted.
    Strict,
}

/// Finger assignment used by the layout and the biomechanical model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Finger {
    LeftPinky,
    LeftRing,
    LeftMiddle,
    LeftIndex,
    RightIndex,
    RightMiddle,
    RightRing,
    RightPinky,
    Thumb,
}

impl Finger {
    pub const EIGHT: [Finger; 8] = [
        Finger::LeftPinky,
        Finger::LeftRing,
        Finger::LeftMiddle,
        Finger::LeftIndex,
        Finger::RightIndex,
        Finger::RightMiddle,
        Finger::RightRing,
        Finger::RightPinky,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Finger::LeftPinky => "Left Pinky",
            Finger::LeftRing => "Left Ring",
            Finger::LeftMiddle => "Left Middle",
            Finger::LeftIndex => "Left Index",
            Finger::RightIndex => "Right Index",
            Finger::RightMiddle => "Right Middle",
            Finger::RightRing => "Right Ring",
            Finger::RightPinky => "Right Pinky",
            Finger::Thumb => "Thumb",
        }
    }

    pub fn is_left_hand(self) -> bool {
        matches!(
            self,
            Finger::LeftPinky | Finger::LeftRing | Finger::LeftMiddle | Finger::LeftIndex
        )
    }
}

// ---------------------------------------------------------------------------
// v1 snapshot structs (read-only in v2).
// ---------------------------------------------------------------------------

/// v1 per-key statistics (frozen snapshot, used once to warm-start v2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyStats {
    pub unlocked: bool,
    pub samples: u32,
    pub errors: u32,
    pub ema_iki_ms: f64,
    pub ema_accuracy: f64,
    pub stability_days: f64,
    pub last_practiced: Option<DateTime<Utc>>,
    #[serde(default)]
    pub timing_samples: u32,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub best_iki_ms: Option<f64>,
}

impl KeyStats {
    /// v1 profiles before `timing_samples` existed stored the count in `samples`.
    pub fn effective_timing_samples(&self) -> u32 {
        if self.timing_samples > 0 {
            self.timing_samples
        } else {
            self.samples
        }
    }

    pub fn effective_attempts(&self) -> u32 {
        if self.attempts > 0 {
            self.attempts
        } else {
            self.samples
        }
    }
}

/// v1 per-bigram statistics (frozen snapshot).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BigramStats {
    pub samples: u32,
    pub errors: u32,
    pub ema_iki_ms: f64,
    pub ema_accuracy: f64,
    pub last_practiced: Option<DateTime<Utc>>,
    #[serde(default)]
    pub timing_samples: u32,
}

impl BigramStats {
    pub fn effective_timing_samples(&self) -> u32 {
        if self.timing_samples > 0 {
            self.timing_samples
        } else {
            self.samples
        }
    }
}

/// v1 per-track controller state (frozen snapshot; PBs are still shown in history).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackState {
    pub target_wpm: f64,
    pub difficulty: f64,
    pub unlocked_count: usize,
    pub lessons_completed: u32,
    #[serde(default)]
    pub best_net_wpm: f64,
    #[serde(default)]
    pub best_burst_wpm: f64,
}

/// v1 controller verdict (appears inside old session rows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoldilocksVerdict {
    TooEasy,
    Goldilocks,
    TooHard,
}

/// v1 per-lesson adjustment (appears inside old session rows).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DifficultyAdjustment {
    pub verdict: GoldilocksVerdict,
    pub prev_difficulty: f64,
    pub new_difficulty: f64,
    pub prev_target_wpm: f64,
    pub new_target_wpm: f64,
    pub unlocked_key: Option<char>,
    pub reason: String,
}

// ---------------------------------------------------------------------------
// v2 settings.
// ---------------------------------------------------------------------------

/// What the user wants to type faster: shares of prose, code and finance text.
/// The ROI ranking weights every key and transition by its frequency in this mix.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GoalMix {
    pub prose: f64,
    pub code: f64,
    pub finance: f64,
}

impl Default for GoalMix {
    fn default() -> Self {
        Self {
            prose: 0.5,
            code: 0.3,
            finance: 0.2,
        }
    }
}

impl GoalMix {
    /// Returns the mix scaled to sum to 1. Errors loudly on an all-zero or negative mix
    /// instead of silently substituting a default.
    pub fn normalized(self) -> Result<GoalMix, String> {
        if self.prose < 0.0 || self.code < 0.0 || self.finance < 0.0 {
            return Err("Goal mix shares must not be negative.".to_string());
        }
        let total = self.prose + self.code + self.finance;
        if total <= f64::EPSILON {
            return Err("Goal mix must have at least one non-zero share.".to_string());
        }
        Ok(GoalMix {
            prose: self.prose / total,
            code: self.code / total,
            finance: self.finance / total,
        })
    }

    /// Share of one domain.
    pub fn share(self, d: Domain) -> f64 {
        match d {
            Domain::Prose => self.prose,
            Domain::Code => self.code,
            Domain::Finance => self.finance,
        }
    }

    /// A goal that is 100% one kind of text.
    pub fn only(d: Domain) -> GoalMix {
        let on = |x: Domain| if x == d { 1.0 } else { 0.0 };
        GoalMix { prose: on(Domain::Prose), code: on(Domain::Code), finance: on(Domain::Finance) }
    }
}

/// Key sound in the GUI, synthesised with Web Audio (no audio files, no dependencies).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SoundProfile {
    #[default]
    Off,
    /// A short, quiet tick.
    Soft,
    /// A brighter, mechanical-style click.
    Click,
}

/// A saved custom text the user works through passage by passage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomPack {
    pub name: String,
    pub text: String,
    /// Character offset where the next passage starts.
    #[serde(default)]
    pub position: usize,
}

/// The persisted user profile (`profile.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserProfile {
    pub version: u32,
    #[serde(default = "default_profile_name")]
    pub profile_name: String,
    #[serde(default)]
    pub calibrated: bool,
    #[serde(default)]
    pub baseline_letter_wpm: f64,
    /// v1 field, kept so old files round-trip unchanged.
    #[serde(default = "default_track")]
    pub active_track: Track,
    #[serde(default)]
    pub tracks: BTreeMap<Track, TrackState>,
    #[serde(default)]
    pub keys: BTreeMap<char, KeyStats>,
    #[serde(default)]
    pub bigrams: BTreeMap<String, BigramStats>,
    #[serde(default)]
    pub total_lessons: u32,
    #[serde(default)]
    pub total_keystrokes: u64,
    #[serde(default)]
    pub last_session_at: Option<DateTime<Utc>>,
    /// v1 confusion counts (frozen; v2 keeps decaying confusions inside `skill`).
    #[serde(default)]
    pub confusions: BTreeMap<String, u32>,
    #[serde(default)]
    pub theme: ThemeName,
    #[serde(default)]
    pub input_mode: InputMode,
    #[serde(default)]
    pub drill_mode: DrillMode,
    #[serde(default = "default_true")]
    pub show_mini_keyboard: bool,
    #[serde(default)]
    pub daily_streak: u32,
    #[serde(default)]
    pub longest_streak: u32,
    #[serde(default)]
    pub last_practice_day: Option<String>,
    #[serde(default)]
    pub total_practice_secs: f64,

    // ----- v2 -----
    /// The v2 skill model (keys, transitions, retention, curriculum, controller).
    #[serde(default)]
    pub skill: SkillModel,
    #[serde(default)]
    pub goal: GoalMix,
    #[serde(default)]
    pub layout: LayoutId,
    /// Synthesised key sounds in the GUI (off by default).
    #[serde(default)]
    pub sound: SoundProfile,
    /// Show live WPM/accuracy while typing (off by default: typing stays distraction-free).
    #[serde(default)]
    pub show_live_stats: bool,
    /// Lesson scope filter.
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub custom_packs: Vec<CustomPack>,
    /// Best Net WPM per mode label (v2 personal bests).
    #[serde(default)]
    pub best_wpm: BTreeMap<String, f64>,
    /// Target lesson length in seconds.
    #[serde(default = "default_lesson_secs")]
    pub lesson_secs: u32,
    /// Fingerprints of recently served sentences (newest last), so text stays fresh.
    #[serde(default)]
    pub recent_sentences: Vec<u64>,
    /// Focus items of the last few lessons (newest last), so targets rotate.
    #[serde(default)]
    pub recent_focus: Vec<Vec<String>>,
    /// Running balance per domain (prose, code, finance): the domain owed the most text
    /// goes next, which keeps lessons in the goal mix without random streaks.
    #[serde(default)]
    pub domain_credit: [f64; 3],
}

fn default_lesson_secs() -> u32 {
    45
}

fn default_track() -> Track {
    Track::Letters
}

/// Monkeytype-compatible lesson metrics (persisted in `sessions.jsonl`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LessonMetrics {
    pub net_wpm: f64,
    pub raw_wpm: f64,
    pub burst_wpm: f64,
    pub accuracy_pct: f64,
    pub consistency_pct: f64,
    /// v1 name for the pace metric; v2 writes the same value as `clean_keystroke_pace_pct`.
    pub clean_within_pace_pct: f64,
    pub duration_secs: f64,
    pub total_keystrokes: usize,
    pub correct_keystrokes: usize,
    pub error_keystrokes: usize,
    pub per_second_raw_wpm: Vec<f64>,
    #[serde(default)]
    pub clean_keystroke_pace_pct: f64,
    #[serde(default)]
    pub error_seconds: Vec<bool>,
    #[serde(default)]
    pub effective_typing_secs: f64,
    #[serde(default)]
    pub longest_streak: usize,
}

/// One completed lesson, appended to `sessions.jsonl`. v1 rows and v2 rows share this
/// shape; fields that only one version writes are `Option` or defaulted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub timestamp: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Track>,
    #[serde(default)]
    pub focus_keys: Vec<char>,
    pub prompt: String,
    pub metrics: LessonMetrics,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjustment: Option<DifficultyAdjustment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_mastery_after: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overall_mastery_after: Option<f64>,
    #[serde(default)]
    pub mode: DrillMode,
    // ----- v2 -----
    /// Schema marker: 0 for v1 rows, 2 for v2 rows.
    #[serde(default)]
    pub v: u32,
    /// Lesson id (links the row to its raw input log in `keylog.jsonl`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Focus items this lesson targeted (keys like `"-"`, transitions like `"e;"`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus: Vec<String>,
    #[serde(default)]
    pub scope: Scope,
    /// Projected WPM on the goal mix after this lesson (from the skill model).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projected_wpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlocked: Option<char>,
    /// Kind of text, when the lesson was made of one kind (rows since v0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<Domain>,
}

/// Why an item is in a lesson.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FocusKind {
    /// Costs the most WPM on the goal mix right now.
    Bottleneck,
    /// Spaced-repetition review is due.
    Review,
    /// Newly unlocked key.
    New,
    /// Missed or slow in the previous lesson (micro-drill).
    Recent,
}

/// One targeted item and why it was chosen.
#[derive(Debug, Clone, Serialize)]
pub struct FocusItem {
    /// A key (`"-"`) or a transition (`"e;"`, `" t"` = word start t).
    pub item: String,
    pub kind: FocusKind,
    /// Estimated WPM gain on this lesson's kind of text if the item were typed at par.
    pub wpm_cost: f64,
    /// How often the lesson text contains it, and how that compares with ordinary text
    /// of the same kind (2.0 = twice as often as usual).
    pub hits: u32,
    pub lift: f64,
}

/// A generated lesson ready to type.
#[derive(Debug, Clone, Serialize)]
pub struct LessonPlan {
    /// Unique id; the GUI sends it back on completion so the server can find the plan.
    pub id: String,
    pub mode: DrillMode,
    pub scope: Scope,
    pub prompt: String,
    pub focus: Vec<FocusItem>,
    /// One plain-English sentence: why you are typing this right now.
    pub intent: String,
    /// Hard time limit for timed tests.
    pub time_limit_secs: Option<u64>,
    pub new_key: Option<char>,
    pub input_mode: InputMode,
    /// For custom-text packs: (pack index, character position after this passage).
    pub pack: Option<(usize, usize)>,
    /// Text replacements made while cleaning custom text (`’` typed as `'`).
    pub replaced: Vec<(char, char)>,
    /// Kind of text, if the lesson is made of one kind.
    pub domain: Option<Domain>,
    /// Word indexes after which the display starts a new row (between code lines and
    /// between unrelated passages). Purely visual: you still type one space.
    pub breaks: Vec<usize>,
    /// True when the same text is typed again; it cannot set a personal best.
    pub repeat: bool,
}
