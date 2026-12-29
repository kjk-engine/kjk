//! Where a sound is heard from: how loud it is in each ear, given who
//! listens and where the sound is. Distances are in the game's units and
//! the numbers are Jedi Academy's volumes: a sound plays at full volume up
//! to a distance set by its kind, then fades by a fixed share per unit;
//! each ear hears half of it whatever the side and the other half by how
//! far the sound is to that side; and the volume comes out in whole steps
//! of 1/255. A KOTOR sound object instead fades straight from its near to
//! its far distance.

use glam::Vec3;

/// Within this distance a normal sound plays at full volume (units).
const FULL_RANGE: f32 = 256.0;
/// How much volume a sound loses for each unit past its full range.
const FADE: f32 = 0.0008;
/// The same for a voice that fades quickly.
const FADE_NEAR_VOICE: f32 = 0.004;
/// Half of each ear's weight is the same on both sides; the other half
/// follows which side the sound is on. An unplaced sound is heard at this
/// in each ear, so a bed heard as one is held at it too.
pub const EAR_SHARE: f32 = 0.5;
/// Both ears' volume for a sound made by the listener's own character.
const OWN_SOUND: f32 = 0.75;
/// Volumes come in whole steps of one in this many.
const STEPS: f32 = 255.0;
/// Within this distance of the listener (units, half a metre) a sound comes
/// less and less from a side, until it is in the middle of the head.
const BESIDE: f32 = 20.0;

/// Who hears: the eye, its right, its up, and the character it belongs to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Listener {
    pub origin: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub entity: Option<u32>,
}

impl Default for Listener {
    fn default() -> Listener {
        Listener {
            origin: Vec3::ZERO,
            right: Vec3::Y,
            up: Vec3::Z,
            entity: None,
        }
    }
}

/// How a sound falls off (the game's channels' rules, and KOTOR's sound
/// objects').
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Falloff {
    /// Most sounds.
    Normal,
    /// A sound that carries eight times as far before it fades.
    Far,
    /// A voice: full volume three times as far.
    Voice,
    /// A voice that fades quickly past 1.35 times as far.
    VoiceNear,
    /// Heard alike everywhere, and in both ears alike.
    Everywhere,
    /// Not placed: heard alike everywhere and in both ears alike (a
    /// conversation's voice, as reone and xoreos play it).
    Unplaced,
    /// A KOTOR sound object's: full within `near`, falling by normalized
    /// inverse-distance rolloff to silence at `far` (units);
    /// `placed`, from where it is, else in both ears alike.
    Range { near: f32, far: f32, placed: bool },
}

/// Where a sound is, and whose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Emitter {
    pub at: Vec3,
    pub entity: Option<u32>,
    pub falloff: Falloff,
}

/// One ear's weight for a sound at `side` (+1 right, -1 left): `ear` is +1
/// for the right ear, -1 for the left. Never below zero; above one when the
/// listener's right is longer than a unit.
fn ear(ear: f32, side: f32) -> f32 {
    (EAR_SHARE + (ear * EAR_SHARE) * side).max(0.0)
}

/// `volume` rounded down to a whole step, after losing `lost` of it.
fn stepped(lost: f32, volume: f32) -> f32 {
    (((1.0 - lost) * volume) * STEPS).max(0.0).floor() / STEPS
}

/// Normalized Miles/DirectSound3D inverse-distance rolloff clamped to `[0, 1]`:
/// `1.0` at `<= near`, inverse-distance `near / d` smoothly tapered to `0.0` at `>= far`.
fn range_volume(distance: f32, near: f32, far: f32) -> f32 {
    if distance <= near {
        return 1.0;
    }
    if distance >= far || far <= near {
        return 0.0;
    }
    if near > 0.0 {
        let span = far - near;
        ((near / distance) * ((far - distance) / span)).clamp(0.0, 1.0)
    } else {
        let t = (distance / far).clamp(0.0, 1.0);
        (1.0 - t).powi(2)
    }
}

