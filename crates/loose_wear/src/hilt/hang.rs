//! The resting pose of a hilt on the belt, worked out each frame from the
//! posed body with no state of its own (`rest_pose`).

use glam::{Mat3, Quat, Vec3};
use loose::Frame;

use super::fit::Fit;
use super::{HiltKind, HiltStowShape, HipRig, Tapered, closest_between_tapered};

/// How long the belt loop is (metres): the hilt's collar hangs this far
/// below the loop's place on the belt.
pub const LOOP_LENGTH: f32 = 0.02;

/// How much farther (metres) than its own radius the hilt's axis keeps
/// from the hips, thighs and shins, so the metal never grazes the skin.
pub const CONTACT_MARGIN: f32 = 0.003;

/// The hilt is kept clear of the shin as well when this much of it
/// (metres) hangs below the loop: a double-bladed hilt's.
const SHIN_FROM_BELOW: f32 = 0.35;

/// How far a hilt leans back from straight down and out from the leg at
/// rest (degrees), by its kind and side (right, left). A single hilt on
/// the left leans back a little more than on the right, so two hilts worn
/// together do not hang as mirror images.
pub(super) fn lean(kind: HiltKind, side: usize) -> (f32, f32) {
    match (kind, side) {
        (HiltKind::Single | HiltKind::Crossguard, 0) => (10.0, 6.0),
        (HiltKind::Single | HiltKind::Crossguard, _) => (11.5, 6.0),
        (HiltKind::Short, _) => (8.0, 6.0),
        (HiltKind::Double, _) => (12.0, 6.0),
    }
}

/// How much of the way "down" turns from the pelvis's own down toward the
/// world's down, while the pelvis tilts by less than `TILT_FADE.0`. From
/// `TILT_FADE.0` to `TILT_FADE.1` degrees of tilt the share fades to 0, so
/// a roll or a flip keeps the hilt along the body.
const TILT_SHARE: f32 = 0.5;
const TILT_FADE: (f32, f32) = (30.0, 60.0);

/// How far (degrees) the hilt may be turned out from its lean to clear the
/// legs, and the steps the search for the least turn takes.
const CLEAR_MOST: f32 = 60.0;
const CLEAR_STEP: f32 = 3.0;

/// How many halvings refine the least turn that clears the legs.
const CLEAR_HALVINGS: usize = 6;

/// How softly (degrees) the lean gives way to the turn that clears the
/// legs (`smooth_max`). The pose then turns without a kink in its speed
/// on the frame a lifting thigh first meets the hilt.
const SMOOTH_TURN: f32 = 2.0;

/// A turn about the loop moves the hilt too little to matter nearer the
/// loop than this (metres). The hilt is tested against the body, and
/// pushed by it, only beyond this distance from the loop.
pub const LEVER_LEAST: f32 = 0.06;

/// When no turn clears the body, turns whose clearance is within this
/// (metres) of the best count as equally good, and the one nearest the
/// lean is taken.
const NEAR_BEST: f32 = 0.0005;

/// The smallest radius (metres) a capsule is narrowed to.
const NARROWEST: f32 = 0.01;

/// Whether a hilt of `shape` hangs low enough to be kept clear of the shin
/// (`SHIN_FROM_BELOW`).
pub(super) fn reaches_shin(shape: &HiltStowShape) -> bool {
    shape.below() > SHIN_FROM_BELOW
}

/// The way a hilt leaning `back` and `out` degrees turns away from `down`
/// on `side` (unit length, square to `down`), how far it turns (degrees),
/// and the way outward.
pub(super) fn leaning(
    rig: &HipRig,
    side: usize,
    down: Vec3,
    (back, out): (f32, f32),
) -> (Vec3, f32, Vec3) {
    let (forward, outward) = frame(rig, side, down);
    let toward = (-forward * back.to_radians().tan() + outward * out.to_radians().tan())
        .try_normalize()
        .unwrap_or(-forward);
    (toward, back.hypot(out), outward)
}

/// The body around one hilt as posed this frame, in the hip frame
/// (`HipRig`): the capsules the hilt is kept clear of, and the way down.
#[derive(Clone, Debug, PartialEq)]
pub struct Around {
    /// The hilt's fit to the body in the rest pose.
    pub fit: Fit,
    pub capsules: Vec<Tapered>,
    pub down: Vec3,
}

