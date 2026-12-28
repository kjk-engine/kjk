//! The model of vehicles with wheels or tracks.
//!
//! Each wheel has a ray that looks for the ground under it. Where it finds some,
//! a spring holds the vehicle up. The springs lift, pitch and roll the body, so
//! it nods when it brakes and leans on a slope. The wheels that touch the ground
//! drive the vehicle, brake it and keep it from sliding to the side. A vehicle in
//! the air has only its speed.

use sim_core::math::{Vec3, add, cross, dot, fclamp, fmax, fmin, scale};
use sim_world::craft::{Contact, CraftBody, CraftStats, Load, RigidState};
use vehicle_api::{
    HandlingModel, HandlingStep, MAX_WHEELS, ModelKey, Moving, VehicleDef, WheelDef,
};

use crate::drive::{Pushes, Throttle, falling};
use crate::ground::lean;
use crate::slide::slide;
use crate::{FULL_ROTATE, RADIANS, across, toward, unit};

/// Vehicles with wheels or tracks: `model = "wheeled"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Wheeled;

/// The places of the numbers in [`Wheeled::KEYS`].
mod key {
    pub const STEERING: usize = 0;
    pub const TOP_SPEED: usize = 1;
    pub const BOOST_SPEED: usize = 2;
    pub const REVERSE_SPEED: usize = 3;
    pub const ACCEL: usize = 4;
    pub const BRAKE: usize = 5;
    pub const COAST: usize = 6;
    pub const BOOST_ACCEL: usize = 7;
    pub const TURN: usize = 8;
    pub const TURN_RADIUS: usize = 9;
    pub const TURN_RESPONSE: usize = 10;
    pub const GRIP: usize = 11;
    pub const SPRING: usize = 12;
    pub const DAMPING: usize = 13;
    pub const TRAVEL: usize = 14;
    pub const BODY_ROLL: usize = 15;
    pub const COUNT: usize = 16;
}

/// The words of the key `steering`.
const STEERING: [&str; 2] = ["wheels", "tracks"];
/// The place of `tracks` in [`STEERING`].
const TRACKS: f32 = 1.0;

/// A surface that is steeper than this is a wall for a wheel. It is the cosine of
/// the angle to the vehicle's top.
const WALL: f32 = 0.5;

/// How often the springs are worked out in a tick. Each of them moves the whole
/// body, so they have to agree.
const ROUNDS: usize = 4;

/// The share of its way that a wheel is let out of the ground in one tick when
/// its spring is at its end.
const LET_OUT: f32 = 0.3;

/// How fast a wheel is let out of the ground at most, in metres per second. A
/// faster push would throw the vehicle into the air.
const LET_OUT_M_S: f32 = 1.0;

/// How much of the grip a turn uses at most. The rest keeps the vehicle on its
/// line.
const TURN_GRIP: f32 = 0.9;

/// A vehicle that is slower than this stands on its brake when nobody drives it,
/// in metres per second.
const PARKED_M_S: f32 = 1.0;

/// How quickly a vehicle comes back onto its wheels when fewer than half of them
/// touch the ground or when it has tipped over, in shares of the way in a second.
const RIGHTING: f32 = 1.0;

/// A vehicle that leans further than this has tipped over. It is the cosine of the
/// angle between its top and the way up.
const TIPPED: f32 = 0.5;

/// How quickly a vehicle with its wheels in one line keeps its balance, in shares
/// of the way in a second.
const BALANCE: f32 = 8.0;

/// How quickly a vehicle in the air stops turning over, in shares of its spin in
/// a second.
const AIR_DRAG: f32 = 0.5;

