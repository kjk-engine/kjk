//! The model of ships in a vacuum.
//!
//! A ship can push itself along six directions and turn about three axes. The
//! flight assist decides which of these thrusts are used. With the assist
//! `velocity` the pilot sets a speed, and the ship stops every drift by itself.
//! With `rate` the ship keeps its velocity until the pilot changes it. With
//! `off` it also keeps turning. With `cruise` it flies where its nose points at
//! once, as in an arcade game.

use sim_core::math::{Vec3, add, dot, fclamp, fmax, scale, sub};
use sim_world::craft::{Contact, CraftBody, CraftStats, vehicle_buttons};
use vehicle_api::{HandlingModel, HandlingStep, ModelKey, VehicleDef};

use crate::slide::slide;
use crate::{FULL_ROTATE, FULL_TRANSLATE, RADIANS, toward};

/// Ships in a vacuum: `model = "space"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Space;

/// The places of the numbers in [`Space::KEYS`].
mod key {
    pub const TOP_SPEED: usize = 0;
    pub const BOOST_SPEED: usize = 1;
    pub const REVERSE_SPEED: usize = 2;
    pub const STRAFE_SPEED: usize = 3;
    pub const ACCEL: usize = 4;
    pub const BRAKE: usize = 5;
    pub const STRAFE_ACCEL: usize = 6;
    pub const BOOST_ACCEL: usize = 7;
    pub const PITCH: usize = 8;
    pub const YAW: usize = 9;
    pub const ROLL: usize = 10;
    pub const TURN_RESPONSE: usize = 11;
    pub const ASSIST: usize = 12;
    pub const ASSIST_OFF: usize = 13;
    pub const COUNT: usize = 14;
}

/// The words of the field `assist`.
const ASSISTS: [&str; 4] = ["velocity", "cruise", "rate", "off"];

