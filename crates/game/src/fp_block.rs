//! A held block as its holder sees it through the holder's own eyes.
//!
//! Under the duel rules the sim points a held block the way its holder
//! moves (`sim::skeleton::stance::Quadrant::of`). A holder that stands
//! still shows one pose. A holder that moves shows the parry toward the
//! top, the top left, the top right, the bottom left or the bottom right,
//! by the keys or the stick. Seen from outside that reads well. Seen
//! through the holder's own eyes the blade and the arms jumped across the
//! screen each time the way changed, and the arm often crossed right
//! before the eye.
//!
//! A body looked through its own eyes therefore shows one pose for as long
//! as its block is held, whatever way it moves:
//!
//! - **The pose** is the one the sim gives a holder that stands still
//!   (`sim::skeleton::stance::held_pose`). That is the stance set's
//!   standing guard, or JA's top parry where the body has no set. One
//!   blade, two blades and a staff each have their own. The first-person
//!   tuning's `block` picks another of JA's parries instead, or turns the
//!   single pose off (`fp_tune::Tune::block`).
//! - **The torso** holds the last frame of that pose's sequence
//!   (`cast::Figure::hold_block`). It blends there over `BLEND_MS` when
//!   the block begins, and back to what the sim plays over `BLEND_MS` when
//!   the block ends.
//! - **The blades the hands reach for** are worked out from that same
//!   torso (`sim_blades::in_hands`), so they are the still pose's blades.
//!   They are brought into view as any stance, block or parry is
//!   (`cast::into_view`).
//! - **The pose follows the body's movement a little** (`swayed`). It
//!   leans toward the side the body moves to, tips forward or back with a
//!   move forward or back, shifts a few centimetres the same way, and bobs
//!   with the steps. The pose itself does not change.
//!
//! The sim's block is untouched. It still points the way its holder moves,
//! other players still see that, and a body seen from outside is drawn as
//! before. A blow that lands on the block still shows. The torso then
//! plays what the sim plays for it, and the blade flicks toward where the
//! blow met it (`cast::flick`).

use bevy::math::{Quat, Vec3};
use sim::combat::Fighter;
use sim::combat::saber::Style;
use sim::motion::AnimTable;
use sim::skeleton::{Played, Quadrant};

/// How long the torso takes to blend to the held block's one pose, and
/// back to what the sim plays (ms).
pub(crate) const BLEND_MS: u32 = 150;
/// The time constant the sway eases in and out with as the block is
/// taken up and let go (ms), and the one it follows the body's movement
/// with (ms).
pub(crate) const EASE_MS: f32 = 90.0;
pub(crate) const MOVE_EASE_MS: f32 = 140.0;
/// How far the blades lean toward the side the body moves to at a full
/// run sideways, and how far they tip forward at a full run forward
/// (degrees). Running backward tips them back as far.
const TILT: f32 = 9.0;
const LEAN: f32 = 7.0;
/// How far the hilt shifts toward the side the body moves to at a full run
/// sideways, and how far it is pushed ahead at a full run forward
/// (metres). Running backward pulls it in as far.
const SHIFT: f32 = 0.03;
const PUSH: f32 = 0.03;
/// The speed of a run (metres a second), which a full lean stands for.
const RUN_SPEED: f32 = crate::fp_hands::RUN_SPEED;

/// The blades `fighter` holds, as an index of the sim's standing guards
/// and parries: 0 for one blade, 1 for two blades and 2 for a staff.
fn blades(fighter: &Fighter) -> usize {
    match fighter.saber.style {
        Some(Style::Dual) => 1,
        Some(Style::Staff) => 2,
        _ => 0,
    }
}

/// The parry the first-person tuning's `block` picks: none for the pose of
/// a holder that stands still (1), and the top left (2), the top right
/// (3), the bottom left (4) or the bottom right (5).
fn picked(block: u8) -> Option<Quadrant> {
    match block {
        2 => Some(Quadrant::TopLeft),
        3 => Some(Quadrant::TopRight),
        4 => Some(Quadrant::BottomLeft),
        5 => Some(Quadrant::BottomRight),
        _ => None,
    }
}

/// The one pose `fighter`'s held block shows through its own eyes: what
/// its torso plays, and the frame it holds. That is the frame the
/// sequence ends on: its last frame, or its first if it plays backward.
/// None with the single pose turned off (`block` 0), or where the skeleton
/// has no such sequence.
pub(crate) fn pose(table: &AnimTable, fighter: &Fighter, block: u8) -> Option<(Played, i32)> {
    if block == 0 {
        return None;
    }
    let set = table
        .stances()
        .and_then(|sets| Some((fighter.stance_set, sets.set(fighter.stance_set)?)));
    let blades = blades(fighter);
    let (played, sequence) = sim::skeleton::stance::held_pose(set, table, blades, picked(block))
        .or_else(|| sim::skeleton::stance::held_pose(set, table, blades, None))?;
    let last = if sequence.frame_lerp < 0 {
        0
    } else {
        (sequence.frames - 1).max(0)
    };
    Some((played, sequence.first_frame + last))
}

