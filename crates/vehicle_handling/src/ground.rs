//! The ground under a vehicle that stands or floats over it.

use sim_core::DetQuat;
use sim_core::math::{Vec3, add, cross, dot, scale, sub};
use sim_world::craft::CraftBody;
use vehicle_api::HandlingStep;

use crate::unit;

/// How far down the rays look, as a multiple of the height.
const REACH: f32 = 2.5;

/// How far above the vehicle's middle the rays start, as a multiple of the
/// height. A step in the ground can be higher than the vehicle's belly.
const HEADROOM: f32 = 1.0;

/// How far out the four rays are, as a share of the hull's half length and half
/// width.
const CORNER: f32 = 0.8;

/// The ground under a vehicle.
pub(crate) struct Under {
    /// How far the vehicle's middle is above it.
    pub height: f32,
    pub normal: Vec3,
}

/// Looks for the ground with four rays along `down`. The vehicle's middle belongs
/// `height` metres above it.
pub(crate) fn under(
    craft: &CraftBody,
    step: &HandlingStep<'_>,
    down: Vec3,
    height: f32,
) -> Option<Under> {
    let (low, high) = step.vehicle.bounds;
    let middle = craft.body.pos.metres_f32();
    let corner = |x: f32, y: f32| {
        let at = craft.body.rot.turn_f32([x * CORNER, y * CORNER, 0.0]);
        let place = add(middle, at);
        let from = sub(place, scale(down, height * HEADROOM));
        let long = height * (HEADROOM + REACH);
        let touch = (step.around).ray(from, add(from, scale(down, long)))?;
        if touch.inside {
            return None;
        }
        let met = add(from, scale(down, long * touch.fraction));
        Some((met, touch.normal))
    };
    let hits = [
        corner(high[0], high[1]),
        corner(high[0], low[1]),
        corner(low[0], high[1]),
        corner(low[0], low[1]),
    ];
    let mut found = 0.0_f32;
    let (mut place, mut normals) = ([0.0; 3], [0.0; 3]);
    for (met, normal) in hits.iter().flatten() {
        found += 1.0;
        place = add(place, *met);
        normals = add(normals, *normal);
    }
    if found == 0.0 {
        return None;
    }
    let up = scale(down, -1.0);
    let place = scale(place, 1.0 / found);
    // The ground's slope is that of the four places. A flight of stairs is a
    // slope for a vehicle, though each of its steps is level.
    let slope = match hits {
        [Some(a), Some(b), Some(c), Some(d)] => {
            // From the right rear to the left front, and from the left rear to
            // the right front.
            let (one, other) = (sub(a.0, d.0), sub(b.0, c.0));
            unit(cross(other, one))
        }
        _ => unit(normals),
    };
    let normal = slope.filter(|normal| dot(*normal, up) > 0.3).unwrap_or(up);
    Some(Under {
        height: dot(sub(middle, place), up),
        normal,
    })
}

/// The rotation `rot`, leaned by the share `part` of the way to where its top
/// looks along `up`.
pub(crate) fn lean(rot: DetQuat, up: Vec3, part: f32) -> DetQuat {
    let top = rot.turn_f32([0.0, 0.0, 1.0]);
    let (axis, cos) = (cross(top, up), dot(top, up));
    if dot(axis, axis) < 1e-12 {
        return rot;
    }
    // Half of the turn from `top` to `up` as a quaternion that is not yet of
    // length 1, mixed with no turn at all.
    let whole = [axis[0], axis[1], axis[2], 1.0 + cos].map(f64::from);
    let part = f64::from(part);
    let long = whole.iter().map(|v| v * v).sum::<f64>().sqrt();
    let turn = DetQuat::nearest([
        whole[0] / long * part,
        whole[1] / long * part,
        whole[2] / long * part,
        whole[3] / long * part + 1.0 - part,
    ]);
    turn.after(rot)
}
