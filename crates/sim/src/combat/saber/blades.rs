//! Where a character's blades are, each tick, as JA's server finds them
//! (`docs/COMBAT.md`): its own copy of the player's
//! skeleton follows the legs' and torso's animations (`Posed`, JA's
//! `G_UpdateClientAnims`: a new animation or a restart is set at the tick's
//! time with the server's blend, `BLEND_MS`, the torso at its saber style's
//! speed), is
//! posed with the server's look (`facing`, `saber::look`), placed at the
//! origin pushed ahead along the velocity (`skeleton::Placement::ahead`)
//! and turned to the legs' yaw,
//! and each blade of the weapon in hand runs from its hilt's `*blade<n>`
//! tag (`sim::skeleton`). The last place of each blade is kept (`Trail`) for
//! the next tick's sweep.
//!
//! Which blades (`slots`): a lightsaber is JA's `single_1` in the right
//! hand; two sabers the same again in the left (the second while it is
//! lit); a double-bladed one is `dual_1`'s two blades on the right hand.
//! A short lightsaber's blade is `SHORT_SABER_SHARE` of `single_1`'s, as
//! KOTOR's short hilts' blade planes are of the regular hilts' (issue 505).
//! KOTOR's swords, vibroblades and staves (C9) have no JA hilt: they take
//! the same tags with a stand-in length (`MELEE_LENGTH`, a delegated
//! decision).
//!

use crate::combat::saber::{Kit, SaberState, Style};
use crate::math::{self, Vec3};
use crate::motion::{Anim, MotionState};
use crate::skeleton::{
    self, Blade, BladeId, Blend, Frames, Hand, Placement, Playback, Played, Pose, SkeletonData,
    Under,
};
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

/// The JA sabers the sim's skeleton data holds, in this order: the host
/// loads them by these names (`SkeletonData::sabers`).
pub const SABERS: [&str; 2] = ["single_1", "dual_1"];
/// `SABERS`' single saber and double-bladed one.
const SINGLE: usize = 0;
pub const STAFF: usize = 1;

/// The stand-in length of a sword's or vibroblade's blade, and of each end
/// of a staff (units past the grip).
pub const MELEE_LENGTH: f32 = rules::sabers::blades::MELEE_LENGTH;
pub const MELEE_STAFF_LENGTH: f32 = rules::sabers::blades::MELEE_STAFF_LENGTH;

/// A blade's last place older than this counts as none (ms; rulebook 5.1).
pub const TRAIL_MS: u64 = rules::sabers::blades::TRAIL_MS;

/// The server's push of the model ahead along the velocity, per unit of
/// speed: JA's server frames of travel (`rules::sabers::blades::PUSH_FRAMES`
/// / `sv_fps`), taken over the sim's tick (the push stands for the lag
/// between what the server has and what a client sees, which scales with
/// the step).
pub fn push_per_speed(msec: u32) -> f32 {
    push_per_speed_with_rules(msec, &rules::DEFAULTS)
}

/// [`push_per_speed`] reading a live [`rules::RuleBook`].
pub fn push_per_speed_with_rules(msec: u32, book: &rules::RuleBook) -> f32 {
    book.sabers.blades.push_frames * msec as f32 / 1000.0
}

pub use sim_world::saber::blades::{Posed, Shown, Stance, Trail};
pub use sim_world::skeleton::sequence;

pub(crate) trait PosedWire {
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut Reader) -> Result<Posed, DecodeError>;
}

impl PosedWire for Posed {
    fn encode(&self, out: &mut Writer) {
        for part in [&self.legs, &self.torso] {
            write_fixed(out, part.as_ref(), &BLANK, encode_shown);
        }
    }

    fn decode(input: &mut Reader) -> Result<Posed, DecodeError> {
        Ok(Posed {
            legs: read_fixed(input, &BLANK, decode_shown, "posed legs flag")?,
            torso: read_fixed(input, &BLANK, decode_shown, "posed torso flag")?,
        })
    }
}

const BLANK_PLAYBACK: Playback = Playback {
    start_frame: 0,
    end_frame: 0,
    speed: 0.0,
    start_ms: 0,
    looping: false,
    blend: None,
};

const BLANK: Shown = Shown {
    anim: Anim::BOTH_STAND1,
    flip: false,
    playback: BLANK_PLAYBACK,
    plays: Played::OWN,
};

const BLANK_BLEND: Blend = Blend {
    start_ms: 0,
    length_ms: 0,
    frame: 0.0,
    next: 0,
    under: None,
};

const BLANK_UNDER: Under = Under {
    frame: 0.0,
    next: 0,
    start: Frames {
        current: 0,
        next: 0,
        lerp: 0.0,
    },
    amount: 0.0,
};