impl Wheeled {
    const KEYS: [ModelKey; key::COUNT] = [
        ModelKey::choice(
            "steering",
            &STEERING,
            "How the vehicle turns. One with `wheels` has to drive to turn. One with `tracks` turns on the spot too.",
        ),
        ModelKey::needed(
            "top_speed_m_s",
            [0.5, rules::vehicles::limits::WHEELED_M_S],
            "The speed at full throttle.",
        ),
        ModelKey::with(
            "boost_speed_m_s",
            0.0,
            [0.0, rules::vehicles::limits::WHEELED_M_S],
            "The speed while the boost key is held. A vehicle with 0 has no boost.",
        ),
        ModelKey::with(
            "reverse_speed_m_s",
            6.0,
            [0.0, rules::vehicles::limits::WHEELED_M_S],
            "The speed backwards.",
        ),
        ModelKey::needed(
            "accel_m_s2",
            [0.1, 100.0],
            "How much faster the vehicle gets each second.",
        ),
        ModelKey::with(
            "brake_m_s2",
            12.0,
            [0.1, 100.0],
            "How much slower the vehicle gets each second when the pilot brakes.",
        ),
        ModelKey::with(
            "coast_m_s2",
            2.0,
            [0.0, 100.0],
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
            "turn_radius_m",
            5.0,
            [0.1, 200.0],
            "How wide the tightest turn of a vehicle with wheels is, from the middle of the circle to the vehicle.",
        ),
        ModelKey::with(
            "turn_response_hz",
            8.0,
            [0.1, 60.0],
            "How quickly the vehicle begins and ends a turn.",
        ),
        ModelKey::with(
            "grip_m_s2",
            9.0,
            [0.1, 100.0],
            "How hard the wheels hold the vehicle against sliding to the side. It also limits how tightly the vehicle turns at a high speed.",
        ),
        ModelKey::with(
            "spring_hz",
            1.8,
            [0.3, 10.0],
            "How many times a second the body would swing up and down on its springs without damping. A large number makes the vehicle stiff.",
        ),
        ModelKey::with(
            "damping",
            0.5,
            [0.0, 4.0],
            "How fast the swinging stops. With 1 the body goes to its height without swinging.",
        ),
        ModelKey::with(
            "travel_m",
            0.25,
            [0.01, 5.0],
            "How far a wheel can move up from its place, and how far down.",
        ),
        ModelKey::with(
            "body_roll",
            0.3,
            [0.0, 1.0],
            "How much the body leans in turns and nods when it speeds up or brakes. With 1 a high and narrow vehicle can fall over.",
        ),
    ];
}

/// A wheel that touches the ground.
#[derive(Clone, Copy)]
struct Grip {
    normal: Vec3,
    /// How a push along the normal turns the body: the lever of the wheel, along
    /// the axes of the body.
    lever: Vec3,
    /// How far the wheel is above its place, in metres.
    up: f32,
    /// The push so far in this tick, in metres per second.
    push: f32,
}

/// How hard it is to turn the body about each of its axes, for one kilogram. The
/// body counts as a box as large as the hull.
fn inertia(vehicle: &VehicleDef) -> Vec3 {
    let (low, high) = vehicle.bounds;
    let half: Vec3 = std::array::from_fn(|axis| (high[axis] - low[axis]) * 0.5);
    let [x, y, z] = half.map(|half| half * half / 3.0);
    [y + z, x + z, x + y].map(|about| fmax(about, 0.01))
}

fn over(v: Vec3, by: Vec3) -> Vec3 {
    std::array::from_fn(|axis| v[axis] / by[axis])
}

