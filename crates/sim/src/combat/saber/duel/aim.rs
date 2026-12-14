//! The sides of targeted blocks (the targeted blocks spec,
//! `docs/superpowers/specs/2026-11-15-targeted-blocks-design.md`, and the
//! block arcs spec). With targeted blocks on, a perfect block needs the
//! player's last camera turn to point toward the side that the swing comes
//! from: left, right or above.
//!
//! The block rule and the arcs both read the side of the turn from
//! `aim_side`, so the arcs and the rule always agree.

use super::unblockable;
use crate::combat::saber::{Move, Quad};
use crate::math;
use crate::motion::MotionState;
use crate::wire::{DecodeError, Reader};

pub use sim_world::saber::duel::{AimSide as Side, Turn, aim_side};

/// The side of the attacker's swing as the blocker sees it. None: no side.
///
/// A start or a transition is read as the attack it leads into, which
/// begins where it ends, so the side is known from the start of the swing.
/// The top quadrant is above. The other quadrants on the attacker's left or
/// right give a direction along the attacker's right vector. That direction
/// is the blocker's right when its dot product with the blocker's right
/// vector is above `targeted::SIDE_ON`, and the blocker's left when it is
/// below minus that. The bottom quadrant, an attacker standing side-on, and
/// a move that only a perfect block stops have no side.
pub fn swing_side(mv: Move, attacker_yaw: f32, blocker_yaw: f32) -> Option<Side> {
    swing_side_with_rules(mv, attacker_yaw, blocker_yaw, &rules::DEFAULTS)
}

/// [`swing_side`] reading a live [`rules::RuleBook`].
pub fn swing_side_with_rules(
    mv: Move,
    attacker_yaw: f32,
    blocker_yaw: f32,
    book: &rules::RuleBook,
) -> Option<Side> {
    let mv = if mv.start() || mv.transition() {
        mv.data().chain_attack
    } else {
        mv
    };
    if unblockable(mv) {
        return None;
    }
    let toward_right = match mv.data().start {
        Quad::T => return Some(Side::Above),
        Quad::B => return None,
        Quad::TL | Quad::L | Quad::BL => -1.0,
        Quad::TR | Quad::R | Quad::BR => 1.0,
    };
    let right_of = |yaw: f32| math::angle_vectors([0.0, yaw, 0.0]).1;
    let along = toward_right * math::dot(right_of(attacker_yaw), right_of(blocker_yaw));
    if along > book.duel.targeted.side_on {
        Some(Side::Right)
    } else if along < -book.duel.targeted.side_on {
        Some(Side::Left)
    } else {
        None
    }
}

pub(crate) trait TurnWire: Sized {
    fn decode(input: &mut Reader) -> Result<Self, DecodeError>;
}

impl TurnWire for Turn {
    fn decode(input: &mut Reader) -> Result<Turn, DecodeError> {
        if !input.since(crate::since::snapshot::FEAT_TARGETED_BLOCKS) {
            return Ok(Turn::NONE);
        }
        let at = input.at();
        match input.u8()? {
            0 => return Ok(Turn::NONE),
            2 => return Ok(Turn::KEYED),
            1 => {}
            _ => return Err(input.invalid("camera turn", at)),
        }
        let at = input.at();
        let aimed = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("camera turn aim", at)),
        };
        let aim = input.f32()?;
        let mut turn = Turn {
            aim: aimed.then_some(aim),
            part: input.u64()?,
            ..Turn::HELD
        };
        for slot in &mut turn.parts {
            *slot = [input.u32()? as i32, input.u32()? as i32];
        }
        Ok(turn)
    }
}

/// The side of the swing of `attacker`, playing `mv`, and the side that the
/// last camera turn `turn` of `blocker` points toward, in that order. The
/// block rule and the arcs both read the sides here.
pub fn sides(
    blocker: &MotionState,
    turn: &Turn,
    attacker: &MotionState,
    mv: Move,
) -> (Option<Side>, Option<Side>) {
    sides_with_rules(blocker, turn, attacker, mv, &rules::DEFAULTS)
}

/// [`sides`] reading a live [`rules::RuleBook`].
pub fn sides_with_rules(
    blocker: &MotionState,
    turn: &Turn,
    attacker: &MotionState,
    mv: Move,
    book: &rules::RuleBook,
) -> (Option<Side>, Option<Side>) {
    (
        swing_side_with_rules(mv, attacker.view[1], blocker.view[1], book),
        turn.side(),
    )
}

/// Whether a fighter playing `mv` has a swing under way: an attack, or the
/// start or the transition that leads into one.
pub fn swinging(mv: Move) -> bool {
    mv.attack() || mv.start() || mv.transition()
}

/// One hostile fighter the reticule offers as a possible threat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    /// How far the fighter stands from the player (units).
    pub distance: f32,
    /// Whether the fighter stands in front of the player (`duel::in_front`).
    pub in_front: bool,
    /// When the fighter's swing began, while one is under way.
    pub swing_began: Option<u64>,
}

/// The index of the threat among `near`. None: there is no threat.
///
/// Only a fighter in front of the player and within `threat_range` can be
/// the threat. Among those whose swing is under way, the one whose swing
/// began first is the threat. With none swinging, the nearest is.
pub fn threat(near: &[Near]) -> Option<usize> {
    let range = threat_range();
    (near.iter().enumerate())
        .filter(|(_, near)| near.in_front && near.distance <= range)
        .min_by(|(_, a), (_, b)| {
            let began = |near: &Near| (near.swing_began.is_none(), near.swing_began);
            began(a)
                .cmp(&began(b))
                .then(a.distance.total_cmp(&b.distance))
        })
        .map(|(index, _)| index)
}

/// Whether a block in the open window is perfect: the swing has no side, or
/// the last camera turn points toward the swing's side.
pub fn aimed(swing: Option<Side>, turned: Option<Side>) -> bool {
    swing.is_none() || swing == turned
}

/// The perfect block window (ms) of a player with targeted blocks on:
/// `targeted::WINDOW_PERCENT` of the normal window `normal_ms`.
pub fn window_ms(normal_ms: u64) -> u64 {
    window_ms_with_rules(normal_ms, &rules::DEFAULTS)
}

/// [`window_ms`] reading a live [`rules::RuleBook`].
pub fn window_ms_with_rules(normal_ms: u64, book: &rules::RuleBook) -> u64 {
    normal_ms * book.duel.targeted.window_percent / 100
}

/// How far away (units) a hostile fighter can be and still be the threat
/// whose swing side the reticule shows (`targeted::THREAT_M`).
pub fn threat_range() -> f32 {
    threat_range_with_rules(&rules::DEFAULTS)
}

/// [`threat_range`] reading a live [`rules::RuleBook`].
pub fn threat_range_with_rules(book: &rules::RuleBook) -> f32 {
    book.duel.targeted.threat_m / collision::UNIT
}