impl Around {
    /// The body around the hilt on `side`, whose fit is `fit`. `legs` takes a
    /// point of the thigh node's space, and one of the shin node's, into the
    /// pelvis node's space. The world's down is at `gravity` in the hip frame (unit
    /// length). The shin is left out for a hilt that does not reach it
    /// (`SHIN_FROM_BELOW`).
    pub fn of(
        rig: &HipRig,
        shape: &HiltStowShape,
        (side, fit): (usize, Fit),
        legs: [&dyn Fn(Vec3) -> Vec3; 2],
        gravity: Vec3,
    ) -> Around {
        let to_hip = rig.turn.inverse();
        let placed = |capsule: &Tapered, leg: usize| Tapered {
            ends: capsule.ends.map(|end| to_hip * legs[leg](end)),
            radii: capsule.radii,
        };
        // Each capsule is as much narrower as the hilt's fit to the skin
        // asks (`Fit::narrower`), so the fitted resting pose clears it.
        let narrowed = |capsule: Tapered, which: usize| Tapered {
            radii: capsule
                .radii
                .map(|radius| (radius - fit.narrower[which]).max(NARROWEST)),
            ..capsule
        };
        let mut capsules = vec![
            narrowed(rig.hips, 0),
            narrowed(placed(&rig.thigh[side], 0), 1),
        ];
        if reaches_shin(shape) {
            capsules.push(narrowed(placed(&rig.shin[side], 1), 2));
        }
        Around {
            fit,
            capsules,
            down: blended_down(gravity),
        }
    }
}

/// The way the hilt hangs from: the pelvis's own down turned toward the
/// world's (`gravity`, in the hip frame) by `TILT_SHARE`, faded out as the
/// pelvis tilts further (`TILT_FADE`).
fn blended_down(gravity: Vec3) -> Vec3 {
    let tilt = gravity.angle_between(Vec3::NEG_Z).to_degrees();
    let fade = ((tilt - TILT_FADE.0) / (TILT_FADE.1 - TILT_FADE.0)).clamp(0.0, 1.0);
    let fade = fade * fade * (3.0 - 2.0 * fade);
    let share = TILT_SHARE * (1.0 - fade);
    Vec3::NEG_Z
        .lerp(gravity, share)
        .try_normalize()
        .unwrap_or(Vec3::NEG_Z)
}

/// Where a hilt hangs: its axis's point at the loop's height (`top`), the
/// way along its axis from its upper end to its lower end (`along`, unit
/// length), and the way out from the body square to it (`out`). All in
/// the hip frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub top: Vec3,
    pub along: Vec3,
    pub out: Vec3,
}

/// The ways forward and outward on `side`, square to `down`.
pub fn frame(rig: &HipRig, side: usize, down: Vec3) -> (Vec3, Vec3) {
    let square = |v: Vec3, to: Vec3| (v - to * v.dot(to)).try_normalize();
    let forward = square(Vec3::Y, down).unwrap_or(Vec3::Y);
    let outward = Vec3::X * rig.out[side];
    let outward = square(outward - forward * outward.dot(forward), down).unwrap_or(outward);
    (forward, outward)
}

impl Pose {
    /// The hilt hung along `along` from its loop at `belt`, the loop
    /// hanging `down` and tied at the collar's side facing the body.
    pub fn hung(shape: &HiltStowShape, belt: Vec3, down: Vec3, along: Vec3, outward: Vec3) -> Pose {
        let out = (outward - along * outward.dot(along))
            .try_normalize()
            .unwrap_or(outward);
        Pose {
            top: belt + down * LOOP_LENGTH + out * shape.collar_radius,
            along,
            out,
        }
    }

    /// The hilt along `along`, turned about its loop's point `top`.
    pub fn about(top: Vec3, along: Vec3, outward: Vec3) -> Pose {
        let out = (outward - along * outward.dot(along))
            .try_normalize()
            .unwrap_or(outward);
        Pose { top, along, out }
    }

    /// The hilt's axis from its upper end to its lower end.
    pub fn ends(&self, shape: &HiltStowShape) -> (Vec3, Vec3) {
        (
            self.top - self.along * shape.d_above,
            self.top + self.along * shape.below(),
        )
    }

    /// The parts of the hilt's axis a turn about the loop moves: from
    /// `LEVER_LEAST` below the loop to the lower end, and from the upper
    /// end to `LEVER_LEAST` above the loop when the hilt reaches that far
    /// up (a double-bladed hilt's does). Each part comes with the sign of
    /// its side: 1 below the loop and -1 above it.
    pub fn levers(&self, shape: &HiltStowShape) -> [Option<(Vec3, Vec3, f32)>; 2] {
        let at = |below: f32| self.top + self.along * below;
        [
            (shape.below() > LEVER_LEAST).then(|| (at(LEVER_LEAST), at(shape.below()), 1.0)),
            (shape.d_above > LEVER_LEAST).then(|| (at(-shape.d_above), at(-LEVER_LEAST), -1.0)),
        ]
    }

