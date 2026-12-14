//! Grapple hold state carried on `Fighter`.

use collision::UNIT;
use sim_core::SimId;

use crate::combat::fighter::Fighter;
use crate::combat::sheet::Sheet;
use crate::math::{self, Vec3};
use crate::motion::MotionState;
use crate::saber::Kit;

/// One side of a grapple: who holds or is held, which finisher plays, when it
/// began, how many blows have landed, and whether the victim is dead or flying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grapple {
    pub partner: SimId,
    pub finisher: u8,
    pub grabber: bool,
    pub since: u64,
    pub blows: u8,
    pub dead: bool,
    pub flying: bool,
    pub finisher_cap: bool,
}

impl Grapple {
    pub const BLANK: Grapple = Grapple {
        partner: SimId(0),
        finisher: 0,
        grabber: false,
        since: 0,
        blows: 0,
        dead: false,
        flying: false,
        finisher_cap: false,
    };

    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
        out.u32(self.partner.0);
        out.u8(self.finisher);
        out.u8(u8::from(self.grabber)
            | u8::from(self.dead) << 1
            | u8::from(self.flying) << 2
            | u8::from(self.finisher_cap) << 3);
        out.u64(self.since);
        out.u8(self.blows);
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Grapple, sim_core::wire::DecodeError> {
        let partner = SimId(input.u32()?);
        let at = input.at();
        let finisher = input.u8()?;
        if finisher > 3 {
            return Err(input.invalid("grapple finisher", at));
        }
        let at = input.at();
        let flags = input.u8()?;
        if flags > 0b1111 {
            return Err(input.invalid("grapple flags", at));
        }
        Ok(Grapple {
            partner,
            finisher,
            grabber: flags & 1 != 0,
            dead: flags & 2 != 0,
            flying: flags & 4 != 0,
            finisher_cap: flags & 8 != 0,
            since: input.u64()?,
            blows: input.u8()?,
        })
    }
}

/// The finisher a movement key selects: forward is 1, left or right is 2, and
/// back is 3.
#[inline]
pub fn keyed_finisher(forward: i8, right: i8) -> Option<u8> {
    match (forward.signum(), right.signum()) {
        (0, 0) => None,
        (-1, 0) => Some(3),
        (_, 0) => Some(1),
        _ => Some(2),
    }
}

/// The finisher a grab plays: the key active at reach, else the key active at
/// start (`began`), else 1.
#[inline]
pub fn finisher(forward: i8, right: i8, began: u8) -> u8 {
    keyed_finisher(forward, right)
        .or((1..=3).contains(&began).then_some(began))
        .unwrap_or(1)
}

/// How far in JA units a victim `distance` units away may stand above or below
/// the grabber.
#[inline]
pub fn level_within(distance: f32) -> f32 {
    level_within_with_rules(distance, &rules::DEFAULTS)
}

/// [`level_within`] reading a live [`rules::RuleBook`].
#[inline]
pub fn level_within_with_rules(distance: f32, book: &rules::RuleBook) -> f32 {
    let grab = &book.duel.grab;
    let (sin, cos) = collision::trig::sin_cos_deg(grab.slope_deg);
    grab.height_units + distance * sin / cos
}

/// How far apart in JA units finisher `finisher` (1 to 3) places its pair.
#[inline]
pub fn gap_units(finisher: u8) -> f32 {
    gap_units_with_rules(finisher, &rules::DEFAULTS)
}

/// [`gap_units`] reading a live [`rules::RuleBook`].
#[inline]
pub fn gap_units_with_rules(finisher: u8, book: &rules::RuleBook) -> f32 {
    book.duel.grab.gap_m[usize::from(finisher.clamp(1, 3) - 1)] / UNIT
}

/// The horizontal unit direction from `from` toward `to`.
#[inline]
pub fn level_toward(from: Vec3, to: Vec3) -> Vec3 {
    let mut toward = math::sub(to, from);
    toward[2] = 0.0;
    math::normalize(&mut toward);
    toward
}

/// Whether `from` stands behind a character facing according to `ps`.
#[inline]
pub fn behind(ps: &MotionState, from: Vec3) -> bool {
    let (forward, ..) = math::angle_vectors([0.0, ps.view[1], 0.0]);
    math::dot(level_toward(ps.origin, from), forward) < 0.0
}

/// Whether `f` is reeling from a broken swing or recent pain.
#[inline]
pub fn staggered(f: &Fighter, now: u64) -> bool {
    f.saber.current_move.broken() || f.pain_until > now
}

/// Whether `f` with `sheet` parries a frontal grab with a ready blade.
#[inline]
pub fn blade_ready(
    f: &Fighter,
    sheet: &Sheet,
    tired: bool,
    now: u64,
    book: &rules::RuleBook,
) -> bool {
    let blade = Kit::of_with_rules(sheet, book).blade(f.hand);
    blade.is_some_and(|blade| !blade.saber || f.saber.on)
        && f.saber.thrown.is_none()
        && !tired
        && !staggered(f, now)
        && !f.saber.current_move.attack()
}

/// Compares `f`'s current HP against `pct` percent of `sheet.max_hp`.
#[inline]
pub fn health_vs(f: &Fighter, sheet: &Sheet, pct: i32) -> std::cmp::Ordering {
    (i64::from(f.hp) * 100).cmp(&(i64::from(sheet.max_hp) * 100 * i64::from(pct)))
}