/// How far off full volume lasts for a sound that is not a sound object's,
/// and what it loses for each unit past it.
fn fading(falloff: Falloff) -> (f32, f32) {
    match falloff {
        Falloff::Far => (FULL_RANGE * 8.0, FADE),
        Falloff::Voice => (FULL_RANGE * 3.0, FADE),
        Falloff::VoiceNear => (FULL_RANGE * 1.35, FADE_NEAR_VOICE),
        Falloff::Everywhere | Falloff::Unplaced => (f32::INFINITY, 0.0),
        Falloff::Normal | Falloff::Range { .. } => (FULL_RANGE, FADE),
    }
}

/// Whether a sound comes to `listener` from its place in the world, over a
/// distance and past walls. The listener's own character's do not, nor do
/// those heard alike everywhere.
pub fn placed(listener: &Listener, emitter: &Emitter) -> bool {
    let own = emitter.entity.is_some() && emitter.entity == listener.entity;
    !own && !matches!(emitter.falloff, Falloff::Everywhere | Falloff::Unplaced)
}

/// What the distance to `listener` leaves of `emitter`'s volume, 0 to 1:
/// what `gains` shares out to the ears, not in steps.
pub fn volume(listener: &Listener, emitter: &Emitter) -> f32 {
    if !placed(listener, emitter) {
        return 1.0;
    }
    let distance = emitter.at.distance(listener.origin);
    if let Falloff::Range { near, far, .. } = emitter.falloff {
        return range_volume(distance, near, far);
    }
    let (full, fade) = fading(emitter.falloff);
    (1.0 - (distance - full).max(0.0) * fade).max(0.0)
}

/// Where `emitter` is for the ears of `listener`: to the right, ahead and up,
/// 1 long, and shorter within `BESIDE`. `None` for a sound that comes from no
/// one place.
pub fn from(listener: &Listener, emitter: &Emitter) -> Option<Vec3> {
    let sided = !matches!(emitter.falloff, Falloff::Range { placed: false, .. });
    if !sided || !placed(listener, emitter) {
        return None;
    }
    let offset = emitter.at - listener.origin;
    let near = (offset.length() / BESIDE).min(1.0);
    let right = listener.right.normalize_or(Vec3::Y);
    let up = listener.up.normalize_or(Vec3::Z);
    let way = offset.normalize_or_zero() * near;
    Some(Vec3::new(
        way.dot(right),
        way.dot(up.cross(right)),
        way.dot(up),
    ))
}

/// The volumes `(left, right)` at which `listener` hears `emitter`.
///
/// The listener's own character's sounds play at a fixed volume in both
/// ears, wherever they are. An unplaced sound and one heard alike everywhere
/// are half volume in each ear: thunder, for one, is nowhere, and the place it
/// is given would put it in one ear. A
/// sound object's range holds full volume within `near` and attenuates by
/// normalized inverse-distance rolloff to silence at `far`, unstepped. Every
/// other sound keeps full volume to its kind's distance, then fades, and
/// is rounded down to a whole step.
pub fn gains(listener: &Listener, emitter: &Emitter) -> (f32, f32) {
    if emitter.entity.is_some() && emitter.entity == listener.entity {
        return (OWN_SOUND, OWN_SOUND);
    }
    let offset = emitter.at - listener.origin;
    let distance = offset.length();
    let side = listener.right.dot(offset.normalize_or_zero());
    let (full, fade) = match emitter.falloff {
        Falloff::Everywhere | Falloff::Unplaced => return (ear(-1.0, 0.0), ear(1.0, 0.0)),
        Falloff::Range { near, far, placed } => {
            let volume = range_volume(distance, near, far);
            let side = if placed { side } else { 0.0 };
            return (ear(-1.0, side) * volume, ear(1.0, side) * volume);
        }
        falloff => fading(falloff),
    };
    let lost = (distance - full).max(0.0) * fade;
    (
        stepped(lost, ear(-1.0, side)),
        stepped(lost, ear(1.0, side)),
    )
}