    /// How far the hilt's surface is from the nearest of `capsules`, less
    /// `CONTACT_MARGIN` (metres), measured on the parts a turn moves
    /// (`levers`): below 0 when one of them touches a capsule.
    pub fn clearance(&self, shape: &HiltStowShape, capsules: &[Tapered]) -> f32 {
        self.levers(shape)
            .into_iter()
            .flatten()
            .flat_map(|(from, to, _)| {
                capsules
                    .iter()
                    .map(move |capsule| closest_between_tapered(from, to, capsule).distance)
            })
            .fold(f32::INFINITY, f32::min)
            - shape.radius
            - CONTACT_MARGIN
    }

    /// The hilt model's place in the pelvis node's space, its axis through
    /// `top` and `along`, its side `roll` faces turned to the body.
    pub fn place(&self, shape: &HiltStowShape, rig: &HipRig) -> Frame {
        let x = -self.out;
        let z = self.along;
        let y = z.cross(x);
        let turn = Quat::from_mat3(&Mat3::from_cols(x, y, z)) * Quat::from_rotation_z(shape.roll);
        let pivot = Vec3::new(shape.axis.x, shape.axis.y, shape.z_top + shape.d_above);
        let at = self.top - turn * pivot;
        Frame::new(rig.turn * at, (rig.turn * turn).normalize())
    }
}

/// The larger of `a` and `b`, rounded off over about `k` where they meet
/// so that it has no kink: it is never less than either.
pub fn smooth_max(a: f32, b: f32, k: f32) -> f32 {
    (a + b + ((a - b) * (a - b) + k * k).sqrt()) / 2.0
}

/// The hilt's resting pose on `side` of `rig`, with the body posed as
/// `around` has it: hung from its fitted belt loop, leaning back and out as
/// fitted to the body's skin (`Around::fit`), turned
/// further out and back as little as keeps it clear of the hips, thigh
/// and shin, by a smooth maximum of the two turns.
pub fn rest_pose(shape: &HiltStowShape, rig: &HipRig, side: usize, around: &Around) -> Pose {
    let down = around.down;
    // The belt loop and the lean at rest are fitted to the body's skin.
    let fit = around.fit;
    let (toward, lean, outward) = leaning(rig, side, down, fit.lean);
    let at = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Pose::about(fit.top, down * cos + toward * sin, outward)
    };
    let clear = |degrees: f32| at(degrees).clearance(shape, &around.capsules);
    let steps = (CLEAR_MOST / CLEAR_STEP) as usize;
    let turn = |step: usize| step as f32 * CLEAR_STEP;
    // The turn between `touching` (the hilt touches the body) and `free`
    // (it clears) where it starts to clear.
    let edge = |(mut touching, mut free): (f32, f32)| {
        for _ in 0..CLEAR_HALVINGS {
            let middle = (touching + free) / 2.0;
            if clear(middle) < 0.0 {
                touching = middle;
            } else {
                free = middle;
            }
        }
        free
    };
    // The least turn the body asks for. When the lean clears, it is the
    // top of the touching turns below the lean, which a lifting thigh
    // pushes up through the lean without a jump. When the lean touches,
    // it is the first turn past the lean that clears, or the turn that
    // comes nearest when none does. Only the turns on the lean's side
    // that matters are tried, most often the three or four below it.
    let needed = if clear(lean) >= 0.0 {
        (0..=steps)
            .rev()
            .map(turn)
            .filter(|&degrees| degrees < lean)
            .find(|&degrees| clear(degrees) < 0.0)
            .map_or(0.0, |touching| {
                edge((touching, (touching + CLEAR_STEP).min(lean)))
            })
    } else {
        let past: Vec<(f32, f32)> = (0..=steps)
            .map(turn)
            .filter(|&degrees| degrees > lean)
            .scan(false, |cleared, degrees| {
                (!std::mem::replace(cleared, false)).then(|| {
                    let gap = clear(degrees);
                    *cleared = gap >= 0.0;
                    (degrees, gap)
                })
            })
            .collect();
        match past.last() {
            Some(&(free, gap)) if gap >= 0.0 => {
                let touching = past
                    .len()
                    .checked_sub(2)
                    .map_or(lean, |before| past[before].0);
                edge((touching.max(lean), free))
            }
            _ => {
                let tried: Vec<(f32, f32)> = (0..=steps)
                    .map(turn)
                    .filter(|&degrees| degrees <= lean)
                    .map(|degrees| (degrees, clear(degrees)))
                    .chain(past.iter().copied())
                    .collect();
                let best = tried
                    .iter()
                    .map(|&(_, gap)| gap)
                    .fold(f32::NEG_INFINITY, f32::max);
                tried
                    .iter()
                    .filter(|&&(_, gap)| gap >= best - NEAR_BEST)
                    .min_by(|a, b| (a.0 - lean).abs().total_cmp(&(b.0 - lean).abs()))
                    .map_or(lean, |&(degrees, _)| degrees)
            }
        }
    };
    at(smooth_max(lean, needed, SMOOTH_TURN))
}
