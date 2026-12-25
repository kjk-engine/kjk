//! Where a hilt's belt loop sits and how the hilt leans at rest, fitted to
//! the body's own skin in the rest pose (`of`).
//!
//! The capsules of `HipRig` say how wide a hip or a thigh is from a share
//! of its vertices. That is good enough to keep a moving leg out of the
//! hilt, but not to lay the hilt against a robe: a robe's thigh measured
//! 6.9 cm wide where its cloth hangs further out. The fit tests the hilt
//! against the skin's triangles (`skin::Surface`), as pull request 857
//! does for its fixed hip place.

use std::sync::Mutex;

use bevy::prelude::*;

use super::hang::{self, CONTACT_MARGIN, Pose};
use super::skin::Surface;
use super::{HiltStowShape, HipRig, closest_between_tapered};

/// A hilt's fit to one side of one body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// Where its belt loop hangs (hip frame).
    pub belt: Vec3,
    /// The point of the hilt's axis at the loop's height in the fitted
    /// pose (hip frame). The hilt turns about this point at rest and in
    /// its swing, however the pelvis tilts.
    pub top: Vec3,
    /// How far it leans back and out at rest (degrees).
    pub lean: (f32, f32),
    /// How much narrower (metres) the capsules of the hips, the thigh and
    /// the shin are taken to be, so that the fitted pose clears them. A
    /// capsule wider than the skin would push the hilt off the cloth.
    pub narrower: [f32; 3],
    /// Whether the fitted hilt is clear of the arm in the rest pose. The
    /// fit does not move the hilt out of the arm: on a slim body that put
    /// the belt loop up to 6 cm outside the hip, and the arm hangs there
    /// only in the rest pose.
    pub clears_arm: bool,
    /// How far (metres) the hilt's surface stands off the skin behind it,
    /// as a mean along its length, or `None` when no fit was found and the
    /// kind's own lean and the measured belt are kept.
    pub gap: Option<f32>,
}

/// How far (degrees) a hilt's lower end is tried leaning outward. Inward
/// leans are not tried: on the slim body they moved a staff's loop 5 cm
/// outside the hip to keep its upper end out of the waist.
const LEANS_OUT: [f32; 9] = [0.0, 3.0, 6.0, 9.0, 12.0, 16.0, 20.0, 25.0, 30.0];

/// How far (metres) the belt loop is tried from its measured place: toward
/// the body's middle at the most, and away from it at the most.
const SHIFT: (f32, f32) = (-0.03, 0.08);

/// How many halvings find the least shift that clears the skin: 7 find it
/// to under a millimetre.
const SHIFT_HALVINGS: usize = 7;

/// How far (metres) a point of the hilt's surface may lie inside the skin.
const SUNK_BY: f32 = 0.002;

/// The hilt's surface is tried at this many places along it, and at this
/// many points around it at each.
const ALONG: usize = 14;
const AROUND: usize = 6;

/// The skin tried reaches this far (metres) above the belt loop and below
/// the hilt's lower end.
const BAND: f32 = 0.12;

/// A fitted pose keeps this much (metres) more than its margin clear of
/// each capsule.
const CLEAR_BY: f32 = 0.001;

/// The points of the hilt's surface in `pose`.
fn surface_points(shape: &HiltStowShape, pose: &Pose) -> Vec<Vec3> {
    let (top, bottom) = pose.ends(shape);
    let across = pose.along.cross(pose.out);
    (0..ALONG)
        .flat_map(|i| {
            let centre = top.lerp(bottom, i as f32 / (ALONG - 1) as f32);
            (0..AROUND).map(move |j| {
                let (sin, cos) = (j as f32 / AROUND as f32 * std::f32::consts::TAU).sin_cos();
                centre + (pose.out * cos + across * sin) * shape.radius
            })
        })
        .collect()
}

/// The hilt hung from `belt` on `side`, leaning `lean` (back, out).
fn hung(shape: &HiltStowShape, rig: &HipRig, side: usize, belt: Vec3, lean: (f32, f32)) -> Pose {
    let down = Vec3::NEG_Z;
    let (toward, degrees, outward) = hang::leaning(rig, side, down, lean);
    let (sin, cos) = degrees.to_radians().sin_cos();
    Pose::hung(shape, belt, down, down * cos + toward * sin, outward)
}

