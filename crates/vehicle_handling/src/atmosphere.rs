//! The model of ships that fly in air.
//!
//! Two things hold a ship up. Its wings carry it when it is fast enough, and they
//! also bend its path to where its nose points. Below its stall speed they carry
//! only a part of its weight. Repulsors hold a ship up at any speed, so it can take
//! off and land straight up and down. They do less and less work as the wings take
//! over.
//!
//! A ship without repulsors stalls when it is too slow. It sinks, its nose falls
//! towards the way it moves, and it can be steered again once it is fast enough.

use sim_core::math::{Vec3, add, dot, fclamp, fmax, fmin, scale};
use sim_world::craft::{Contact, CraftBody, CraftStats, Load, vehicle_buttons};
use vehicle_api::motion::slide;
use vehicle_api::{HandlingModel, HandlingStep, ModelKey, VehicleDef};

use crate::ground::{lean, under};
use crate::{FULL_ROTATE, FULL_TRANSLATE, RADIANS, toward, unit};

/// Ships that fly in air: `model = "atmosphere"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Atmosphere;

/// The places of the numbers in [`Atmosphere::KEYS`].
mod key {
    pub const TOP_SPEED: usize = 0;
    pub const BOOST_SPEED: usize = 1;
    pub const REVERSE_SPEED: usize = 2;
    pub const STRAFE_SPEED: usize = 3;
    pub const CLIMB_SPEED: usize = 4;
    pub const STALL_SPEED: usize = 5;
    pub const ACCEL: usize = 6;
    pub const BRAKE: usize = 7;
    pub const COAST: usize = 8;
    pub const STRAFE_ACCEL: usize = 9;
    pub const BOOST_ACCEL: usize = 10;
    pub const REPULSOR: usize = 11;
    pub const MOST_LIFT: usize = 12;
    pub const PITCH: usize = 13;
    pub const YAW: usize = 14;
    pub const ROLL: usize = 15;
    pub const TURN_RESPONSE: usize = 16;
    pub const LEVEL: usize = 17;
    pub const COUNT: usize = 18;
}

/// How much of their lift the wings have downwards, when the ship pushes its nose
/// down.
const DOWN_LIFT: f32 = 0.5;

/// How much of the lift the hull and the fins have to the sides.
const SIDE_LIFT: f32 = 0.5;

/// How quickly the nose of a stalled ship falls towards the way it moves, in
/// turns of one radian per second for each radian.
const NOSE_FALLS_HZ: f32 = 1.5;

/// A slower ship has no wind that could turn its nose, in metres per second.
const WIND_M_S: f32 = 2.0;

/// How much slower a ship gets each second when it slides over the ground with
/// its whole weight and without any throttle, in metres per second squared.
const SCRAPES_M_S2: f32 = 12.0;

/// How quickly a ship that nothing holds up tips over onto its belly when it
/// touches the ground, as a share of the way in a second.
const TIPS_HZ: f32 = 1.5;

const SPEED: [f32; 2] = [0.0, rules::vehicles::limits::AIR_M_S];

impl Atmosphere {
    const KEYS: [ModelKey; key::COUNT] = [
        ModelKey::needed(
            "top_speed_m_s",
            [1.0, rules::vehicles::limits::AIR_M_S],
            "The speed in level flight at full throttle.",
        ),
        ModelKey::with(
            "boost_speed_m_s",
            0.0,
            SPEED,
            "The speed while the boost key is held. A ship with 0 has no boost.",
        ),
        ModelKey::with(
            "reverse_speed_m_s",
            0.0,
            SPEED,
            "The speed backwards. Only a ship with repulsors can fly backwards.",
        ),
        ModelKey::with("strafe_speed_m_s", 0.0, SPEED, "The speed to the sides."),
        ModelKey::with(
            "climb_speed_m_s",
            0.0,
            SPEED,
            "The speed straight up and down with the repulsors.",
        ),
        ModelKey::needed(
            "stall_speed_m_s",
            [1.0, rules::vehicles::limits::AIR_M_S],
            "The speed at which the wings can just carry the ship. With twice this speed they carry four times its weight.",
        ),
        ModelKey::needed(
            "accel_m_s2",
            [0.01, 1_000.0],
            "How much faster the ship gets each second.",
        ),
        ModelKey::needed(
            "brake_m_s2",
            [0.01, 1_000.0],
            "How much slower the ship gets each second when the pilot brakes.",
        ),
        ModelKey::with(
            "coast_m_s2",
            8.0,
            [0.0, 1_000.0],
            "How much slower the air makes the ship each second when the pilot lets go of the throttle.",
        ),
        ModelKey::with(
            "strafe_accel_m_s2",
            0.0,
            [0.0, 1_000.0],
            "How strong the thrusters to the sides, up and down are. They work at any speed.",
        ),
        ModelKey::with(
            "boost_accel_mul",
            2.0,
            [1.0, 10.0],
            "How many times faster the ship speeds up while the boost key is held.",
        ),
        ModelKey::with(
            "repulsor_m_s2",
            0.0,
            [0.0, 1_000.0],
            "How hard the repulsors push the ship up. They have to be stronger than the gravity to hold it. A ship with 0 has none and needs speed to fly.",
        ),
        ModelKey::with(
            "most_lift_g",
            4.0,
            [1.0, 50.0],
            "How many times the weight of the ship its wings carry at most. A small number makes its turns wide at a high speed.",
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
        ModelKey::with(
            "level_hz",
            1.0,
            [0.0, 20.0],
            "How quickly the wings become level again when the pilot does not roll. A ship with 0 stays as it is.",
        ),
    ];
}

impl HandlingModel for Atmosphere {
    fn id(&self) -> &'static str {
        "atmosphere"
    }

