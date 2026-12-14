//! Conversation gesture state carried on `Fighter`.

use super::idle::{Acting, LOOPED_ROWS};

const LYING: [u16; 4] = [22, 23, 26, 30];
const LYING_ROWS: [u16; 5] = [76, 79, 81, 375, 568];
const SITTING: [u16; 6] = [35, 36, 37, 38, 39, 40];
const SITTING_ROWS: [u16; 6] = [457, 316, 317, 318, 319, 320];

fn one_of(animation: u16, constants: &[u16], rows: &[u16]) -> bool {
    constants.contains(&animation)
        || animation
            .checked_sub(LOOPED_ROWS)
            .is_some_and(|row| rows.contains(&row))
}

/// Whether `animation` is a loop a body lies down in.
pub fn lying(animation: u16) -> bool {
    one_of(animation, &LYING, &LYING_ROWS)
}

/// Whether `animation` is a loop a body lies or sits in.
pub fn posture(animation: u16) -> bool {
    lying(animation) || one_of(animation, &SITTING, &SITTING_ROWS)
}

/// A conversation line's gesture that its body plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gesture {
    pub talk: u32,
    pub animation: u16,
    pub since: u64,
    pub held: Option<Acting>,
    pub beneath: Option<Acting>,
}

impl Gesture {
    pub const BLANK: Gesture = Gesture {
        talk: 0,
        animation: 0,
        since: 0,
        held: None,
        beneath: None,
    };

    /// Whether `acting` is this gesture still in the body's slot.
    #[inline]
    pub fn shows(&self, acting: Option<Acting>) -> bool {
        acting
            .is_some_and(|acting| acting.animation == self.animation && acting.since == self.since)
    }
}
