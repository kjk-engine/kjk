//! The model of vehicles that follow a path, such as trains, the vehicles of a
//! race and ships on a flight that a script starts.
//!
//! The path is a record of its own, and the vehicle's record names it
//! (`VehicleDef::path`). The pilot sets the speed along the path and can move to
//! the side of it. The model puts the vehicle onto its place, so nothing pushes it
//! off the path.
//!
//! The places of the path are in metres of the area in which the vehicle joins it. A path can
//! lead through a doorway into the next area. The vehicle goes on there, because it keeps how
//! its path lies in the area that it is in (`CraftBody::rails`).

use sim_core::math::{Vec3, add, cross, dot, fclamp, fmax, fmax_f64, fmin, scale, sub};
use sim_core::{DetQuat, RigidXform};
use sim_world::craft::{Contact, CraftBody, CraftStats, Load, RigidState};
use vehicle_api::{HandlingModel, HandlingStep, ModelKey, Moving, PathDef, VehicleDef};

use crate::drive::{Pushes, Throttle, falling};
use crate::{FULL_ROTATE, across, unit};

/// Vehicles that follow a path: `model = "rail"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rail;

/// The places of the numbers in [`Rail::KEYS`].
mod key {
    pub const DRIVER: usize = 0;
    pub const TOP_SPEED: usize = 1;
    pub const BOOST_SPEED: usize = 2;
    pub const REVERSE_SPEED: usize = 3;
    pub const ACCEL: usize = 4;
    pub const BRAKE: usize = 5;
    pub const COAST: usize = 6;
    pub const BOOST_ACCEL: usize = 7;
    pub const HEIGHT: usize = 8;
    pub const HALF_WIDTH: usize = 9;
    pub const SIDE_SPEED: usize = 10;
    pub const SIDE_RESPONSE: usize = 11;
    pub const BANK: usize = 12;
    pub const COUNT: usize = 13;
}

/// The words of the key `driver`.
const DRIVER: [&str; 2] = ["pilot", "itself"];
/// The place of `itself` in [`DRIVER`].
const ITSELF: f32 = 1.0;

/// How quickly the vehicle turns the way that the path does, in shares of the way
/// in a second.
const TURNS: f32 = 8.0;

/// How far ahead the path is looked at to see how much it bends, in metres.
const BEND_M: f64 = 1.0;

/// How fast a new vehicle goes to its place on the path at most, in metres per
/// second. A vehicle that is far away from the path appears on it.
const JOINS: f32 = 10.0;

/// A vehicle that is further away from its place than this appears there, in
/// metres.
const FAR: f32 = 30.0;

/// What the model keeps between two ticks, in the first bytes of
/// [`CraftBody::model`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Kept {
    /// Whether the vehicle has found its place on the path.
    there: bool,
    /// How far along the path it is, in metres.
    far: f64,
    /// How far to the left of the path it is, in metres, and how fast that grows.
    aside: f32,
    sliding: f32,
    /// The speed along the path, in metres per second.
    speed: f32,
}

impl Kept {
    fn read(craft: &CraftBody) -> Self {
        let bytes = &craft.model;
        let small = |at: usize| {
            let own = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
            Some(f32::from_le_bytes(own)).filter(|value| value.is_finite())
        };
        let mut far = [0; 8];
        far.copy_from_slice(&bytes[1..9]);
        let far = Some(f64::from_le_bytes(far)).filter(|value| value.is_finite());
        // Numbers from a damaged save or packet put the vehicle back at the
        // nearest place.
        match (bytes[0], far, small(9), small(13), small(17)) {
            (1, Some(far), Some(aside), Some(sliding), Some(speed)) => Self {
                there: true,
                far,
                aside,
                sliding,
                speed,
            },
            _ => Self::default(),
        }
    }

