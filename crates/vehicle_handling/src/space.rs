//! The model of ships in a vacuum.
//!
//! A ship can push itself along six directions and turn about three axes. The
//! flight assist decides which of these thrusts are used. With the assist
//! `velocity` the pilot sets a speed, and the ship stops every drift by itself.
//! With `rate` the ship keeps its velocity until the pilot changes it. With
//! `off` it also keeps turning. With `cruise` it flies where its nose points at
//! once, as in an arcade game. With `hover` it stays level and keeps a height over the
//! ground or over the deck of another craft. A ship with any other assist does the same
//! while its landing gear is out.
//!
//! A sixth way to fly is by order. The executor in `vehicle_ai` then writes the controls,
//! and the assist of the record carries them out as if they came from a stick
//! (`sim_world::craft::Helm`). So `helm` is no word of the field `assist`.

use sim_core::math::{Vec3, add, cross, dot, fclamp, fmax, fmin, scale, sub};
use sim_world::craft::{Contact, CraftBody, CraftStats, Load, vehicle_buttons};
use vehicle_api::{HandlingModel, HandlingStep, ModelKey, VehicleDef};

use crate::ground::{Under, lean, under};
use crate::slide::slide;
use crate::{FULL_ROTATE, FULL_TRANSLATE, RADIANS, across, pulls, toward, unit};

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
    pub const HOVER_HEIGHT: usize = 14;
    pub const COUNT: usize = 15;
}

/// The words of the field `assist`.
const ASSISTS: [&str; 5] = ["velocity", "cruise", "rate", "off", "hover"];

/// How quickly a ship that hovers gets back to its height, as a share of the way in a
/// second.
const RISES_HZ: f32 = 1.5;

/// How quickly it becomes as level as the ground, as a share of the way in a second.
const LEVELS_HZ: f32 = 2.0;

/// How fast it comes down to land, in metres per second.
const LANDS_M_S: f32 = 2.0;

/// How far around the hull there has to be nothing before a ship that does not hover
/// leaves out the search for the ground, in metres.
const NEAR_GROUND_M: f32 = 1.0;

