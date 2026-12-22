//! Physical keyboard knowledge: which finger presses each character, which row it
//! sits on, whether it needs Shift, and how the physical keycaps are arranged for the
//! GUI keymap presets.
//!
//! This module is the single source of truth for key metadata. The TUI, the web GUI
//! (served as JSON by `web.rs`), the skill model (`engine::biomech`) and the lesson
//! generator all read from here, so they can never disagree about where a key is.

use crate::model::Finger;
use serde::{Deserialize, Serialize};

/// Which physical row a key lives on. Reaching away from the home row costs time,
/// so `engine::biomech` uses this as one of its "difficulty" features.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Row {
    Number,
    Top,
    Home,
    Bottom,
    Space,
}

/// Practice scopes the user can filter lessons and analytics by.
/// (These replace the v1 "tracks" as a UI filter; see `docs/V2_DESIGN.md`.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum Scope {
    #[default]
    All,
    Letters,
    Punctuation,
    Numbers,
    Symbols,
}

impl Scope {
    pub const ALL: [Scope; 5] = [
        Scope::All,
        Scope::Letters,
        Scope::Punctuation,
        Scope::Numbers,
        Scope::Symbols,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Scope::All => "all keys",
            Scope::Letters => "letters",
            Scope::Punctuation => "punctuation",
            Scope::Numbers => "numbers",
            Scope::Symbols => "symbols",
        }
    }

    /// True if the character `ch` belongs to this scope (`All` contains everything).
    pub fn contains(self, ch: char) -> bool {
        match self {
            Scope::All => true,
            other => category_of(ch) == Some(other),
        }
    }
}

/// Everything the engine needs to know about one typeable character.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct KeyInfo {
    /// The character as it appears in text (e.g. `'A'`, `'%'`, `' '`).
    pub ch: char,
    /// The unshifted legend of the physical key that produces it (e.g. `'5'` for `'%'`).
    pub base: char,
    pub finger: Finger,
    pub row: Row,
    /// True if Shift must be held (capitals and shifted symbols).
    pub shift: bool,
}

/// One row of the US ANSI main block: `(unshifted, shifted, finger)` per key.
/// Keeping fingers next to the legends makes the finger map easy to audit by eye.
const NUMBER_ROW: [(char, char, Finger); 13] = [
    ('`', '~', Finger::LeftPinky),
    ('1', '!', Finger::LeftPinky),
    ('2', '@', Finger::LeftRing),
    ('3', '#', Finger::LeftMiddle),
    ('4', '$', Finger::LeftIndex),
    ('5', '%', Finger::LeftIndex),
    ('6', '^', Finger::RightIndex),
    ('7', '&', Finger::RightIndex),
    ('8', '*', Finger::RightMiddle),
    ('9', '(', Finger::RightRing),
    ('0', ')', Finger::RightPinky),
    ('-', '_', Finger::RightPinky),
    ('=', '+', Finger::RightPinky),
];
const TOP_ROW: [(char, char, Finger); 13] = [
    ('q', 'Q', Finger::LeftPinky),
    ('w', 'W', Finger::LeftRing),
    ('e', 'E', Finger::LeftMiddle),
    ('r', 'R', Finger::LeftIndex),
    ('t', 'T', Finger::LeftIndex),
    ('y', 'Y', Finger::RightIndex),
    ('u', 'U', Finger::RightIndex),
    ('i', 'I', Finger::RightMiddle),
    ('o', 'O', Finger::RightRing),
    ('p', 'P', Finger::RightPinky),
    ('[', '{', Finger::RightPinky),
    (']', '}', Finger::RightPinky),
    ('\\', '|', Finger::RightPinky),
];
const HOME_ROW: [(char, char, Finger); 11] = [
    ('a', 'A', Finger::LeftPinky),
    ('s', 'S', Finger::LeftRing),
    ('d', 'D', Finger::LeftMiddle),
    ('f', 'F', Finger::LeftIndex),
    ('g', 'G', Finger::LeftIndex),
    ('h', 'H', Finger::RightIndex),
    ('j', 'J', Finger::RightIndex),
    ('k', 'K', Finger::RightMiddle),
    ('l', 'L', Finger::RightRing),
    (';', ':', Finger::RightPinky),
    ('\'', '"', Finger::RightPinky),
];
const BOTTOM_ROW: [(char, char, Finger); 10] = [
    ('z', 'Z', Finger::LeftPinky),
    ('x', 'X', Finger::LeftRing),
    ('c', 'C', Finger::LeftMiddle),
    ('v', 'V', Finger::LeftIndex),
    ('b', 'B', Finger::LeftIndex),
    ('n', 'N', Finger::RightIndex),
    ('m', 'M', Finger::RightIndex),
    (',', '<', Finger::RightMiddle),
    ('.', '>', Finger::RightRing),
    ('/', '?', Finger::RightPinky),
];