/// How the body moves across and along its view, as shares of a run: to
/// its right, and forward (each -1 to 1). `velocity` is the body's
/// (metres a second), and `forward` and `right` are the view's, level
/// with the floor.
pub(crate) fn moved(velocity: Vec3, (forward, right): (Vec3, Vec3)) -> [f32; 2] {
    [velocity.dot(right), velocity.dot(forward)].map(|speed| (speed / RUN_SPEED).clamp(-1.0, 1.0))
}

/// A held block's hilt `hilt` and the way its blade runs `rise` (game
/// space, metres), moved as the body moves. `moved` is how the body moves
/// to its right and forward (`moved`, eased), `bob` is how far its steps
/// move a hand to the right and down (`fp_hands::Stride::bob`), and
/// `share` is how much of both shows (0 to 1). The view looks along
/// `forward`, with `right` and `up`.
///
/// The blade is turned about the view's forward axis, so that a blade that
/// stands up leans toward the side moved to, and a blade held level
/// banks toward it. It is then turned about the view's right axis, so that
/// a blade that stands up tips forward. A blade held level across the view
/// does not tip.
pub(crate) fn swayed(
    (hilt, rise): (Vec3, Vec3),
    [forward, right, up]: [Vec3; 3],
    (moved, bob): ([f32; 2], [f32; 2]),
    share: f32,
) -> (Vec3, Vec3) {
    let [aside, ahead] = moved.map(|part| part * share);
    let hilt = hilt + right * (aside * SHIFT + bob[0] * share) + forward * (ahead * PUSH)
        - up * (bob[1] * share);
    let lean = Quat::from_axis_angle(forward, (aside * TILT).to_radians());
    let tip = Quat::from_axis_angle(-right, (ahead * LEAN).to_radians());
    (hilt, (lean * (tip * rise)).normalize_or(rise))
}

/// This module's checks, among the first-person tuning's probes
/// (`fp_tune::probes`). The eye looks along x, with its right along −y and
/// up along z. A body that stands still leaves the hilt and the blade
/// where they are. A blade that stands up leans 9° toward the right at a
/// full run to the right, and tips 7° forward at a full run forward. A
/// blade held level across the view banks at a run to the right, with the
/// end on that side lower, and does not tip at a run forward. The hilt
/// moves 3 cm to the right and 3 cm ahead. None of it shows at a share of
/// 0.
#[cfg(feature = "probes")]
pub(crate) fn sways() -> Result<String, String> {
    let axes = [Vec3::X, Vec3::NEG_Y, Vec3::Z];
    let hilt = Vec3::new(0.4, -0.05, -0.2);
    let still = swayed((hilt, Vec3::Z), axes, ([0.0; 2], [0.0; 2]), 1.0);
    let (to_right, leaned) = swayed((hilt, Vec3::Z), axes, ([1.0, 0.0], [0.0; 2]), 1.0);
    let (ahead, tipped) = swayed((hilt, Vec3::Z), axes, ([0.0, 1.0], [0.0; 2]), 1.0);
    let lean = leaned
        .dot(Vec3::NEG_Y)
        .atan2(leaned.dot(Vec3::Z))
        .to_degrees();
    let tip = tipped.dot(Vec3::X).atan2(tipped.dot(Vec3::Z)).to_degrees();
    // A blade held level, running to the view's right.
    let level = Vec3::NEG_Y;
    let (_, banked) = swayed((hilt, level), axes, ([1.0, 0.0], [0.0; 2]), 1.0);
    let (_, pushed) = swayed((hilt, level), axes, ([0.0, 1.0], [0.0; 2]), 1.0);
    let off = swayed((hilt, Vec3::Z), axes, ([1.0, 1.0], [0.01, 0.01]), 0.0);
    let run = moved(Vec3::new(0.0, -RUN_SPEED, 0.0), (Vec3::X, Vec3::NEG_Y));
    let ok = still == (hilt, Vec3::Z)
        && (lean - TILT).abs() < 1e-3
        && (tip - LEAN).abs() < 1e-3
        && ((to_right - hilt) - Vec3::NEG_Y * SHIFT).length() < 1e-5
        && ((ahead - hilt) - Vec3::X * PUSH).length() < 1e-5
        && banked.z < -0.1
        && (pushed - level).length() < 1e-5
        && off == (hilt, Vec3::Z)
        && run == [1.0, 0.0];
    sim::probe::check(
        ok,
        format!(
            "standing still moves {:?}; a run to the right leans the blade {lean:.2}° and moves \
             the hilt {:?}; a run forward tips it {tip:.2}° and moves the hilt {:?}; a level \
             blade banks to {banked:?} and tips to {pushed:?}; a share of 0 gives {off:?}; a run \
             to the right reads {run:?}",
            still.0 - hilt,
            to_right - hilt,
            ahead - hilt,
        ),
    )
}
