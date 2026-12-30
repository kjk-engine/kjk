//! How the hull of a craft goes along walls and floors.

use sim_core::math::{Vec3, add, dot, scale, sub};
use sim_world::craft::RigidState;
use vehicle_api::{HandlingStep, Touch, VehicleDef};

/// How many surfaces a craft can run along in one tick.
const BUMPS: usize = 4;

/// Room around the way of a craft that has to be free as well before the craft goes
/// without any sweep, in metres.
const ROOM: f32 = 1.0;

/// How much of the speed into a wall comes back.
const BOUNCE: f32 = 0.1;

/// A little further away from a wall than the wall asks for, so that rounding
/// never leaves the craft inside.
const CLEAR: f32 = 0.001;

/// Moves the craft with its velocity for one tick. It goes along what it runs
/// into and loses the speed that it had against it. The answer is the fastest
/// speed into a wall, in metres per second.
pub(crate) fn slide(body: &mut RigidState, step: &HandlingStep<'_>) -> f32 {
    let mut left = step.seconds();
    let long = dot(body.vel, body.vel).sqrt() * left;
    let room = step.vehicle.reach + long + ROOM;
    if (step.around).is_clear(body.pos.metres_f32(), room) {
        go(body, scale(body.vel, left));
        return 0.0;
    }
    push_out(body, step);
    let mut hardest = 0.0_f32;
    for _ in 0..BUMPS {
        let way = scale(body.vel, left);
        if way == [0.0; 3] {
            break;
        }
        let met = first_touch(body, step.vehicle, step, way);
        let share = met.map_or(1.0, |met| met.fraction);
        go(body, scale(way, share));
        let Some(met) = met else { break };
        let into = -dot(body.vel, met.normal);
        if into > 0.0 {
            hardest = if into > hardest { into } else { hardest };
            body.vel = add(body.vel, scale(met.normal, into * (1.0 + BOUNCE)));
        }
        left *= 1.0 - share;
    }
    hardest
}

/// Moves the body by `way`. At the edge of its cell it stops.
fn go(body: &mut RigidState, way: Vec3) {
    match body.pos.past(way.map(f64::from)) {
        Some(pos) => body.pos = pos,
        None => body.vel = [0.0; 3],
    }
}

/// The first thing that any sphere of the hull meets on `way`.
pub(crate) fn first_touch(
    body: &RigidState,
    vehicle: &VehicleDef,
    step: &HandlingStep<'_>,
    way: Vec3,
) -> Option<Touch> {
    let middle = body.pos.metres_f32();
    let mut first: Option<Touch> = None;
    for bumper in &vehicle.bumpers {
        let from = add(middle, body.rot.turn_f32(bumper.at));
        let touch = step.around.sweep(from, add(from, way), bumper.radius);
        // A sphere that starts inside something is let out of it.
        if let Some(touch) = touch.filter(|touch| !touch.inside)
            && first.is_none_or(|first| touch.fraction < first.fraction)
        {
            first = Some(touch);
        }
    }
    first
}

/// Moves the craft out of a wall that it turned into. Each sphere is moved from
/// the middle of the craft to its place. When something is in the way, the craft
/// goes back by the rest of that way.
///
/// A long ship can be thin in the middle and thick at its nose. The way to the nose then goes
/// through a place beside the hull, where another craft can be. So another craft is only in the
/// way when it is at the place of the sphere as well.
fn push_out(body: &mut RigidState, step: &HandlingStep<'_>) {
    for bumper in &step.vehicle.bumpers {
        let middle = body.pos.metres_f32();
        let out = body.rot.turn_f32(bumper.at);
        if out == [0.0; 3] {
            continue;
        }
        let place = add(middle, out);
        let touch = step.around.sweep(middle, place, bumper.radius);
        let Some(touch) = touch.filter(|touch| !touch.inside) else {
            continue;
        };
        let craft = touch.entity.filter(|entity| step.around.is_craft(*entity));
        if craft.is_some_and(|craft| !step.around.reaches(craft, place, bumper.radius)) {
            continue;
        }
        let met = add(middle, scale(out, touch.fraction));
        let depth = -dot(sub(place, met), touch.normal);
        if depth > 0.0 {
            go(body, scale(touch.normal, depth + CLEAR));
        }
    }
}