impl Wheeled {
    /// The wheels that touch the ground, in the order of the vehicle's list.
    fn grips(craft: &CraftBody, step: &HandlingStep<'_>) -> [Option<Grip>; MAX_WHEELS] {
        let body = &craft.body;
        let travel = step.numbers[key::TRAVEL];
        let middle = body.pos.metres_f32();
        let (top, back) = (body.rot.turn_f32([0.0, 0.0, 1.0]), body.rot.inverse());
        let mut found = [None; MAX_WHEELS];
        for (found, wheel) in found.iter_mut().zip(&step.vehicle.wheels) {
            // The ray goes from the top of the wheel at its highest to the
            // bottom of the wheel at its lowest.
            let half = travel + wheel.radius;
            let place = |up: f32| {
                let at = [wheel.at[0], wheel.at[1], wheel.at[2] + up];
                add(middle, body.rot.turn_f32(at))
            };
            let touch = step.around.ray(place(half), place(-half));
            let Some(touch) = touch.filter(|touch| {
                !touch.inside && touch.fraction < 1.0 && dot(touch.normal, top) > WALL
            }) else {
                continue;
            };
            let ground = half - 2.0 * half * touch.fraction;
            let up = ground + wheel.radius;
            let arm = [wheel.at[0], wheel.at[1], wheel.at[2] + ground];
            *found = Some(Grip {
                normal: touch.normal,
                lever: cross(arm, back.turn_f32(touch.normal)),
                up,
                push: 0.0,
            });
        }
        found
    }

    /// Lets the springs push the body for one tick. Each spring is worked out with
    /// the speed after the tick, so a stiff one never swings further with each
    /// tick.
    fn springs(
        body: &mut RigidState,
        grips: &mut [Option<Grip>; MAX_WHEELS],
        step: &HandlingStep<'_>,
        fall: f32,
        up: Vec3,
    ) {
        let (n, dt) = (step.numbers, step.seconds());
        let rate = 2.0 * std::f32::consts::PI * n[key::SPRING];
        let (stiff, damp) = (rate * rate, 2.0 * n[key::DAMPING] * rate);
        let top = body.rot.turn_f32([0.0, 0.0, 1.0]);
        // The weight of the vehicle presses the springs together by this much.
        let sag = fall * dot(top, up) / stiff;
        let heavy = inertia(step.vehicle);
        for _ in 0..ROUNDS {
            for (grip, wheel) in grips.iter_mut().zip(&step.vehicle.wheels) {
                let Some(grip) = grip else { continue };
                let moves = 1.0 + dot(grip.lever, over(grip.lever, heavy));
                let speed = dot(body.vel, grip.normal) + dot(body.spin, grip.lever);
                let (stiff, damp) = (stiff * wheel.share, damp * wheel.share);
                let both = stiff * dt + damp;
                let give = 1.0 / (dt * both);
                let short = grip.up * dot(top, grip.normal) + sag;
                let mut change = (stiff * short / both - speed - give * grip.push) / (moves + give);
                let past = grip.up - n[key::TRAVEL];
                if past > 0.0 {
                    // The spring is at its end. The wheel does not give way.
                    let out = fmin(past * LET_OUT / dt, LET_OUT_M_S);
                    change = fmax(change, (out - speed) / moves);
                }
                let push = fmax(grip.push + change, 0.0);
                let change = push - grip.push;
                grip.push = push;
                body.vel = add(body.vel, scale(grip.normal, change));
                body.spin = add(body.spin, scale(over(grip.lever, heavy), change));
            }
        }
    }
}

