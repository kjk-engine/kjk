//! The model of vehicles that float over the ground.
//!
//! Four rays look for the ground under the corners of the vehicle. A spring
//! holds the vehicle at its height over them, and the vehicle leans the way the
//! ground does. The pilot steers it by its speed along the ground and by how
//! fast it turns.

use sim_core::math::{Vec3, add, cross, dot, fmax, fmin, scale, sub};
use sim_core::{DetQuat, Medium};
use sim_world::craft::{Contact, CraftBody, CraftStats, vehicle_buttons};
use vehicle_api::{HandlingModel, HandlingStep, ModelKey, VehicleDef};

use crate::slide::slide;
use crate::{FULL_ROTATE, FULL_TRANSLATE, RADIANS, across, toward, unit};

/// Vehicles that float over the ground: `model = "hover"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Hover;

/// The places of the numbers in [`Hover::KEYS`].
mod key {
    pub const HEIGHT: usize = 0;
    pub const SPRING: usize = 1;
    pub const DAMPING: usize = 2;
    pub const TOP_SPEED: usize = 3;
    pub const BOOST_SPEED: usize = 4;
    pub const REVERSE_SPEED: usize = 5;
    pub const STRAFE_SPEED: usize = 6;
    pub const ACCEL: usize = 7;
    pub const BRAKE: usize = 8;
    pub const COAST: usize = 9;
    pub const BOOST_ACCEL: usize = 10;
    pub const TURN: usize = 11;
    pub const TURN_RESPONSE: usize = 12;
    pub const GRIP: usize = 13;
    pub const TILT_RESPONSE: usize = 14;
    pub const AIR_CONTROL: usize = 15;
    pub const JUMP_SPEED: usize = 16;
    pub const COUNT: usize = 17;
}

/// How far down the rays look, as a multiple of the height.
const REACH: f32 = 2.5;

/// How far above the vehicle's lowest place the rays start, as a multiple of the
/// height. A step in the ground can be higher than the vehicle's belly.
const HEADROOM: f32 = 1.0;

/// How far out the four rays are, as a share of the hull's half length and half
/// width.
const CORNER: f32 = 0.8;

/// The strongest push of the spring, in metres per second squared.
const MOST_LIFT: f32 = 80.0;

/// How close to its height the vehicle has to be to jump, as a multiple of the
/// height.
const JUMP_REACH: f32 = 1.3;

/// The first byte of [`CraftBody::model`] says whether the jump key was held in
/// the last tick.
const JUMP_HELD: usize = 0;