/// The words of the field `assist_off`.
const WITHOUT: [&str; 2] = ["rate", "off"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Assist {
    Velocity,
    Cruise,
    Rate,
    Off,
    Hover,
}

impl Assist {
    /// The assist that flies the ship now. The pilot switches it off for as long
    /// as the key is held.
    fn of(numbers: &[f32], held_off: bool, gear_out: bool) -> Self {
        if gear_out && !held_off && numbers[key::HOVER_HEIGHT] > 0.0 {
            return Self::Hover;
        }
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
            3 => Self::Off,
            _ => Self::Hover,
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
            "What the flight computer does. `velocity` keeps the speed of the throttle and stops every drift. `cruise` flies along the nose at once. `rate` only stops the turning. `off` does nothing. `hover` keeps the ship level and at the height `hover_height_m`.",
        ),
        ModelKey::choice(
            "assist_off",
            &WITHOUT,
            "What is left of the flight computer while the pilot holds the key that switches it off.",
        ),
        ModelKey::with(
            "hover_height_m",
            0.0,
            [0.0, 100.0],
            "How high the middle of the ship floats over the ground or over a deck while its landing gear is out. A ship with 0 has no landing gear.",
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
        if numbers[key::HOVER_HEIGHT] == 0.0 && Assist::of(numbers, false, false) == Assist::Hover {
            return Err((
                "hover_height_m",
                "the assist `hover` needs a height over the ground".into(),
            ));
        }
        if numbers[key::HOVER_HEIGHT] > 0.0 && numbers[key::STRAFE_SPEED] == 0.0 {
            return Err((
                "strafe_speed_m_s",
                "a ship with `hover_height_m` needs it to rise and to come down".into(),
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
        let assist = Assist::of(
            n,
            pressed(vehicle_buttons::ASSIST_OFF),
            pressed(vehicle_buttons::LANDING_GEAR),
        );
        // Without gravity, down is where the belly of the ship looks.
        let down = unit(step.gravity).unwrap_or_else(|| craft.body.rot.turn_f32([0.0, 0.0, -1.0]));
        let ground = match assist {
            Assist::Hover => under(craft, step, down, n[key::HOVER_HEIGHT]),
            _ => None,
        };
        let deck = ground.as_ref().map_or([0.0; 3], |ground| {
            ground.moves(step, craft.body.pos.metres_f32(), down)
        });
        let [pulls_up, pulls_left] = pulls(&control, stats);
        let stood = craft.contact != Contact::Free;
        let body = &mut craft.body;

        // The turn. X points forward, so a positive roll lowers the right wing.
        // Y points to the left, so the nose goes up when the spin about it is
        // negative.
        let stick = control.rotate.map(|v| f32::from(v) / FULL_ROTATE);
        let [pitch, yaw, roll] = stats.turn;
        let most = [roll, pitch, yaw];
        // Over the ground the flight computer keeps the ship level.
        let stick = match ground {
            Some(_) => [0.0, stick[1], 0.0],
            None => stick,
        };
        let wanted = [
            stick[2] * roll,
            -fclamp(stick[0] * pitch + pulls_up, -pitch, pitch),
            fclamp(stick[1] * yaw + pulls_left, -yaw, yaw),
        ];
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
        if let Some(ground) = &ground {
            body.rot = lean(body.rot, ground.normal, fmin(LEVELS_HZ * dt, 1.0));
        }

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
            Assist::Velocity | Assist::Cruise | Assist::Hover => {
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
                let goal = match &ground {
                    Some(ground) => {
                        let lands = stood && !control.takes_off();
                        let over = hovers(goal, body.rot.turn_f32([1.0, 0.0, 0.0]), ground);
                        let rise = match up {
                            _ if lands => 0.0,
                            up if up > 0.0 => up * side,
                            up if up < 0.0 => up * fmin(side, LANDS_M_S),
                            _ => {
                                let missing = n[key::HOVER_HEIGHT] - ground.height;
                                fclamp(missing * RISES_HZ, -side, side)
                            }
                        };
                        let over = add(over, scale(ground.normal, rise));
                        body.rot.inverse().turn_f32(add(over, deck))
                    }
                    None => goal,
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
        // A ship over a deck is as fast as the deck, and as much faster as it can be.
        let limit = fmax(top + dot(deck, deck).sqrt(), before - back * dt);
        if after > limit && after > 0.0 {
            own = scale(own, limit / after);
        }
        body.vel = add(body.rot.turn_f32(own), scale(step.gravity, dt));
        let arrives = body.vel;
        slide(body, step);
        craft.contact = touches(craft, step, (down, arrives), assist == Assist::Hover);
    }
}

/// The velocity `goal`, which is along the axes of the ship, along the ground instead. `nose`
/// is where the ship points. The answer is along the axes of the cell and has no part up or
/// down.
fn hovers(goal: Vec3, nose: Vec3, ground: &Under) -> Vec3 {
    let ahead = unit(across(nose, ground.normal)).unwrap_or(nose);
    let left = cross(ground.normal, ahead);
    add(scale(ahead, goal[0]), scale(left, goal[1]))
}

/// What the ship stands on after its step. It came there with the velocity `arrives`. In
/// free space only a ship with its landing gear out looks for that.
fn touches(
    craft: &CraftBody,
    step: &HandlingStep<'_>,
    (down, arrives): (Vec3, Vec3),
    gear_out: bool,
) -> Contact {
    if !gear_out && step.gravity == [0.0; 3] {
        return Contact::Free;
    }
    let room = step.vehicle.reach + NEAR_GROUND_M;
    if step.around.is_clear(craft.body.pos.metres_f32(), room) {
        return Contact::Free;
    }
    let belly = fmax(-step.vehicle.bounds.0[2], 0.1);
    under(craft, step, down, belly).map_or(Contact::Free, |ground| {
        ground.contact((craft, arrives), step, (down, belly))
    })
}