impl HandlingModel for Wheeled {
    fn id(&self) -> &'static str {
        "wheeled"
    }

    fn keys(&self) -> &'static [ModelKey] {
        &Self::KEYS
    }

    fn check(&self, numbers: &[f32]) -> Result<(), (&'static str, String)> {
        crate::boost_is_faster(numbers[key::TOP_SPEED], numbers[key::BOOST_SPEED])
    }

    fn fits(&self, vehicle: &VehicleDef) -> Result<(), (&'static str, String)> {
        let wrong = |says: &str| Err(("wheels", says.to_string()));
        if vehicle.wheels.is_empty() {
            return wrong("the handling model `wheeled` needs a vehicle with wheels");
        }
        if !vehicle.wheels.iter().any(|wheel| wheel.drives) {
            return wrong("the engine drives none of the wheels");
        }
        Ok(())
    }

    fn stats(&self, numbers: &[f32], vehicle: &VehicleDef) -> CraftStats {
        let (accel, brake) = (numbers[key::ACCEL], numbers[key::BRAKE]);
        CraftStats {
            mass_kg: vehicle.record.mass_kg,
            thrust: [accel, brake, 0.0, 0.0, 0.0, 0.0],
            turn: [0.0, numbers[key::TURN] * RADIANS, 0.0],
            pull: [0.0; 2],
            top_speed: numbers[key::TOP_SPEED],
            boost_speed: numbers[key::BOOST_SPEED],
            load: Load::default(),
        }
    }

    fn side_keys_turn(&self) -> bool {
        true
    }

    fn moving(&self, craft: &CraftBody, n: &[f32], vehicle: &VehicleDef) -> Moving {
        let mut moving = Moving::default();
        for (nth, up) in moving.wheels.iter_mut().enumerate() {
            *up = wheel_up(craft, nth) * n[key::TRAVEL];
        }
        if n[key::STEERING] != TRACKS {
            let places = || vehicle.wheels.iter().map(|wheel| wheel.at[0]);
            let long = places().fold(f32::MIN, fmax) - places().fold(f32::MAX, fmin);
            let ahead = craft.body.rot.turn_f32([1.0, 0.0, 0.0]);
            let speed = dot(craft.body.vel, ahead);
            // At a high speed the grip does not allow the tightest circle.
            let circle = fmax(
                n[key::TURN_RADIUS],
                speed * speed / (TURN_GRIP * n[key::GRIP]),
            );
            let steering = f32::from(craft.control.rotate[1]) / FULL_ROTATE;
            let slope = steering * long / circle;
            // It is close enough to the arc tangent for a wheel on the screen.
            moving.steering_deg = slope / (1.0 + 0.28 * slope * slope) / RADIANS;
        }
        moving
    }

    fn rest_height(&self, _numbers: &[f32], vehicle: &VehicleDef) -> Option<f32> {
        let low = |wheel: &WheelDef| wheel.radius - wheel.at[2];
        vehicle.wheels.iter().map(low).reduce(fmax)
    }

    fn step(&self, craft: &mut CraftBody, step: &HandlingStep<'_>) {
        let (n, stats, dt) = (step.numbers, step.stats, step.seconds());
        let wheels = &step.vehicle.wheels;
        let belly = craft.body.rot.turn_f32([0.0, 0.0, -1.0]);
        let (fall, down) = falling(step.gravity, belly);
        let up = scale(down, -1.0);

        craft.body.vel = add(craft.body.vel, scale(step.gravity, dt));
        let mut grips = Self::grips(craft, step);
        let body = &mut craft.body;
        Self::springs(body, &mut grips, step, fall, up);

        let (mut touching, mut driving, mut drivers) = (0.0_f32, 0.0_f32, 0.0_f32);
        let mut normals = [0.0; 3];
        for (grip, wheel) in grips.iter().zip(wheels) {
            let drives = f32::from(u8::from(wheel.drives));
            drivers += drives;
            let Some(grip) = grip else { continue };
            touching += 1.0;
            driving += drives;
            normals = add(normals, grip.normal);
        }
        let hold = touching / fmax(wheels.len() as f32, 1.0);
        let normal = unit(normals).unwrap_or(up);
        let nose = body.rot.turn_f32([1.0, 0.0, 0.0]);
        let ahead = unit(across(nose, normal)).unwrap_or(nose);
        let left = cross(normal, ahead);

        // The speed along the ground. A vehicle that nobody drives stands on its
        // brake, also on a slope.
        let mut throttle = Throttle::read(&craft.control, stats, n[key::REVERSE_SPEED]);
        let speed = dot(body.vel, ahead);
        throttle.brake |= throttle.aim == 0.0 && speed.abs() < PARKED_M_S;
        let pushes = Pushes {
            accel: stats.thrust[0],
            brake: stats.thrust[1],
            coast: n[key::COAST],
            boost: n[key::BOOST_ACCEL],
        };
        let after = throttle.change(speed, &pushes, driving / fmax(drivers, 1.0) * dt);
        let sliding = dot(body.vel, left);
        let held = toward(sliding, 0.0, n[key::GRIP] * hold * dt);
        let change = add(scale(ahead, after - speed), scale(left, held - sliding));
        body.vel = add(body.vel, change);

        // The ground pushes at the bottom of the wheels, which leans the body.
        if touching > 0.0 {
            let low = (wheels.iter())
                .map(|wheel| wheel.at[2] - wheel.radius)
                .sum::<f32>()
                / wheels.len() as f32;
            let along = body.rot.inverse().turn_f32(change);
            let tilt = cross([0.0, 0.0, low], along);
            let tilt = scale(over(tilt, inertia(step.vehicle)), n[key::BODY_ROLL]);
            body.spin = [body.spin[0] + tilt[0], body.spin[1] + tilt[1], body.spin[2]];
        }

        // How the vehicle turns.
        let steering = f32::from(craft.control.rotate[1]) / FULL_ROTATE;
        let quickest = if n[key::STEERING] == TRACKS {
            stats.turn[1]
        } else {
            fmin(stats.turn[1], after.abs() / n[key::TURN_RADIUS])
        };
        let holds = TURN_GRIP * n[key::GRIP] / fmax(after.abs(), 0.1);
        let most = fmin(quickest, holds);
        // Backwards the nose goes the other way with the same wheels.
        let way = if n[key::STEERING] != TRACKS && after < 0.0 {
            -1.0
        } else {
            1.0
        };
        let wanted = steering * way * most;
        let quick = fmin(n[key::TURN_RESPONSE] * dt, 1.0) * hold;
        body.spin[2] += (wanted - body.spin[2]) * quick;

        let [side_by_side, one_behind_the_other] =
            [step.vehicle.in_line[0], step.vehicle.in_line[1]];
        if touching == 0.0 {
            body.spin = scale(body.spin, 1.0 - fmin(AIR_DRAG * dt, 1.0));
        }
        if one_behind_the_other {
            body.spin[0] = 0.0;
        }
        if side_by_side {
            body.spin[1] = 0.0;
        }
        body.rot = body.rot.turned(body.spin.map(f64::from), f64::from(dt));
        if one_behind_the_other || side_by_side {
            // It leans into the turn like a motorcycle.
            let pull = scale(left, after * body.spin[2] * hold);
            let nose = body.rot.turn_f32([1.0, 0.0, 0.0]);
            let top = add(scale(up, fmax(fall, 1.0)), pull);
            let top = if side_by_side { top } else { across(top, nose) };
            if let Some(top) = unit(top) {
                body.rot = lean(body.rot, top, fmin(BALANCE * dt, 1.0));
            }
        }
        if hold < 0.5 || dot(body.rot.turn_f32([0.0, 0.0, 1.0]), up) < TIPPED {
            body.rot = lean(body.rot, up, fmin(RIGHTING * dt, 1.0));
        }

        slide(body, step);
        craft.contact = if touching > 0.0 {
            Contact::Ground
        } else {
            Contact::Free
        };
        // The view draws each wheel where its spring has it.
        for (byte, grip) in craft.model.iter_mut().zip(&grips) {
            let up = grip.map_or(-1.0, |grip| grip.up / n[key::TRAVEL]);
            *byte = (fclamp(up, -1.0, 1.0) * 127.0) as i8 as u8;
        }
    }
}

/// How far the wheel `nth` of a craft with this model is above its place, as a
/// share of `travel_m`. It is -1 for a wheel that hangs in the air.
pub fn wheel_up(craft: &CraftBody, nth: usize) -> f32 {
    (craft.model.get(nth)).map_or(0.0, |byte| f32::from(*byte as i8) / 127.0)
}

/// The travel of the wheels in the numbers of a handling record of this model, in
/// metres.
pub fn wheel_travel(numbers: &[f32]) -> f32 {
    numbers.get(key::TRAVEL).copied().unwrap_or(0.0)
}