/// The best place and lean for `shape` on `side`: of the outward leans
/// tried, each with its belt loop moved in or out as little as clears the
/// `cloth`, the one whose hilt lies nearest the cloth along its length,
/// with how far it stands off. `None` when no lean clears.
fn nearest(
    shape: &HiltStowShape,
    rig: &HipRig,
    side: usize,
    cloth: &Surface,
) -> Option<(f32, Vec3, (f32, f32))> {
    let (back, least_out) = hang::lean(shape.kind, side);
    let base = rig.belt(side, shape.kind);
    let outward = Vec3::X * rig.out[side];
    let clears = |pose: &Pose| {
        surface_points(shape, pose)
            .iter()
            .all(|&point| cloth.depth(point, Vec3::ZERO) <= SUNK_BY)
    };
    // No lean nearer the leg than the kind's own is tried. A staff hung
    // straight down on the slim body lay so near the thigh that a thigh
    // swung back 19 degrees turned its resting pose 18 degrees at once.
    LEANS_OUT
        .iter()
        .filter(|&&out| out >= least_out)
        .filter_map(|&out| {
            let lean = (back, out);
            let at = |shift: f32| hung(shape, rig, side, base + outward * shift, lean);
            if !clears(&at(SHIFT.1)) {
                return None;
            }
            let shift = if clears(&at(SHIFT.0)) {
                SHIFT.0
            } else {
                let (mut sunk, mut free) = SHIFT;
                for _ in 0..SHIFT_HALVINGS {
                    let middle = (sunk + free) / 2.0;
                    if clears(&at(middle)) {
                        free = middle;
                    } else {
                        sunk = middle;
                    }
                }
                free
            };
            let pose = at(shift);
            let gaps: Vec<f32> = surface_points(shape, &pose)
                .iter()
                .filter_map(|&point| cloth.gap(point, Vec3::ZERO))
                .collect();
            (!gaps.is_empty()).then(|| {
                // The points around the hilt are a radius from its axis
                // on average, so the mean less the radius is how far its
                // near side stands off.
                let mean = gaps.iter().sum::<f32>() / gaps.len() as f32;
                (mean - shape.radius, base + outward * shift, lean)
            })
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// `shape` hung on `side` from its measured place with its kind's own lean,
/// without a look at the skin.
fn unfitted(rig: &HipRig, shape: &HiltStowShape, side: usize) -> Fit {
    let (belt, lean) = (rig.belt(side, shape.kind), hang::lean(shape.kind, side));
    Fit {
        belt,
        top: hung(shape, rig, side, belt, lean).top,
        lean,
        narrower: [0.0; 3],
        clears_arm: true,
        gap: None,
    }
}

/// The fit of `shape` on `side` of `rig`, worked out in the rest pose.
pub fn fit(rig: &HipRig, shape: &HiltStowShape, side: usize) -> Fit {
    let base = rig.belt(side, shape.kind);
    let band = (base.z - shape.below() - BAND, base.z + BAND);
    let near = |skin: &Surface, reach: f32| skin.near(band, Vec3::ZERO, reach);
    let (cloth, arms) = (near(&rig.cloth, 0.3), near(&rig.arms, 0.6));
    let found = nearest(shape, rig, side, &cloth);
    let (belt, lean) = found.map_or((base, hang::lean(shape.kind, side)), |(_, belt, lean)| {
        (belt, lean)
    });
    let pose = hung(shape, rig, side, belt, lean);
    let clears_arm = surface_points(shape, &pose)
        .iter()
        .all(|&point| arms.depth(point, Vec3::ZERO) <= 0.0);
    let (top, bottom) = pose.ends(shape);
    let need = shape.radius + CONTACT_MARGIN + CLEAR_BY;
    let [thigh, shin] = rig.rest_legs[side];
    let narrower = [
        Some(rig.hips),
        Some(thigh),
        hang::reaches_shin(shape).then_some(shin),
    ]
    .map(|capsule| {
        capsule.map_or(0.0, |capsule| {
            (need - closest_between_tapered(top, bottom, &capsule).distance).max(0.0)
        })
    });
    Fit {
        belt,
        top: pose.top,
        lean,
        narrower,
        clears_arm,
        gap: found.map(|(gap, ..)| gap),
    }
}

/// What tells one fit from another: the rig (where it is kept, where its
/// right belt loop is and how many triangles its skin has), the side, and
/// the hilt's kind, length, radius and loop.
type Key = (usize, u32, usize, usize, u8, [u32; 3]);

/// The fits worked out so far, and `None` for each one that `FITTER` is to
/// work out.
static FITTED: Mutex<Vec<(Key, Option<Fit>)>> = Mutex::new(Vec::new());

fn key(rig: &HipRig, shape: &HiltStowShape, side: usize) -> Key {
    (
        std::ptr::from_ref(rig) as usize,
        rig.belt[0].x.to_bits(),
        rig.cloth.len(),
        side,
        shape.kind as u8,
        [shape.length, shape.radius, shape.d_above].map(f32::to_bits),
    )
}

fn known(key: &Key) -> Option<Fit> {
    FITTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|(known, _)| known == key)
        .and_then(|&(_, fit)| fit)
}

fn keep(key: Key, fit: Fit) {
    let mut fitted = FITTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match fitted.iter_mut().find(|(known, _)| *known == key) {
        Some((_, kept)) => *kept = Some(fit),
        None => fitted.push((key, Some(fit))),
    }
}

/// The fit of `shape` on `side` of `rig` (`fit`), worked out once for each
/// body and hilt. A fit takes 20 milliseconds or more, so what is drawn asks
/// `ready` first.
pub fn of(rig: &HipRig, shape: &HiltStowShape, side: usize) -> Fit {
    let key = key(rig, shape, side);
    known(&key).unwrap_or_else(|| {
        let fit = fit(rig, shape, side);
        keep(key, fit);
        fit
    })
}

static FITTER: crate::worker::Worker = crate::worker::Worker::new("hilt fit");

/// Whether the fit of `shape` on `side` of `rig` is known, so that `of`
/// takes no time. The first call has a thread work it out (`FITTER`).
pub fn ready(rig: &'static HipRig, shape: &HiltStowShape, side: usize) -> bool {
    let key = key(rig, shape, side);
    {
        let mut fitted = FITTED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, fit)) = fitted.iter().find(|(known, _)| *known == key) {
            return fit.is_some();
        }
        fitted.push((key, None));
    }
    let shape = *shape;
    FITTER.run(move || {
        let fit = crate::crash::catch_panic(|| fit(rig, &shape, side)).unwrap_or_else(|error| {
            // Without any fit the hilt would stay hidden for good.
            bevy::log::error!("a hilt hangs from its measured place, as its fit panicked: {error}");
            unfitted(rig, &shape, side)
        });
        keep(key, fit);
    });
    false
}