    fn flies(&self) -> bool {
        true
    }

    fn keys(&self) -> &'static [ModelKey] {
        &Self::KEYS
    }

    fn check(&self, numbers: &[f32]) -> Result<(), (&'static str, String)> {
        let top = numbers[key::TOP_SPEED];
        crate::boost_is_faster(top, numbers[key::BOOST_SPEED])?;
        if numbers[key::REPULSOR] > 0.0 {
            return Ok(());
        }
        for (name, at) in [
            ("reverse_speed_m_s", key::REVERSE_SPEED),
            ("climb_speed_m_s", key::CLIMB_SPEED),
        ] {
            if numbers[at] > 0.0 {
                return Err((
                    name,
                    format!(
                        "it is {}, but a ship without `repulsor_m_s2` needs speed to fly",
                        numbers[at]
                    ),
                ));
            }
        }
        if numbers[key::STALL_SPEED] >= top {
            return Err((
                "stall_speed_m_s",
                format!("it is not slower than the top speed of {top}, so the ship never flies"),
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
                numbers[key::REPULSOR],
                side,
            ],
            turn: [
                numbers[key::PITCH] * RADIANS,
                numbers[key::YAW] * RADIANS,
                numbers[key::ROLL] * RADIANS,
            ],
            pull: [0.0; 2],
            top_speed: numbers[key::TOP_SPEED],
            boost_speed: numbers[key::BOOST_SPEED],
            load: Load::default(),
        }
    }

    fn step(&self, craft: &mut CraftBody, step: &HandlingStep<'_>) {
        let (n, stats, dt) = (step.numbers, step.stats, step.seconds());
        let control = craft.control;
        let pressed = |button: u16| control.buttons & button != 0;
        let fall = dot(step.gravity, step.gravity).sqrt();
        let up = unit(step.gravity).map_or([0.0, 0.0, 1.0], |down| scale(down, -1.0));
        let [forward, back, port, starboard, repulsor, sink] = stats.thrust;

        // How much of the weight the wings can carry, and how much of the rest
        // the repulsors hold.
        let wind = craft.body.rot.inverse().turn_f32(craft.body.vel);
        let flow = fmax(wind[0], 0.0) / n[key::STALL_SPEED];
        let wings = flow * flow;
        let idle = 1.0 - fmin(wings, 1.0);
        let strong = if fall > 0.0 {
            fmin(repulsor / fall, 1.0)
        } else {
            1.0
        };
        let steers = fmax(fmin(wings, 1.0), strong);
        // The ground right below a ship that nothing holds up. The nose or a wing
        // can touch it long before the belly does.
        let down = scale(up, -1.0);
        let below = if steers < 1.0 {
            let middle = craft.body.pos.metres_f32();
            let far = add(middle, scale(down, step.vehicle.reach));
            (step.around.ray(middle, far)).filter(|touch| !touch.inside)
        } else {
            None
        };

        // The turn. A ship that is too slow to be steered turns its nose into the
        // wind. The axes are those of the ship, as in the model `space`.
        let stick = control.rotate.map(|v| f32::from(v) / FULL_ROTATE);
        let [pitch, yaw, roll] = stats.turn;
        let [pulls_up, pulls_left] = crate::pulls(&control, stats);
        let body = &mut craft.body;
        let level = if stick[2] == 0.0 && roll > 0.0 {
            let top = body.rot.inverse().turn_f32(up);
            fclamp(-top[1] * n[key::LEVEL], -roll, roll)
        } else {
            0.0
        };
        let speed = dot(wind, wind).sqrt();
        let falls = if speed > WIND_M_S && below.is_none() {
            (1.0 - steers) * NOSE_FALLS_HZ / speed
        } else {
            0.0
        };
        let wanted = [
            (stick[2] * roll + level) * steers,
            -fclamp(stick[0] * pitch + pulls_up, -pitch, pitch) * steers - wind[2] * falls,
            fclamp(stick[1] * yaw + pulls_left, -yaw, yaw) * steers + wind[1] * falls,
        ];
        let quick = fmin(n[key::TURN_RESPONSE] * dt, 1.0);
        body.spin =
            std::array::from_fn(|axis| body.spin[axis] + (wanted[axis] - body.spin[axis]) * quick);
        body.rot = body.rot.turned(body.spin.map(f64::from), f64::from(dt));

        // The weight that nothing holds makes the ship faster or slower.
        let held = idle * strong;
        let vel = add(body.vel, scale(step.gravity, (1.0 - held) * dt));
        let back_turn = body.rot.inverse();
        let mut own = back_turn.turn_f32(vel);

        // The wings, the repulsors and the small thrusters bend the path.
        let [throttle, right, rise] = control.translate.map(|v| f32::from(v) / FULL_TRANSLATE);
        let climb = back_turn.turn_f32(scale(up, rise * n[key::CLIMB_SPEED]));
        let aside = -right * n[key::STRAFE_SPEED];
        let lift = fmin(wings, n[key::MOST_LIFT]) * fall;
        let spare = fmax(repulsor - fall, 0.0) * idle;
        let sinks = if repulsor > 0.0 { fall * idle } else { 0.0 };
        let bent = [
            fclamp(
                climb[1] + aside - own[1],
                -(lift * SIDE_LIFT + starboard) * dt,
                (lift * SIDE_LIFT + port) * dt,
            ),
            fclamp(
                climb[2] - own[2],
                -(lift * DOWN_LIFT + sink + sinks) * dt,
                (lift + port + spare) * dt,
            ),
        ];
        let before = dot(own, own);
        (own[1], own[2]) = (own[1] + bent[0], own[2] + bent[1]);
        // The lift is at a right angle to the way, so it costs no speed. What the
        // sideways speed loses goes into the speed ahead.
        let ahead = before - own[1] * own[1] - own[2] * own[2];
        if own[0] > 0.0 && wings >= 1.0 && ahead > 0.0 {
            own[0] = ahead.sqrt();
        }

        // The engine and the air.
        let boost = pressed(vehicle_buttons::BOOST) && stats.boost_speed > 0.0;
        let throttle = if boost { 1.0 } else { throttle };
        let top = if boost {
            stats.boost_speed
        } else {
            stats.top_speed
        };
        let brake = pressed(vehicle_buttons::BRAKE);
        let aim = match (brake, throttle >= 0.0) {
            (true, _) => 0.0,
            (_, true) => throttle * top,
            (_, false) => throttle * n[key::REVERSE_SPEED],
        };
        // The air slows down a ship that is faster than its top speed. That does not depend on what
        // its parts and mods make of the top speed, so a ship without any glides on.
        let thicker = fmax(own[0] / fmax(stats.top_speed, n[key::TOP_SPEED]), 1.0);
        let push = if aim > own[0] {
            if boost {
                forward * n[key::BOOST_ACCEL]
            } else {
                forward
            }
        } else if brake || throttle < 0.0 {
            back
        } else {
            n[key::COAST] * thicker * thicker
        };
        own[0] = toward(own[0], aim, push * dt);
        let speed = dot(own, own).sqrt();
        if speed > SPEED[1] {
            own = scale(own, SPEED[1] / speed);
        }
        body.vel = body.rot.turn_f32(own);
        let arrives = body.vel;
        slide(body, step);

        // What the ground does. It carries the weight that neither the wings nor
        // the repulsors hold.
        let belly = fmax(-step.vehicle.bounds.0[2], 0.1);
        let ground = under(craft, step, down, belly)
            .filter(|ground| ground.carries(craft, step, (down, belly)));
        let stands = ground.is_some();
        if stands && throttle <= 0.0 && rise <= 0.0 {
            scrape(craft, up, SCRAPES_M_S2 * idle * dt);
        }
        if let Some(below) = below {
            let part = fmin((1.0 - steers) * TIPS_HZ * dt, 1.0);
            craft.body.rot = lean(craft.body.rot, below.normal, part);
        }
        craft.contact = ground.map_or(Contact::Free, |ground| {
            ground.contact((craft, arrives), step, down)
        });
    }
}

/// Takes `by` metres per second from the speed of a ship that slides over the
/// ground.
fn scrape(craft: &mut CraftBody, up: Vec3, by: f32) {
    let rises = scale(up, dot(craft.body.vel, up));
    let along = crate::across(craft.body.vel, up);
    let speed = dot(along, along).sqrt();
    if speed > 0.0 {
        let left = fmax(speed - by, 0.0) / speed;
        craft.body.vel = add(scale(along, left), rises);
    }
}