    fn write(self, craft: &mut CraftBody) {
        craft.model[0] = u8::from(self.there);
        craft.model[1..9].copy_from_slice(&self.far.to_le_bytes());
        for (at, value) in [(9, self.aside), (13, self.sliding), (17, self.speed)] {
            craft.model[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
}

/// How far along its path a craft with this model is, in metres.
pub fn along(craft: &CraftBody) -> f64 {
    Kept::read(craft).far
}

/// How far to the left of its path a craft with this model is, in metres.
pub fn aside(craft: &CraftBody) -> f32 {
    Kept::read(craft).aside
}

impl Rail {
    const KEYS: [ModelKey; key::COUNT] = [
        ModelKey::choice(
            "driver",
            &DRIVER,
            "Who sets the speed. It is the `pilot`, or the vehicle goes at its top speed by `itself` like a train.",
        ),
        ModelKey::needed(
            "top_speed_m_s",
            [0.1, rules::vehicles::limits::RAIL_M_S],
            "The speed at full throttle.",
        ),
        ModelKey::with(
            "boost_speed_m_s",
            0.0,
            [0.0, rules::vehicles::limits::RAIL_M_S],
            "The speed while the boost key is held. A vehicle with 0 has no boost.",
        ),
        ModelKey::with(
            "reverse_speed_m_s",
            0.0,
            [0.0, rules::vehicles::limits::RAIL_M_S],
            "The speed backwards.",
        ),
        ModelKey::needed(
            "accel_m_s2",
            [0.1, 500.0],
            "How much faster the vehicle gets each second.",
        ),
        ModelKey::with(
            "brake_m_s2",
            15.0,
            [0.1, 500.0],
            "How much slower the vehicle gets each second when the pilot brakes.",
        ),
        ModelKey::with(
            "coast_m_s2",
            2.0,
            [0.0, 500.0],
            "How much slower the vehicle gets each second when the pilot lets go of the throttle.",
        ),
        ModelKey::with(
            "boost_accel_mul",
            1.5,
            [1.0, 10.0],
            "How many times faster the vehicle speeds up while the boost key is held.",
        ),
        ModelKey::with(
            "height_m",
            0.0,
            [-100.0, 100.0],
            "How high the middle of the vehicle is over the path.",
        ),
        ModelKey::with(
            "half_width_m",
            0.0,
            [0.0, 500.0],
            "How far the vehicle can go to each side of the path. With 0 it stays on it like a train.",
        ),
        ModelKey::with(
            "side_speed_m_s",
            0.0,
            [0.0, 200.0],
            "How fast the vehicle goes to the side.",
        ),
        ModelKey::with(
            "side_response_hz",
            6.0,
            [0.1, 60.0],
            "How quickly the vehicle begins and ends its way to the side.",
        ),
        ModelKey::with(
            "bank",
            0.0,
            [0.0, 1.0],
            "How much the vehicle leans into the curves of the path. With 1 it leans as far as an aircraft would.",
        ),
    ];

    /// Where a vehicle with `kept` belongs, and the directions there: ahead, to
    /// the left and up.
    fn place(
        (path, rails): (&PathDef, RigidXform),
        kept: &Kept,
        up: Vec3,
        height: f32,
    ) -> (Vec3, [Vec3; 3]) {
        let on = path.seen_from(rails, kept.far);
        let left = unit(cross(up, on.ahead)).unwrap_or([0.0, 1.0, 0.0]);
        let top = cross(on.ahead, left);
        let at = add(on.at, add(scale(left, kept.aside), scale(top, height)));
        (at, [on.ahead, left, top])
    }
}

/// Moves `body` to `at`. Its speed is the one that brings it there in this tick.
fn go_to(body: &mut RigidState, at: Vec3, dt: f32) {
    let way = sub(at, body.pos.metres_f32());
    let long = dot(way, way).sqrt();
    if let Some(pos) = body.pos.past(way.map(f64::from)) {
        body.pos = pos;
        body.vel = if long > FAR {
            [0.0; 3]
        } else {
            scale(way, 1.0 / dt)
        };
    } else {
        body.vel = [0.0; 3];
    }
}

impl HandlingModel for Rail {
    fn id(&self) -> &'static str {
        "rail"
    }

    fn keys(&self) -> &'static [ModelKey] {
        &Self::KEYS
    }

    fn check(&self, numbers: &[f32]) -> Result<(), (&'static str, String)> {
        crate::boost_is_faster(numbers[key::TOP_SPEED], numbers[key::BOOST_SPEED])?;
        if numbers[key::HALF_WIDTH] > 0.0 && numbers[key::SIDE_SPEED] == 0.0 {
            return Err((
                "side_speed_m_s",
                "a vehicle that can go to the side needs a speed for it".to_string(),
            ));
        }
        Ok(())
    }

    fn fits(&self, vehicle: &VehicleDef) -> Result<(), (&'static str, String)> {
        if vehicle.record.path.is_none() {
            return Err((
                "path",
                "the handling model `rail` needs a vehicle with a path".to_string(),
            ));
        }
        Ok(())
    }

    fn stats(&self, numbers: &[f32], vehicle: &VehicleDef) -> CraftStats {
        let (accel, brake) = (numbers[key::ACCEL], numbers[key::BRAKE]);
        CraftStats {
            mass_kg: vehicle.record.mass_kg,
            thrust: [accel, brake, 0.0, 0.0, 0.0, 0.0],
            turn: [0.0; 3],
            pull: [0.0; 2],
            top_speed: numbers[key::TOP_SPEED],
            boost_speed: numbers[key::BOOST_SPEED],
            load: Load::default(),
        }
    }

    fn side_keys_turn(&self) -> bool {
        true
    }

    fn moving(&self, craft: &CraftBody, _numbers: &[f32], _vehicle: &VehicleDef) -> Moving {
        Moving {
            along: Some(along(craft)),
            rails: craft.rails.unwrap_or(RigidXform::IDENTITY),
            ..Moving::default()
        }
    }

    fn step(&self, craft: &mut CraftBody, step: &HandlingStep<'_>) {
        let (n, stats, dt) = (step.numbers, step.stats, step.seconds());
        let Some(path) = step.path else {
            return;
        };
        let (fall, down) = falling(step.gravity, [0.0, 0.0, -1.0]);
        let up = scale(down, -1.0);
        let mut kept = Kept::read(craft);
        let new = !kept.there || craft.rails.is_none();
        let rails = craft.rails.filter(|_| !new).unwrap_or(RigidXform::IDENTITY);
        if new {
            craft.rails = Some(rails);
            kept = Kept {
                there: true,
                far: path.nearest(craft.body.pos.metres_f32()),
                ..Kept::default()
            };
        }

        let throttle = if n[key::DRIVER] == ITSELF {
            Throttle {
                aim: stats.top_speed,
                boost: false,
                brake: false,
            }
        } else {
            Throttle::read(&craft.control, stats, n[key::REVERSE_SPEED])
        };
        let pushes = Pushes {
            accel: stats.thrust[0],
            brake: stats.thrust[1],
            coast: n[key::COAST],
            boost: n[key::BOOST_ACCEL],
        };
        kept.speed = throttle.change(kept.speed, &pushes, dt);
        let on = kept.far + f64::from(kept.speed) * f64::from(dt);
        kept.far = path.within(on);
        if !path.closed && on != kept.far {
            // The path ends here.
            kept.speed = 0.0;
        }

        let wide = n[key::HALF_WIDTH];
        let steering = f32::from(craft.control.rotate[1]) / FULL_ROTATE;
        let wanted = steering * n[key::SIDE_SPEED];
        let quick = fmin(n[key::SIDE_RESPONSE] * dt, 1.0);
        kept.sliding += (wanted - kept.sliding) * quick;
        let aside = fclamp(kept.aside + kept.sliding * dt, -wide, wide);
        if aside == wide || aside == -wide {
            kept.sliding = 0.0;
        }
        kept.aside = aside;

        let body = &mut craft.body;
        let (at, [ahead, left, top]) = Self::place((path, rails), &kept, up, n[key::HEIGHT]);
        let way = sub(at, body.pos.metres_f32());
        let long = dot(way, way).sqrt();
        // A vehicle that is not at its place yet goes there. One that is far away
        // from it appears there.
        let most = (kept.speed.abs() + kept.sliding.abs() * 2.0 + JOINS) * dt;
        let near = if long > most && long < FAR && !new {
            add(body.pos.metres_f32(), scale(way, most / long))
        } else {
            at
        };
        go_to(body, near, dt);
        if new {
            // The vehicle appeared on its path. It did not drive there, so it runs over nobody.
            body.vel = [0.0; 3];
        }

        // It looks along the path and a little to the side that it goes to, and it
        // leans into the curve.
        let heading = add(
            scale(ahead, fmax(kept.speed.abs(), 5.0)),
            scale(left, kept.sliding),
        );
        let heading = unit(heading).unwrap_or(ahead);
        let bend = scale(
            sub(path.seen_from(rails, kept.far + BEND_M).ahead, ahead),
            1.0 / BEND_M as f32,
        );
        let pull = dot(bend, left) * kept.speed * kept.speed * n[key::BANK];
        let lifted = add(scale(top, fmax(fall, 1.0)), scale(left, pull));
        let top = unit(across(lifted, heading)).unwrap_or(top);
        let looks = facing(heading, top);
        let share = if new { 1.0 } else { fmin(TURNS * dt, 1.0) };
        body.rot = body.rot.towards(looks, f64::from(share));
        body.spin = [0.0, 0.0, dot(bend, left) * kept.speed];
        kept.write(craft);
        craft.contact = Contact::Free;
    }
}

/// The rotation of a body that looks along `ahead` with its top along `top`. Both
/// have a length of 1 and are at a right angle.
fn facing(ahead: Vec3, top: Vec3) -> DetQuat {
    let left = cross(top, ahead);
    let [x, y, z] = [ahead, left, top].map(|axis| axis.map(f64::from));
    // The largest of the four parts comes first, because the others are divided
    // by it.
    let four = |sum: f64| 2.0 * fmax_f64(1.0 + sum, 0.0).sqrt();
    let parts = if x[0] + y[1] + z[2] > 0.0 {
        let s = four(x[0] + y[1] + z[2]);
        [
            (y[2] - z[1]) / s,
            (z[0] - x[2]) / s,
            (x[1] - y[0]) / s,
            s / 4.0,
        ]
    } else if x[0] > y[1] && x[0] > z[2] {
        let s = four(x[0] - y[1] - z[2]);
        [
            s / 4.0,
            (y[0] + x[1]) / s,
            (z[0] + x[2]) / s,
            (y[2] - z[1]) / s,
        ]
    } else if y[1] > z[2] {
        let s = four(y[1] - x[0] - z[2]);
        [
            (y[0] + x[1]) / s,
            s / 4.0,
            (z[1] + y[2]) / s,
            (z[0] - x[2]) / s,
        ]
    } else {
        let s = four(z[2] - x[0] - y[1]);
        [
            (z[0] + x[2]) / s,
            (z[1] + y[2]) / s,
            s / 4.0,
            (x[1] - y[0]) / s,
        ]
    };
    DetQuat::nearest(parts)
}
