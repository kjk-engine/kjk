//! Eye, chest, crosshair, and weapon muzzle geometry helpers.

use rules::ai::hands;

use crate::bulk::Bulk;
use crate::math::{self, Vec3, scale};
use crate::motion::{MotionState, SOLE_Z};

/// How far above the eye a player's crosshair line runs: the third-person
/// camera looks along the view at a point this high over the eye (JA's
/// `cg_thirdPersonVertOffset`), so the screen's middle is on that line.
pub const CROSSHAIR_ABOVE_EYE: f32 = hands::CROSSHAIR_ABOVE_EYE;

/// `Command::aim`'s step (units): 1.27 cm, the line ±63 units (1.6 m) off
/// the third-person one at most, past where the eyes are ever drawn.
pub const AIM_STEP: f32 = 0.5;

/// How far from the eyes (units, across the view) the crosshair line may
/// be taken for a raised gun's muzzle (`shot_muzzle`): 0.8 m.
pub const SIGHTS_REACH: f32 = 32.0;

/// Pitch and yaw in degrees from `from` toward `to`.
#[inline]
pub fn aim(from: Vec3, to: Vec3) -> (f32, f32) {
    let d = math::sub(to, from);
    let flat = math::flat_length(d);
    (math::atan2_deg(-d[2], flat), math::atan2_deg(d[1], d[0]))
}

/// Where a character's eye is (units).
#[inline]
pub fn eye(player: &MotionState) -> Vec3 {
    let [x, y, z] = player.origin;
    [x, y, z + player.eye_height]
}

/// Where a player's crosshair line passes over it (units): the line through
/// the middle of its screen, along its view; its shots go to what it meets.
#[inline]
pub fn crosshair(player: &MotionState) -> Vec3 {
    let [x, y, z] = eye(player);
    let [dx, dy, dz] = player.command_aim.map(|step| f32::from(step) * AIM_STEP);
    [x + dx, y + dy, z + CROSSHAIR_ABOVE_EYE + dz]
}

/// The `Command::aim` of a camera at `camera` (units) looking along
/// `player`'s view: how far its line runs off the third-person one, across
/// the view, in `AIM_STEP`s.
#[inline]
pub fn aim_for(player: &MotionState, camera: Vec3) -> [i8; 3] {
    let [x, y, z] = eye(player);
    let off = math::sub(camera, [x, y, z + CROSSHAIR_ABOVE_EYE]);
    let (forward, ..) = math::angle_vectors(player.view);
    let across = math::mad(off, -math::dot(off, forward), forward);
    across.map(|units| (units / AIM_STEP).round().clamp(-127.0, 127.0) as i8)
}

/// Its chest: what others aim at (units).
#[inline]
pub fn chest(player: &MotionState) -> Vec3 {
    chest_of(player, None)
}

/// What others aim at of a body (units): a humanoid's chest, the middle of
/// JA's box; a body met where its model is drawn (`world::body`), the
/// middle of its model's height over its origin.
#[inline]
pub fn chest_of(player: &MotionState, bulk: Option<&Bulk>) -> Vec3 {
    let [x, y, z] = player.origin;
    match bulk {
        Some(bulk) => {
            let middle = (bulk.min[2] + bulk.max[2]) * 0.5 / collision::UNIT;
            [x, y, z + SOLE_Z + middle]
        }
        None => [x, y, z + player.maxs_z * 0.5],
    }
}

/// Where a shot or a throw leaves a character standing as `ps`: `offsets`
/// units forward, right and up of its eye along its view
/// (`CalcMuzzlePoint`), snapped to whole units.
#[inline]
pub fn muzzle(ps: &MotionState, [f, r, u]: [f32; 3]) -> [f32; 3] {
    let (forward, right, up) = math::angle_vectors(ps.view);
    math::add(
        math::add(math::mad(eye(ps), f, forward), scale(right, r)),
        scale(up, u),
    )
    .map(f32::round_ties_even)
}

/// Where a shot from `hand` (0 the right, 1 the left) leaves: the left's
/// muzzle the right's mirrored across the view (`muzzle`).
#[inline]
pub fn hand_muzzle(ps: &MotionState, [f, r, u]: [f32; 3], hand: u8) -> [f32; 3] {
    muzzle(ps, [f, if hand == 1 { -r } else { r }, u])
}

/// Where a player's shot from `hand` leaves when its gun is `raised` of the
/// way to the eye, from 0 at the hip to 1 at the eye, while the player
/// looks through the character's own eyes (`holds::EYES`).
#[inline]
pub fn shot_muzzle(ps: &MotionState, offsets: [f32; 3], hand: u8, raised: f32) -> [f32; 3] {
    let hip = hand_muzzle(ps, offsets, hand);
    let raised = raised.clamp(0.0, 1.0);
    if raised == 0.0 {
        return hip;
    }
    let (forward, ..) = math::angle_vectors(ps.view);
    let eye = eye(ps);
    // The crosshair line's point level with the eyes along the view.
    let line = crosshair(ps);
    let level = math::mad(line, math::dot(math::sub(eye, line), forward), forward);
    let across = math::sub(level, eye);
    let off = math::length(across);
    let across = if off > SIGHTS_REACH {
        scale(across, SIGHTS_REACH / off)
    } else {
        across
    };
    let sights = math::mad(math::add(eye, across), offsets[0], forward);
    std::array::from_fn(|i| (hip[i] + (sights[i] - hip[i]) * raised).round_ties_even())
}
