//! Biomechanical expectations: how much slower a keystroke *should* be because of
//! physics alone (which finger, how far the reach, Shift, same-finger repeats...).
//!
//! Everything is on the natural-log scale of the inter-keystroke interval (IKI).
//! Working in logs turns "20% slower" into "+0.18", so effects simply add up:
//! `ln(expected_ms) = your_base + key_effect(cur) + relation_effect(prev, cur)`.
//!
//! IMPORTANT (honesty note): the numbers below are *priors*, sensible starting
//! guesses informed by typing research, not values fitted to large data. The engine
//! scores your weaknesses as *residuals* against these expectations, and
//! [`crate::engine::priority::feature_costs`] reports your own measured cost per
//! feature class (Shift, same finger, word start, number row) from your data, so you
//! can see where your hands differ from the prior.

use crate::layout::{key_info, KeyInfo, Row};
use crate::model::Finger;
use serde::Serialize;

fn finger_effect(f: Finger) -> f64 {
    match f {
        Finger::LeftIndex | Finger::RightIndex => 0.0,
        Finger::LeftMiddle | Finger::RightMiddle => 0.03,
        Finger::LeftRing | Finger::RightRing => 0.10,
        Finger::LeftPinky | Finger::RightPinky => 0.18,
        Finger::Thumb => -0.05,
    }
}

fn row_effect(r: Row) -> f64 {
    match r {
        Row::Home | Row::Space => 0.0,
        Row::Top => 0.06,
        Row::Bottom => 0.10,
        Row::Number => 0.25,
    }
}

const SHIFT_EFFECT: f64 = 0.25;
const REPEAT_EFFECT: f64 = 0.05;
const SAME_FINGER_EFFECT: f64 = 0.35;
const SAME_HAND_EFFECT: f64 = 0.05;
const ALTERNATE_EFFECT: f64 = -0.10;
const WORD_START_EFFECT: f64 = 0.20;

/// Cost of pressing `ch` itself, regardless of what came before.
pub fn key_effect(ch: char) -> f64 {
    match key_info(ch) {
        Some(k) => finger_effect(k.finger) + row_effect(k.row) + if k.shift { SHIFT_EFFECT } else { 0.0 },
        None => 0.3,
    }
}

/// Feature classes of a transition, used both for the expected cost and for the
/// "your measured cost per feature" analytics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum Relation {
    /// First letter of a word (after Space): includes reading/planning time.
    WordStart,
    /// The Space key itself.
    WordEnd,
    /// Same key twice (`ll`).
    Repeat,
    /// Different keys, same finger (`ed`, `ju`): the slowest motion in typing.
    SameFinger,
    /// Different fingers, same hand (`as`, `io`).
    SameHand,
    /// Hands alternate (`th`, `en`): the fastest motion.
    Alternate,
}

impl Relation {
    pub fn label(self) -> &'static str {
        match self {
            Relation::WordStart => "word start",
            Relation::WordEnd => "space",
            Relation::Repeat => "double letter",
            Relation::SameFinger => "same finger",
            Relation::SameHand => "same hand",
            Relation::Alternate => "hand alternation",
        }
    }
}

/// Classifies the motion from `prev` to `cur`.
pub fn relation(prev: char, cur: char) -> Option<Relation> {
    if cur == ' ' {
        return Some(Relation::WordEnd);
    }
    if prev == ' ' {
        return Some(Relation::WordStart);
    }
    let (a, b): (KeyInfo, KeyInfo) = (key_info(prev)?, key_info(cur)?);
    if a.base == b.base {
        Some(Relation::Repeat)
    } else if a.finger == b.finger {
        Some(Relation::SameFinger)
    } else if a.finger.is_left_hand() == b.finger.is_left_hand() {
        Some(Relation::SameHand)
    } else {
        Some(Relation::Alternate)
    }
}

fn relation_effect(r: Relation) -> f64 {
    match r {
        Relation::WordStart => WORD_START_EFFECT,
        Relation::WordEnd => 0.0,
        Relation::Repeat => REPEAT_EFFECT,
        Relation::SameFinger => SAME_FINGER_EFFECT,
        Relation::SameHand => SAME_HAND_EFFECT,
        Relation::Alternate => ALTERNATE_EFFECT,
    }
}

/// Total expected log-scale cost of typing `cur` right after `prev`.
pub fn effect(prev: Option<char>, cur: char) -> f64 {
    let rel = prev.and_then(|p| relation(p, cur)).map(relation_effect).unwrap_or(0.0);
    key_effect(cur) + rel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physics_orders_motions_sensibly() {
        // Same-finger is slower than alternation; pinky/number row slower than index/home.
        assert!(effect(Some('e'), 'd') > effect(Some('t'), 'h'));
        assert!(key_effect('0') > key_effect('f'));
        assert!(key_effect('%') > key_effect('5'));
        assert_eq!(relation('e', 'd'), Some(Relation::SameFinger));
        assert_eq!(relation(' ', 't'), Some(Relation::WordStart));
        assert_eq!(relation('l', 'l'), Some(Relation::Repeat));
    }
}