fn encode_shown(shown: &Shown, out: &mut Writer) {
    out.u16(shown.anim.index());
    out.u8(u8::from(shown.flip));
    let p = &shown.playback;
    out.u32(p.start_frame as u32);
    out.u32(p.end_frame as u32);
    out.f32(p.speed);
    out.u64(p.start_ms as u64);
    out.u8(u8::from(p.looping));
    write_fixed(out, p.blend.as_ref(), &BLANK_BLEND, |blend, out| {
        out.u64(blend.start_ms as u64);
        out.u32(blend.length_ms);
        out.f32(blend.frame);
        out.u32(blend.next as u32);
        write_fixed(out, blend.under.as_ref(), &BLANK_UNDER, |under, out| {
            out.f32(under.frame);
            out.u32(under.next as u32);
            out.u32(under.start.current as u32);
            out.u32(under.start.next as u32);
            out.f32(under.start.lerp);
            out.f32(under.amount);
        });
    });
    out.u16(shown.plays.0);
}

fn decode_flag(input: &mut Reader, what: &'static str) -> Result<bool, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(input.invalid(what, at)),
    }
}

fn decode_shown(input: &mut Reader) -> Result<Shown, DecodeError> {
    let at = input.at();
    let anim = Anim::from_index(input.u16()?).ok_or(input.invalid("posed animation", at))?;
    let flip = decode_flag(input, "posed flip")?;
    let start_frame = input.u32()? as i32;
    let end_frame = input.u32()? as i32;
    let speed = input.f32()?;
    let start_ms = input.u64()? as i64;
    let looping = decode_flag(input, "posed loop")?;
    let blend = read_fixed(
        input,
        &BLANK_BLEND,
        |input| {
            Ok(Blend {
                start_ms: input.u64()? as i64,
                length_ms: input.u32()?,
                frame: input.f32()?,
                next: input.u32()? as i32,
                under: read_fixed(
                    input,
                    &BLANK_UNDER,
                    |input| {
                        Ok(Under {
                            frame: input.f32()?,
                            next: input.u32()? as i32,
                            start: Frames {
                                current: input.u32()? as i32,
                                next: input.u32()? as i32,
                                lerp: input.f32()?,
                            },
                            amount: input.f32()?,
                        })
                    },
                    "posed blend's blend flag",
                )?,
            })
        },
        "posed blend flag",
    )?;
    // Older snapshots: every part plays its animation's own sequence.
    let plays = if input.since(crate::since::snapshot::FIX_BUG_REPORTS_2026_11_17) {
        Played(input.u16()?)
    } else if input.since(crate::since::snapshot::STANCE_PARRIES) {
        Played::of_sets_without_gaits(input.u16()?)
    } else if input.since(crate::since::snapshot::SIM_STANCE_SETS) {
        Played::of_short_sets(input.u16()?)
    } else {
        Played::OWN
    };
    Ok(Shown {
        anim,
        flip,
        playback: Playback {
            start_frame,
            end_frame,
            speed,
            start_ms,
            looping,
            blend,
        },
        plays,
    })
}

/// The length of a short lightsaber's blade, as a share of a regular
/// lightsaber's.
pub const SHORT_SABER_SHARE: f32 = rules::sabers::blades::SHORT_SABER / 100.0;

/// One blade a character holds: which of the data's blades on which hand,
/// a stand-in length for a melee weapon's, and whether it is a short
/// lightsaber's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub id: BladeId,
    pub stand_in: Option<f32>,
    pub short: bool,
}

impl Slot {
    /// Its blade's length (units). A melee weapon's blade is its stand-in.
    /// A lightsaber's blade is the data's (`full`), and a short lightsaber's
    /// blade is `SHORT_SABER_SHARE` of that.
    pub fn length(&self, full: Option<f32>) -> Option<f32> {
        self.length_with_rules(full, &rules::DEFAULTS)
    }

    /// [`Slot::length`] reading a live [`rules::RuleBook`].
    pub fn length_with_rules(&self, full: Option<f32>, book: &rules::RuleBook) -> Option<f32> {
        let share = if self.short {
            book.sabers.blades.short_saber / 100.0
        } else {
            1.0
        };
        self.stand_in.or(full.map(|full| full * share))
    }
}

/// The blades of the weapon in `hand` (see the module documentation):
/// none unlit, none of a saber in flight but the pair's left one.
pub fn slots(kit: &Kit, saber: &SaberState, hand: u8) -> [Option<Slot>; 2] {
    slots_with_rules(kit, saber, hand, &rules::DEFAULTS)
}

/// [`slots`] reading a live [`rules::RuleBook`].
pub fn slots_with_rules(
    kit: &Kit,
    saber: &SaberState,
    hand: u8,
    book: &rules::RuleBook,
) -> [Option<Slot>; 2] {
    let blades = &book.sabers.blades;
    let Some(blade) = kit.blade(hand) else {
        return [None; 2];
    };
    if !saber.on {
        return [None; 2];
    }
    // The left blade of a pair is the other hand's weapon.
    let other = kit.blade(1 - hand.min(1)).unwrap_or(blade);
    let slot = |hand, saber, which, staff| {
        let blade = if hand == Hand::Left { other } else { blade };
        let stand_in = (!blade.saber).then_some(if staff {
            blades.melee_staff_length
        } else {
            blades.melee_length
        });
        Some(Slot {
            id: BladeId {
                hand,
                saber,
                blade: which,
            },
            stand_in,
            short: blade.saber && blade.short,
        })
    };
    let second = !saber.second_off;
    let away = saber.thrown.is_some();
    if blade.double {
        if away {
            return [None; 2];
        }
        [
            slot(Hand::Right, STAFF, 0, true),
            second.then(|| slot(Hand::Right, STAFF, 1, true)).flatten(),
        ]
    } else if kit.forced_style(hand) == Some(Style::Dual) {
        [
            (!away)
                .then(|| slot(Hand::Right, SINGLE, 0, false))
                .flatten(),
            second.then(|| slot(Hand::Left, SINGLE, 0, false)).flatten(),
        ]
    } else if away {
        [None; 2]
    } else {
        [slot(Hand::Right, SINGLE, 0, false), None]
    }
}