impl Hover {
    const KEYS: [ModelKey; key::COUNT] = [
        ModelKey::needed(
            "hover_height_m",
            [0.1, 20.0],
            "How high the middle of the vehicle floats over the ground.",
        ),
        ModelKey::with(
            "spring_hz",
            4.0,
            [0.2, 20.0],
            "How many times a second the vehicle would swing up and down without damping. A large number makes it stiff.",
        ),
        ModelKey::with(
            "damping",
            0.7,
            [0.0, 4.0],
            "How fast the swinging stops. With 1 the vehicle goes to its height without swinging.",
        ),
        ModelKey::needed(
            "top_speed_m_s",
            [0.5, rules::vehicles::limits::HOVER_M_S],
            "The speed at full throttle.",
        ),
        ModelKey::with(
            "boost_speed_m_s",
            0.0,
            [0.0, rules::vehicles::limits::HOVER_M_S],
            "The speed while the boost key is held. A vehicle with 0 has no boost.",
        ),
        ModelKey::with(
            "reverse_speed_m_s",
            6.0,
            [0.0, rules::vehicles::limits::HOVER_M_S],
            "The speed backwards.",
        ),
        ModelKey::with(
            "strafe_speed_m_s",
            0.0,
            [0.0, rules::vehicles::limits::HOVER_M_S],
            "The speed to the side.",
        ),
        ModelKey::needed(
            "accel_m_s2",
            [0.1, 200.0],
            "How much faster the vehicle gets each second.",
        ),
        ModelKey::with(
            "brake_m_s2",
            25.0,
            [0.1, 400.0],
            "How much slower the vehicle gets each second when the pilot brakes.",
        ),
        ModelKey::with(
            "coast_m_s2",
            6.0,
            [0.0, 400.0],
            "How much slower the vehicle gets each second when the pilot lets go of the throttle.",
        ),
        ModelKey::with(
            "boost_accel_mul",
            1.5,
            [1.0, 10.0],
            "How many times faster the vehicle speeds up while the boost key is held.",
        ),
        ModelKey::needed(
            "turn_deg_s",
            [1.0, 720.0],
            "How far the vehicle turns in a second at most.",
        ),
        ModelKey::with(
            "turn_response_hz",
            8.0,
            [0.1, 60.0],
            "How quickly the vehicle begins and ends a turn.",
        ),
        ModelKey::with(
            "grip_hz",
            3.0,
            [0.0, 60.0],
            "How quickly the vehicle stops sliding to the side. A small number lets it drift through turns.",
        ),
        ModelKey::with(
            "tilt_response_hz",
            6.0,
            [0.1, 60.0],
            "How quickly the vehicle leans the way the ground does.",
        ),
        ModelKey::with(
            "air_control",
            0.25,
            [0.0, 1.0],
            "How much of the throttle and of the grip is left when there is no ground below.",
        ),
        ModelKey::with(
            "jump_speed_m_s",
            0.0,
            [0.0, 60.0],
            "The speed upwards of a jump. A vehicle with 0 cannot jump.",
        ),
    ];
}

/// The ground under a vehicle.
struct Under {
    /// How far the vehicle's middle is above it.
    height: f32,
    normal: Vec3,
}