fn rows() -> [(Row, &'static [(char, char, Finger)]); 4] {
    [
        (Row::Number, &NUMBER_ROW),
        (Row::Top, &TOP_ROW),
        (Row::Home, &HOME_ROW),
        (Row::Bottom, &BOTTOM_ROW),
    ]
}

/// Looks up physical metadata for any typeable character (space included).
/// Returns `None` for characters that cannot be typed on a US ANSI layout.
pub fn key_info(ch: char) -> Option<KeyInfo> {
    if ch == ' ' {
        return Some(KeyInfo {
            ch,
            base: ' ',
            finger: Finger::Thumb,
            row: Row::Space,
            shift: false,
        });
    }
    for (row, keys) in rows() {
        for &(base, shifted, finger) in keys {
            if ch == base || ch == shifted {
                return Some(KeyInfo {
                    ch,
                    base,
                    finger,
                    row,
                    shift: ch == shifted,
                });
            }
        }
    }
    None
}

/// True if `ch` can be typed on the supported layout.
pub fn is_typeable(ch: char) -> bool {
    key_info(ch).is_some()
}

/// Scope category for a character. Uppercase letters are `Letters`; space has none.
pub fn category_of(ch: char) -> Option<Scope> {
    if ch.is_ascii_alphabetic() {
        Some(Scope::Letters)
    } else if ch.is_ascii_digit() {
        Some(Scope::Numbers)
    } else if matches!(ch, ',' | '.' | '\'' | '"' | ';' | ':' | '?' | '!' | '-') {
        Some(Scope::Punctuation)
    } else if is_typeable(ch) && ch != ' ' {
        Some(Scope::Symbols)
    } else {
        None
    }
}

/// The "curriculum key" a character belongs to: capitals unlock with their lowercase
/// letter, every other character is its own key. Space is always available.
pub fn unlock_key(ch: char) -> char {
    if ch.is_ascii_uppercase() {
        ch.to_ascii_lowercase()
    } else {
        ch
    }
}

/// Every curriculum key (lowercase letters, digits, punctuation and symbols; no space,
/// no capitals because those ride on their lowercase key).
pub fn curriculum_keys() -> Vec<char> {
    let mut out = Vec::new();
    for (_, keys) in rows() {
        for &(base, shifted, _) in keys {
            out.push(base);
            if !shifted.is_ascii_uppercase() {
                out.push(shifted);
            }
        }
    }
    out
}

/// Human hint for the GUI/TUI finger cue, e.g. `"% · left index + right shift"`.
pub fn finger_hint(ch: char) -> String {
    match key_info(ch) {
        None => format!("'{}'", ch),
        Some(info) if info.ch == ' ' => "space · thumb".to_string(),
        Some(info) => {
            let finger = info.finger.label().to_lowercase();
            if info.shift {
                let shift = if info.finger.is_left_hand() {
                    "right shift"
                } else {
                    "left shift"
                };
                format!("{} · {} + {}", ch, finger, shift)
            } else {
                format!("{} · {}", ch, finger)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Physical keymap presets for the GUI keyboard visual.
// ---------------------------------------------------------------------------

/// Which physical keyboard picture the GUI draws. Persisted in the profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LayoutId {
    /// Standard full-size US ANSI main block.
    #[default]
    Ansi,
    /// Laptop/compact: same main block, narrow modifiers, inverted-T arrow keys.
    Laptop,
    /// ASUS TUF F15: laptop deck plus a numeric keypad.
    TufF15,
}

impl LayoutId {
    pub const ALL: [LayoutId; 3] = [LayoutId::Ansi, LayoutId::Laptop, LayoutId::TufF15];

    pub fn label(self) -> &'static str {
        match self {
            LayoutId::Ansi => "ANSI full-size",
            LayoutId::Laptop => "Laptop / compact",
            LayoutId::TufF15 => "ASUS TUF F15",
        }
    }
}

/// One keycap in the GUI picture. `id` is what the GUI uses to highlight the key:
/// the unshifted legend for character keys, or a name like `"LSHIFT"` / `"SPACE"`.
#[derive(Debug, Clone, Serialize)]
pub struct Keycap {
    pub id: String,
    pub label: String,
    /// Shifted legend shown small on top (e.g. `"%"` on the `5` key), if any.
    pub shifted: Option<String>,
    /// Width in key units (1.0 = one letter key).
    pub w: f32,
}

/// A full physical keyboard picture: main block rows plus an optional extra block.
#[derive(Debug, Clone, Serialize)]
pub struct PhysicalLayout {
    pub id: LayoutId,
    pub name: &'static str,
    pub rows: Vec<Vec<Keycap>>,
    /// Numeric keypad rows (TUF F15 only); empty otherwise.
    pub numpad: Vec<Vec<Keycap>>,
}

fn cap(id: &str, label: &str, w: f32) -> Keycap {
    Keycap {
        id: id.to_string(),
        label: label.to_string(),
        shifted: None,
        w,
    }
}

fn char_caps(keys: &[(char, char, Finger)]) -> Vec<Keycap> {
    keys.iter()
        .map(|&(base, shifted, _)| Keycap {
            id: base.to_string(),
            label: base.to_string(),
            shifted: if shifted.is_ascii_uppercase() {
                None
            } else {
                Some(shifted.to_string())
            },
            w: 1.0,
        })
        .collect()
}

/// Builds the keycap picture for a preset. All presets share the same character keys
/// (US ANSI); they differ in modifier widths, the bottom row and the extra blocks.
pub fn physical_layout(id: LayoutId) -> PhysicalLayout {
    let compact = id != LayoutId::Ansi;

    let mut r0 = char_caps(&NUMBER_ROW);
    r0.push(cap("BACKSPACE", "⌫", if compact { 1.5 } else { 2.0 }));

    let mut r1 = vec![cap("TAB", "tab", 1.5)];
    let mut top = char_caps(&TOP_ROW);
    if let Some(last) = top.last_mut() {
        last.w = 1.5; // the backslash key is 1.5u wide on ANSI boards
    }
    r1.extend(top);

    let mut r2 = vec![cap("CAPS", "caps", 1.75)];
    r2.extend(char_caps(&HOME_ROW));
    r2.push(cap("ENTER", "enter", 2.25));

    let mut r3 = vec![cap("LSHIFT", "shift", 2.25)];
    r3.extend(char_caps(&BOTTOM_ROW));
    r3.push(cap("RSHIFT", "shift", if compact { 1.75 } else { 2.75 }));

    let r4 = if compact {
        vec![
            cap("LCTRL", "ctrl", 1.25),
            cap("FN", "fn", 1.0),
            cap("WIN", "win", 1.0),
            cap("LALT", "alt", 1.25),
            cap("SPACE", "", 5.75),
            cap("RALT", "alt", 1.0),
            cap("RCTRL", "ctrl", 1.0),
            cap("LEFT", "←", 1.0),
            cap("DOWN", "↓", 1.0),
            cap("RIGHT", "→", 1.0),
        ]
    } else {
        vec![
            cap("LCTRL", "ctrl", 1.25),
            cap("WIN", "win", 1.25),
            cap("LALT", "alt", 1.25),
            cap("SPACE", "", 6.25),
            cap("RALT", "alt", 1.25),
            cap("FN", "fn", 1.25),
            cap("MENU", "menu", 1.25),
            cap("RCTRL", "ctrl", 1.25),
        ]
    };

    let numpad = if id == LayoutId::TufF15 {
        vec![
            vec![cap("NUMLK", "num", 1.0), cap("NUM/", "/", 1.0), cap("NUM*", "*", 1.0), cap("NUM-", "-", 1.0)],
            vec![cap("NUM7", "7", 1.0), cap("NUM8", "8", 1.0), cap("NUM9", "9", 1.0), cap("NUM+", "+", 1.0)],
            vec![cap("NUM4", "4", 1.0), cap("NUM5", "5", 1.0), cap("NUM6", "6", 1.0), cap("NUMENT", "↵", 1.0)],
            vec![cap("NUM1", "1", 1.0), cap("NUM2", "2", 1.0), cap("NUM3", "3", 1.0), cap("NUM.", ".", 1.0)],
            vec![cap("NUM0", "0", 2.0), cap("NUMDEL", "del", 1.0), cap("NUMPAD_GAP", "", 1.0)],
        ]
    } else {
        Vec::new()
    };

    PhysicalLayout {
        id,
        name: id.label(),
        rows: vec![r0, r1, r2, r3, r4],
        numpad,
    }
}

// ---------------------------------------------------------------------------
// Shortcut registry: one table drives the GUI help, command palette and tooltips,
// and the TUI help screen, so documentation can never disagree with behaviour.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Shortcut {
    /// Stable action id the GUI binds to (e.g. `"next"`).
    pub action: &'static str,
    /// Key chord as displayed (e.g. `"Tab, Enter"`).
    pub keys: &'static str,
    /// Where it works: `"typing"`, `"result"`, `"screen"` (insights, settings, your text)
    /// or `"global"`.
    pub context: &'static str,
    pub description: &'static str,
}

pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut { action: "restart", keys: "Tab", context: "typing", description: "Restart" },
    Shortcut { action: "next", keys: "Tab+Enter", context: "typing", description: "New lesson" },
    Shortcut { action: "restart", keys: "Tab", context: "result", description: "Same text again" },
    Shortcut { action: "next", keys: "Space, Enter or Tab+Enter", context: "result", description: "Next lesson" },
    Shortcut { action: "drill", keys: "D", context: "result", description: "Drill the worst items" },
    Shortcut { action: "restart", keys: "R", context: "result", description: "Same text again" },
    Shortcut { action: "back", keys: "Esc", context: "screen", description: "Back to typing" },
    Shortcut { action: "palette", keys: "Ctrl+K", context: "global", description: "All commands" },
    Shortcut { action: "insights", keys: "Ctrl+I", context: "global", description: "Insights" },
    Shortcut { action: "word-delete", keys: "Ctrl+Backspace", context: "typing", description: "Delete word" },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_printable_ascii_char_has_metadata() {
        for b in 0x20u8..0x7f {
            let ch = b as char;
            assert!(key_info(ch).is_some(), "missing key info for {:?}", ch);
        }
    }

    #[test]
    fn shift_and_base_are_correct_for_symbols_and_capitals() {
        let pct = key_info('%').unwrap();
        assert!(pct.shift);
        assert_eq!(pct.base, '5');
        assert_eq!(pct.finger, Finger::LeftIndex);
        let cap_a = key_info('A').unwrap();
        assert!(cap_a.shift);
        assert_eq!(unlock_key('A'), 'a');
        assert!(!key_info(',').unwrap().shift);
    }

    #[test]
    fn curriculum_has_no_capitals_or_space_and_no_duplicates() {
        let keys = curriculum_keys();
        assert_eq!(keys.len(), 26 + 10 + 32);
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len());
        assert!(keys.iter().all(|c| !c.is_ascii_uppercase() && *c != ' '));
    }

    #[test]
    fn scopes_partition_curriculum() {
        for ch in curriculum_keys() {
            let n = Scope::ALL[1..].iter().filter(|s| s.contains(ch)).count();
            assert_eq!(n, 1, "{:?} must belong to exactly one scope", ch);
        }
    }

    #[test]
    fn layouts_build_with_expected_blocks() {
        assert!(physical_layout(LayoutId::Ansi).numpad.is_empty());
        assert!(!physical_layout(LayoutId::TufF15).numpad.is_empty());
        assert_eq!(physical_layout(LayoutId::Laptop).rows.len(), 5);
    }
}