/// The words of the field `assist_off`.
const WITHOUT: [&str; 2] = ["rate", "off"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Assist {
    Velocity,
    Cruise,
    Rate,
    Off,
}

impl Assist {
    /// The assist that flies the ship now. The pilot switches it off for as long
    /// as the key is held.
    fn of(numbers: &[f32], held_off: bool) -> Self {
        if held_off {
            return if numbers[key::ASSIST_OFF] == 0.0 {
                Self::Rate
            } else {
                Self::Off
            };
        }
        match numbers[key::ASSIST] as u8 {
            0 => Self::Velocity,
            1 => Self::Cruise,
            2 => Self::Rate,
            _ => Self::Off,
        }
    }
}

const SPEED: [f32; 2] = [0.0, rules::vehicles::limits::SPACE_M_S];

impl Space {
    const KEYS: [ModelKey; key::COUNT] = [
        ModelKey::needed(
            "top_speed_m_s",
            [1.0, rules::vehicles::limits::SPACE_M_S],
            "The speed at full throttle.",
        ),
        ModelKey::with(
            "boost_speed_m_s",
            0.0,
            SPEED,
            "The speed while the boost key is held. A ship with 0 has no boost.",
        ),
        ModelKey::with("reverse_speed_m_s", 0.0, SPEED, "The speed backwards."),
        ModelKey::with(
            "strafe_speed_m_s",
            0.0,
            SPEED,
            "The speed to the sides, up and down.",
        ),
        ModelKey::needed(
            "accel_m_s2",
            [0.01, 1_000.0],
            "How much faster the ship gets each second.",
        ),
        ModelKey::needed(
            "brake_m_s2",
            [0.01, 1_000.0],
            "How much slower the ship gets each second.",
        ),
        ModelKey::with(
            "strafe_accel_m_s2",
            10.0,
            [0.0, 1_000.0],
            "How strong the thrusters to the sides, up and down are. They also stop the drift in a turn.",
        ),
        ModelKey::with(
            "boost_accel_mul",
            2.0,
            [1.0, 10.0],
            "How many times faster the ship speeds up while the boost key is held.",
        ),
        ModelKey::needed(
            "pitch_deg_s",
            [0.1, 720.0],
            "How far the nose goes up or down in a second at most.",
        ),
        ModelKey::needed(
            "yaw_deg_s",
            [0.1, 720.0],
            "How far the nose goes to the side in a second at most.",
        ),
        ModelKey::needed(
            "roll_deg_s",
            [0.1, 720.0],
            "How far the ship rolls in a second at most.",
        ),
        ModelKey::with(
            "turn_response_hz",
            4.0,
            [0.05, 60.0],
            "How quickly the ship begins and ends a turn. A heavy ship has a small number.",
        ),
        ModelKey::choice(
            "assist",
            &ASSISTS,
            "What the flight computer does. `velocity` keeps the speed of the throttle and stops every drift. `cruise` flies along the nose at once. `rate` only stops the turning. `off` does nothing.",
        ),
        ModelKey::choice(
            "assist_off",
            &WITHOUT,
            "What is left of the flight computer while the pilot holds the key that switches it off.",
        ),
    ];
}

impl HandlingModel for Space {
    fn id(&self) -> &'static str {
        "space"
    }

    fn flies(&self) -> bool {
        true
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
        let side = numbers[key::STRAFE_ACCEL];
        CraftStats {
            mass_kg: vehicle.record.mass_kg,
            thrust: [
                numbers[key::ACCEL],
                numbers[key::BRAKE],
                side,
                side,
                side,
                side,
            ],
            turn: [
                numbers[key::PITCH] * RADIANS,
                numbers[key::YAW] * RADIANS,
                numbers[key::ROLL] * RADIANS,
            ],
            top_speed: numbers[key::TOP_SPEED],
            boost_speed: numbers[key::BOOST_SPEED],
        }
    }

    fn step(&self, craft: &mut CraftBody, step: &HandlingStep<'_>) {
        let (n, stats, dt) = (step.numbers, step.stats, step.seconds());
        let control = craft.control;
        let pressed = |button: u16| control.buttons & button != 0;
        let assist = Assist::of(n, pressed(vehicle_buttons::ASSIST_OFF));
        let body = &mut craft.body;

        // The turn. X points forward, so a positive roll lowers the right wing.
        // Y points to the left, so the nose goes up when the spin about it is
        // negative.
        let stick = control.rotate.map(|v| f32::from(v) / FULL_ROTATE);
        let [pitch, yaw, roll] = stats.turn;
        let most = [roll, pitch, yaw];
        let wanted = [stick[2] * roll, -stick[0] * pitch, stick[1] * yaw];
        body.spin = std::array::from_fn(|axis| {
            let quick = most[axis] * n[key::TURN_RESPONSE] * dt;
            if assist == Assist::Off {
                let push = if most[axis] > 0.0 {
                    wanted[axis] / most[axis] * quick
                } else {
                    0.0
                };
                fclamp(body.spin[axis] + push, -most[axis], most[axis])
            } else {
                toward(body.spin[axis], wanted[axis], quick)
            }
        });
        body.rot = body.rot.turned(body.spin.map(f64::from), f64::from(dt));

        // The thrust, along the ship's own axes.
        let boost = pressed(vehicle_buttons::BOOST) && stats.boost_speed > 0.0;
        let top = if boost {
            stats.boost_speed
        } else {
            stats.top_speed
        };
        let [ahead, right, up] = control.translate.map(|v| f32::from(v) / FULL_TRANSLATE);
        let ahead = if boost { 1.0 } else { ahead };
        let [forward, back, port, starboard, rise, sink] = stats.thrust;
        let forward = if boost {
            forward * n[key::BOOST_ACCEL]
        } else {
            forward
        };
        let own = body.rot.inverse().turn_f32(body.vel);
        let before = dot(body.vel, body.vel).sqrt();
        let push: Vec3 = match assist {
            Assist::Velocity | Assist::Cruise => {
                let along = ahead
                    * if ahead >= 0.0 {
                        top
                    } else {
                        n[key::REVERSE_SPEED]
                    };
                let side = n[key::STRAFE_SPEED];
                let goal = [along, -right * side, up * side];
                let goal = if pressed(vehicle_buttons::BRAKE) {
                    [0.0; 3]
                } else {
                    goal
                };
                let missing = sub(goal, own);
                std::array::from_fn(|axis| {
                    let (plus, minus) = [(forward, back), (port, starboard), (rise, sink)][axis];
                    fclamp(missing[axis], -minus * dt, plus * dt)
                })
            }
            Assist::Rate | Assist::Off => {
                let stop = pressed(vehicle_buttons::BRAKE);
                let axis = |stick: f32, own: f32, plus: f32, minus: f32| {
                    if stop {
                        return fclamp(-own, -minus * dt, plus * dt);
                    }
                    stick * if stick >= 0.0 { plus } else { minus } * dt
                };
                [
                    axis(ahead, own[0], forward, back),
                    axis(-right, own[1], port, starboard),
                    axis(up, own[2], rise, sink),
                ]
            }
        };
        let mut own = add(own, push);
        if assist == Assist::Cruise {
            // The ship flies where its nose points, at the speed that it has.
            let speed = dot(own, own).sqrt();
            own = [if own[0] < 0.0 { -speed } else { speed }, 0.0, 0.0];
        }
        // Nothing makes the ship faster than its limit. A ship that is faster
        // already, because it stopped its boost, slows down and is not cut off.
        let after = dot(own, own).sqrt();
        let limit = fmax(top, before - back * dt);
        if after > limit && after > 0.0 {
            own = scale(own, limit / after);
        }
        body.vel = add(body.rot.turn_f32(own), scale(step.gravity, dt));
        slide(body, step);
        craft.contact = Contact::Free;
    }
}