/// An angle in degrees brought to (−180, 180] by whole turns.
pub fn normalize_180(angle: f32) -> f32 {
    let mut angle = angle;
    while angle > 180.0 {
        angle -= 360.0;
    }
    while angle <= -180.0 {
        angle += 360.0;
    }
    angle
}

/// Where a character standing as `ps` stands for its blades: its origin
/// pushed ahead, facing its legs' yaw (`Posed::pose`).
pub fn placement(ps: &MotionState, msec: u32, legs_yaw: f32) -> Placement {
    placement_with_rules(ps, msec, legs_yaw, &rules::DEFAULTS)
}

/// [`placement`] reading a live [`rules::RuleBook`].
pub fn placement_with_rules(
    ps: &MotionState,
    msec: u32,
    legs_yaw: f32,
    book: &rules::RuleBook,
) -> Placement {
    Placement::ahead(
        ps.origin,
        ps.velocity,
        push_per_speed_with_rules(msec, book),
        legs_yaw,
    )
}

/// `slot`'s blade in the world at `now` (units), its length the data's or
/// the stand-in's.
pub fn place(
    data: &SkeletonData,
    pose: &Pose,
    now: u64,
    placement: &Placement,
    slot: &Slot,
) -> Option<Blade> {
    let length = slot.length(data.saber_blade(slot.id).map(|b| b.length))?;
    let bolt = skeleton::bolt(data, pose, now as i64, skeleton::Bolt::Blade(slot.id))?;
    Some(Blade::of(&skeleton::world(&bolt, placement), length))
}

/// A blade now and where it was a tick ago, if it was placed then.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sweep {
    pub before: Option<Trail>,
    pub now: Blade,
    pub length: f32,
}

impl Sweep {
    /// The trail it leaves for the next tick.
    pub fn trail(&self, now_ms: u64) -> Trail {
        Trail {
            muzzle: self.now.muzzle,
            direction: self.now.direction,
            at_ms: now_ms,
        }
    }

    /// Where it was, or where it is when it has no fresh trail.
    pub fn start(&self) -> (Vec3, Vec3) {
        self.before
            .map_or((self.now.muzzle, self.now.direction), |t| {
                (t.muzzle, t.direction)
            })
    }
}

/// The trail of a blade last placed at `trail`, if it is still fresh at
/// `now_ms`.
pub fn fresh(trail: Option<Trail>, now_ms: u64) -> Option<Trail> {
    fresh_with_rules(trail, now_ms, &rules::DEFAULTS)
}

/// [`fresh`] reading a live [`rules::RuleBook`].
pub fn fresh_with_rules(
    trail: Option<Trail>,
    now_ms: u64,
    book: &rules::RuleBook,
) -> Option<Trail> {
    let trail_ms = book.sabers.blades.trail_ms;
    trail.filter(|t| now_ms.saturating_sub(t.at_ms) <= trail_ms)
}

/// The boxes along `blade` (units) that bolts and shots clip against:
/// cubes `rules::sabers::bolts::BLADE_REACH` either side of points from the
/// muzzle to the tip, close enough that they overlap, so the blade is a
/// thin rod and not one box around it.
pub fn bolt_boxes(blade: &Blade) -> impl Iterator<Item = (Vec3, Vec3)> {
    bolt_boxes_with_rules(blade, &rules::DEFAULTS)
}

/// [`bolt_boxes`] reading a live [`rules::RuleBook`].
pub fn bolt_boxes_with_rules(
    blade: &Blade,
    book: &rules::RuleBook,
) -> impl Iterator<Item = (Vec3, Vec3)> {
    let reach = book.sabers.bolts.blade_reach;
    let along = math::sub(blade.tip, blade.muzzle);
    let pieces = (math::length(along) / reach).ceil().max(1.0) as usize;
    (0..=pieces).map(move |at| {
        let point = math::mad(blade.muzzle, at as f32 / pieces as f32, along);
        (point.map(|v| v - reach), point.map(|v| v + reach))
    })
}

/// The unit direction from `a` to `b`, or none where they meet.
pub fn toward(a: Vec3, b: Vec3) -> Option<Vec3> {
    let mut d = math::sub(b, a);
    (math::normalize(&mut d) > 0.0).then_some(d)
}
