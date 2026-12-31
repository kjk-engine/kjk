//! The ground under a vehicle that stands or floats over it.

use sim_core::math::{Vec3, add, cross, dot, scale, sub};
use sim_core::{DetQuat, Medium, SimId};
use sim_world::craft::{Contact, CraftBody};
use vehicle_api::{HandlingStep, turned};

use crate::slide::first_touch;
use crate::unit;

/// How far down the rays look, as a multiple of the height.
const REACH: f32 = 2.5;

/// How far above the vehicle's middle the rays start, as a multiple of the
/// height. A step in the ground can be higher than the vehicle's belly.
const HEADROOM: f32 = 1.0;

/// How far out the four rays are, as a share of the hull's half length and half
/// width.
const CORNER: f32 = 0.8;

/// The cosine of the steepest slope that counts as ground. What is steeper is a wall.
const LEVEL: f32 = 0.3;

/// The ground under a vehicle.
pub(crate) struct Under {
    /// How far the vehicle's middle is above it.
    pub height: f32,
    pub normal: Vec3,
    /// The craft whose deck it is. The ground of an area is no craft.
    pub craft: Option<u32>,
}

impl Under {
    /// How fast the ground moves below a vehicle whose middle is at `middle`, in metres per
    /// second. Only the deck of a craft moves.
    pub fn moves(&self, step: &HandlingStep<'_>, middle: Vec3, down: Vec3) -> Vec3 {
        self.craft.map_or([0.0; 3], |craft| {
            let below = add(middle, scale(down, self.height));
            step.around.moves(craft, below)
        })
    }

    /// Whether a ship whose belly is `belly` metres below its middle stands on it. The ground can
    /// be uneven. A ship also stands when only a part of its hull is on the ground, because it can
    /// sink no further.
    pub fn carries(
        &self,
        craft: &CraftBody,
        step: &HandlingStep<'_>,
        (down, belly): (Vec3, f32),
    ) -> bool {
        let stands_m = step.book.vehicles.landing.stands_m;
        self.height < belly + stands_m
            || first_touch(&craft.body, step.vehicle, step, scale(down, stands_m))
                .is_some_and(|touch| dot(touch.normal, down) < -LEVEL)
    }

    /// The state of a ship that this ground carries ([`Under::carries`]) and that came down to it
    /// with the velocity `vel`. It has touched down when the ground is level enough and the ship
    /// does not sink too fast.
    pub fn contact(
        &self,
        (craft, vel): (&CraftBody, Vec3),
        step: &HandlingStep<'_>,
        down: Vec3,
    ) -> Contact {
        let landing = &step.book.vehicles.landing;
        let up = scale(down, -1.0);
        // The cosine of the steepest slope.
        let steepest = turned([0.0, landing.slope_deg, 0.0]).turn_f32([0.0, 0.0, 1.0])[2];
        let deck = self.moves(step, craft.body.pos.metres_f32(), down);
        let sinks = dot(sub(vel, deck), down);
        if dot(self.normal, up) < steepest || sinks > landing.sink_m_s {
            return Contact::Free;
        }
        match self.craft {
            None => Contact::Ground,
            // The other craft takes the ship along until its pilot flies off.
            Some(_) if craft.control.takes_off() => Contact::Free,
            Some(deck) => Contact::TouchedDown(SimId(deck)),
        }
    }
}

/// What a vehicle touches whose repulsors or legs have ground below them. In open space, where
/// nothing falls, a deck below a vehicle does not carry it.
pub(crate) fn stands_on(step: &HandlingStep<'_>) -> Contact {
    match step.medium == Medium::Vacuum && step.gravity == [0.0; 3] {
        true => Contact::Free,
        false => Contact::Ground,
    }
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
        Some((met, touch.normal, touch.entity))
    };
    let hits = [
        corner(high[0], high[1]),
        corner(high[0], low[1]),
        corner(low[0], high[1]),
        corner(low[0], low[1]),
    ];
    let mut found = 0.0_f32;
    let (mut place, mut normals) = ([0.0; 3], [0.0; 3]);
    let mut craft = None;
    for (met, normal, entity) in hits.iter().flatten() {
        found += 1.0;
        craft = craft.or(entity.filter(|entity| step.around.is_craft(*entity)));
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
    let normal = slope
        .filter(|normal| dot(*normal, up) > LEVEL)
        .unwrap_or(up);
    Some(Under {
        height: dot(sub(middle, place), up),
        normal,
        craft,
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