/// Looks for the ground with four rays along `down`.
fn under(craft: &CraftBody, step: &HandlingStep<'_>, down: Vec3) -> Option<Under> {
    let height = step.numbers[key::HEIGHT];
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
fn lean(rot: DetQuat, up: Vec3, part: f32) -> DetQuat {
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

impl HandlingModel for Hover {
    fn id(&self) -> &'static str {
        "hover"
    }

    fn keys(&self) -> &'static [ModelKey] {
        &Self::KEYS
    }

    fn check(&self, numbers: &[f32]) -> Result<(), (&'static str, String)> {
        let (top, boost) = (numbers[key::TOP_SPEED], numbers[key::BOOST_SPEED]);
        if boost > 0.0 && boost < top {
            return Err((
                "boost_speed_m_s",
                format!("it is {boost}, which is slower than the top speed of {top}"),
            ));
        }
        Ok(())
    }

    fn stats(&self, numbers: &[f32], vehicle: &VehicleDef) -> CraftStats {
        let side = if numbers[key::STRAFE_SPEED] > 0.0 {
            numbers[key::ACCEL]
        } else {
            0.0
        };
        CraftStats {
            mass_kg: vehicle.record.mass_kg,
            thrust: [
                numbers[key::ACCEL],
                numbers[key::BRAKE],
                side,
                side,
                0.0,
                0.0,
            ],
            turn: [0.0, numbers[key::TURN] * RADIANS, 0.0],
            top_speed: numbers[key::TOP_SPEED],
            boost_speed: numbers[key::BOOST_SPEED],
        }
    }

    fn side_keys_turn(&self) -> bool {
        true
    }

    fn step(&self, craft: &mut CraftBody, step: &HandlingStep<'_>) {
        let (n, stats, dt) = (step.numbers, step.stats, step.seconds());
        let control = craft.control;
        let pressed = |button: u16| control.buttons & button != 0;
        let fall = dot(step.gravity, step.gravity).sqrt();
        let down = unit(step.gravity).unwrap_or_else(|| craft.body.rot.turn_f32([0.0, 0.0, -1.0]));
        let up = scale(down, -1.0);

        // How the vehicle turns.
        let wanted = f32::from(control.rotate[1]) / FULL_ROTATE * stats.turn[1];
        let body = &mut craft.body;
        let quick = fmin(n[key::TURN_RESPONSE] * dt, 1.0);
        body.spin = [0.0, 0.0, body.spin[2] + (wanted - body.spin[2]) * quick];
        body.rot = body.rot.turned(body.spin.map(f64::from), f64::from(dt));

        let ground = under(craft, step, down);
        let body = &mut craft.body;
        let normal = ground.as_ref().map_or(up, |ground| ground.normal);
        body.rot = lean(body.rot, normal, fmin(n[key::TILT_RESPONSE] * dt, 1.0));

        // The speed along the ground.
        let nose = body.rot.turn_f32([1.0, 0.0, 0.0]);
        let ahead = unit(across(nose, normal)).unwrap_or(nose);
        let left = cross(normal, ahead);
        let hold = if ground.is_some() {
            1.0
        } else {
            n[key::AIR_CONTROL]
        };
        let throttle = f32::from(control.translate[0]) / FULL_TRANSLATE;
        let boost = pressed(vehicle_buttons::BOOST) && stats.boost_speed > 0.0 && throttle > 0.0;
        let brake = pressed(vehicle_buttons::BRAKE);
        let most = match (throttle >= 0.0, boost) {
            (true, true) => stats.boost_speed,
            (true, false) => stats.top_speed,
            (false, _) => n[key::REVERSE_SPEED],
        };
        let aim = if brake { 0.0 } else { throttle * most };
        let speed = dot(body.vel, ahead);
        let faster = aim * speed >= 0.0 && aim.abs() > speed.abs();
        let push = if brake || aim * speed < 0.0 {
            stats.thrust[1]
        } else if faster && boost {
            stats.thrust[0] * n[key::BOOST_ACCEL]
        } else if faster {
            stats.thrust[0]
        } else {
            n[key::COAST]
        };
        let speed = toward(speed, aim, push * hold * dt);
        let aside = -f32::from(control.translate[1]) / FULL_TRANSLATE * n[key::STRAFE_SPEED];
        let sliding = dot(body.vel, left);
        let sliding = sliding + (aside - sliding) * fmin(n[key::GRIP] * hold * dt, 1.0);

        // The spring that holds the vehicle up. It pulls down no harder than
        // the vehicle would fall.
        let mut rising = dot(body.vel, normal);
        let mut jumped = false;
        match &ground {
            None => rising -= fall * dt,
            Some(ground) => {
                let rate = 2.0 * std::f32::consts::PI * n[key::SPRING];
                let short = (n[key::HEIGHT] - ground.height) * dot(normal, up);
                // The spring is worked out with the speed after the tick, so a
                // stiff one never swings further with each tick.
                let stiff = rate * rate * dt;
                let soft = 1.0 + 2.0 * n[key::DAMPING] * rate * dt + stiff * dt;
                let push = ((rising + stiff * short) / soft - rising) / dt;
                rising += fmax(fmin(push, MOST_LIFT), -fall) * dt;
                let held = craft.model[JUMP_HELD] != 0;
                if pressed(vehicle_buttons::JUMP)
                    && !held
                    && n[key::JUMP_SPEED] > 0.0
                    && ground.height < n[key::HEIGHT] * JUMP_REACH
                {
                    rising = fmax(rising, n[key::JUMP_SPEED]);
                    jumped = true;
                }
            }
        }
        craft.model[JUMP_HELD] = u8::from(pressed(vehicle_buttons::JUMP));
        let along = add(scale(ahead, speed), scale(left, sliding));
        body.vel = add(along, scale(normal, rising));
        slide(body, step);
        craft.contact = match (&ground, jumped, step.medium) {
            (Some(_), false, Medium::Air) => Contact::Ground,
            _ => Contact::Free,
        };
    }
}
