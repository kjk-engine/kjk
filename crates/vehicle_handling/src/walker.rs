//! The model of vehicles that walk on legs.
//!
//! The speed follows the walk. A walker is slowest when a foot comes down and
//! fastest in the middle of a step. The view shows the walk animation at the place
//! that the model says ([`stride`]), so the feet stand still on the ground. A
//! walker that stops finishes its step first.

use sim_core::Medium;
use sim_core::math::{add, dot, fmax, fmin, scale};
use sim_world::craft::{Contact, CraftBody, CraftStats, Load};
use vehicle_api::{HandlingModel, HandlingStep, ModelKey, Moving, VehicleDef, turned};

use crate::drive::{Pushes, Throttle, falling};
use crate::ground::{lean, under};
use crate::slide::slide;
use crate::{FULL_ROTATE, RADIANS, across, unit};

/// Vehicles that walk on legs: `model = "walker"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Walker;

/// The places of the numbers in [`Walker::KEYS`].
mod key {
    pub const HEIGHT: usize = 0;
    pub const STRIDE: usize = 1;
    pub const SWAY: usize = 2;
    pub const TOP_SPEED: usize = 3;
    pub const BOOST_SPEED: usize = 4;
    pub const REVERSE_SPEED: usize = 5;
    pub const ACCEL: usize = 6;
    pub const BRAKE: usize = 7;
    pub const BOOST_ACCEL: usize = 8;
    pub const TURN: usize = 9;
    pub const TURN_RESPONSE: usize = 10;
    pub const TURN_STRIDE: usize = 11;
    pub const FOLLOW: usize = 12;
    pub const CLIMB: usize = 13;
    pub const SPRING: usize = 14;
    pub const COUNT: usize = 15;
}

/// How quickly the body leans, in shares of the way in a second.
const LEAN: f32 = 4.0;

/// How many steps a second a walker makes that nobody drives, until its foot is
/// down.
const LAST_STEPS: f32 = 1.2;

/// A foot that is this far into its step is still down, as a share of the step.
const DOWN: f32 = 0.05;

/// A walker that turns more slowly than this many strides a second stands.
const TURNS: f32 = 0.05;

/// How hard the legs hold the body up at most, in metres per second squared.
const MOST_LIFT: f32 = 60.0;

/// A place in the walk, from 0 to 1. One round is two steps, first with the left
/// foot and then with the right foot. Both feet are on the ground at 0 and at
/// 0.5. It is in the first four bytes of [`CraftBody::model`].
pub fn stride(craft: &CraftBody) -> f32 {
    let [a, b, c, d, ..] = craft.model;
    let stride = f32::from_le_bytes([a, b, c, d]);
    // A number from a damaged save or packet is no place in the walk.
    if (0.0..1.0).contains(&stride) {
        stride
    } else {
        0.0
    }
}

/// How much slower than its mean speed the body is at `stride`, times `sway`.
/// Over a whole step the numbers even out.
fn pace(stride: f32, sway: f32) -> f32 {
    let step = part(stride * 2.0);
    1.0 + sway * (1.0 - 6.0 * step * (1.0 - step))
}

/// `value` without its whole number.
fn part(value: f32) -> f32 {
    value - value.floor()
}

impl Walker {
    const KEYS: [ModelKey; key::COUNT] = [
        ModelKey::needed(
            "height_m",
            [0.2, 60.0],
            "How high the middle of the vehicle is over the ground.",
        ),
        ModelKey::needed(
            "stride_m",
            [0.2, 100.0],
            "How far the walker comes with two steps, one of each foot. The walk animation shows two steps too.",
        ),
        ModelKey::with(
            "sway",
            0.25,
            [0.0, 0.6],
            "How much slower the body is while a foot comes down. With 0 it moves evenly.",
        ),
        ModelKey::needed(
            "top_speed_m_s",
            [0.2, rules::vehicles::limits::WALKER_M_S],
            "The speed at full throttle.",
        ),
        ModelKey::with(
            "boost_speed_m_s",
            0.0,
            [0.0, rules::vehicles::limits::WALKER_M_S],
            "The speed while the boost key is held. A vehicle with 0 has no boost.",
        ),
        ModelKey::with(
            "reverse_speed_m_s",
            2.0,
            [0.0, rules::vehicles::limits::WALKER_M_S],
            "The speed backwards.",
        ),
        ModelKey::needed(
            "accel_m_s2",
            [0.1, 100.0],
            "How much faster the vehicle gets each second.",
        ),
        ModelKey::with(
            "brake_m_s2",
            8.0,
            [0.1, 100.0],
            "How much slower the vehicle gets each second when the pilot brakes or lets go of the throttle.",
        ),
        ModelKey::with(
            "boost_accel_mul",
            1.5,
            [1.0, 10.0],
            "How many times faster the vehicle speeds up while the boost key is held.",
        ),
        ModelKey::needed(
            "turn_deg_s",
            [1.0, 360.0],
            "How far the vehicle turns in a second at most. It turns on the spot too.",
        ),
        ModelKey::with(
            "turn_response_hz",
            4.0,
            [0.1, 60.0],
            "How quickly the vehicle begins and ends a turn.",
        ),
        ModelKey::with(
            "turn_stride_deg",
            60.0,
            [5.0, 360.0],
            "How far the vehicle turns with two steps when it turns on the spot.",
        ),
        ModelKey::with(
            "follow_ground",
            0.2,
            [0.0, 1.0],
            "How much the body leans the way the ground does. With 0 it stays level.",
        ),
        ModelKey::with(
            "climb_deg",
            40.0,
            [5.0, 85.0],
            "The steepest slope that the vehicle walks up. It slides down a steeper one.",
        ),
        ModelKey::with(
            "spring_hz",
            1.5,
            [0.2, 20.0],
            "How stiff the legs are. It is how many times a second the body would swing up and down.",
        ),
    ];
}

impl HandlingModel for Walker {
    fn id(&self) -> &'static str {
        "walker"
    }

    fn keys(&self) -> &'static [ModelKey] {
        &Self::KEYS
    }

    fn check(&self, numbers: &[f32]) -> Result<(), (&'static str, String)> {
        crate::boost_is_faster(numbers[key::TOP_SPEED], numbers[key::BOOST_SPEED])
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

    fn moving(&self, craft: &CraftBody, _numbers: &[f32], _vehicle: &VehicleDef) -> Moving {
        Moving {
            stride: Some(stride(craft)),
            ..Moving::default()
        }
    }

    fn rest_height(&self, numbers: &[f32], _vehicle: &VehicleDef) -> Option<f32> {
        numbers.get(key::HEIGHT).copied()
    }

    fn step(&self, craft: &mut CraftBody, step: &HandlingStep<'_>) {
        let (n, stats, dt) = (step.numbers, step.stats, step.seconds());
        let belly = craft.body.rot.turn_f32([0.0, 0.0, -1.0]);
        let (fall, down) = falling(step.gravity, belly);
        let up = scale(down, -1.0);
        let place = stride(craft);
        let ground = under(craft, step, down, n[key::HEIGHT]);
        // The legs reach a little further down than they are long.
        let ground = ground.filter(|ground| ground.height < n[key::HEIGHT] * 1.25);
        let body = &mut craft.body;

        let steering = f32::from(craft.control.rotate[1]) / FULL_ROTATE;
        let stands = ground.is_some();
        let wanted = if stands {
            steering * stats.turn[1]
        } else {
            0.0
        };
        let quick = fmin(n[key::TURN_RESPONSE] * dt, 1.0);
        body.spin = [0.0, 0.0, body.spin[2] + (wanted - body.spin[2]) * quick];
        body.rot = body.rot.turned(body.spin.map(f64::from), f64::from(dt));

        let normal = ground.as_ref().map_or(up, |ground| ground.normal);
        let share = n[key::FOLLOW];
        let top = add(scale(up, 1.0 - share), scale(normal, share));
        body.rot = lean(body.rot, unit(top).unwrap_or(up), fmin(LEAN * dt, 1.0));
        let Some(ground) = ground else {
            // It falls with the speed that it has.
            body.vel = add(body.vel, scale(step.gravity, dt));
            slide(body, step);
            craft.contact = Contact::Free;
            return;
        };

        let nose = body.rot.turn_f32([1.0, 0.0, 0.0]);
        let ahead = unit(across(nose, normal)).unwrap_or(nose);
        // The mean speed over a whole step. The body's own speed goes up and down
        // around it.
        let mean = dot(body.vel, ahead) * pace(place, n[key::SWAY]);
        let throttle = Throttle::read(&craft.control, stats, n[key::REVERSE_SPEED]);
        let pushes = Pushes {
            accel: stats.thrust[0],
            brake: stats.thrust[1],
            coast: stats.thrust[1],
            boost: n[key::BOOST_ACCEL],
        };
        let mut mean = throttle.change(mean, &pushes, dt);
        let long = n[key::STRIDE];
        let turning = body.spin[2].abs() / (n[key::TURN_STRIDE] * RADIANS);
        let stops = throttle.aim == 0.0 && turning < TURNS;
        let creep = LAST_STEPS * 0.5 * long;
        let mut on_the_spot = turning;
        if stops && mean.abs() <= creep {
            // A walker does not stand with a foot in the air. It ends its step
            // first, and a walker that only turned does so on the spot.
            if part(place * 2.0) < DOWN {
                mean = 0.0;
            } else if mean.abs() < creep * 0.1 {
                (mean, on_the_spot) = (0.0, LAST_STEPS * 0.5);
            } else {
                mean = if mean < 0.0 { -creep } else { creep };
            }
        }
        let ahead_of = mean.abs() / pace(place, n[key::SWAY]) / long;
        let next = place + fmax(ahead_of, on_the_spot) * dt;
        let (foot, next_foot) = ((place * 2.0).floor(), (next * 2.0).floor());
        let place = if stops && next_foot > foot {
            part(next_foot * 0.5)
        } else {
            part(next)
        };
        craft.model[..4].copy_from_slice(&place.to_le_bytes());

        let mut along = scale(ahead, mean / pace(place, n[key::SWAY]));
        let slope = dot(normal, up);
        // The cosine of the steepest slope.
        let steepest = turned([0.0, n[key::CLIMB], 0.0]).turn_f32([0.0, 0.0, 1.0])[2];
        if slope < steepest {
            // The feet find no hold. The vehicle slides down, and the throttle
            // does not bring it up.
            let downhill = unit(across(down, normal)).unwrap_or(down);
            let own = fmax(dot(along, downhill), 0.0);
            let slides = dot(body.vel, downhill) + fall * (1.0 - slope * slope).sqrt() * dt;
            along = scale(downhill, fmax(own, slides));
        }

        // The legs hold the body at its height like a soft spring.
        let rising = dot(body.vel, normal);
        let rate = 2.0 * std::f32::consts::PI * n[key::SPRING];
        let short = (n[key::HEIGHT] - ground.height) * slope;
        let stiff = rate * rate * dt;
        let soft = 1.0 + 2.0 * rate * dt + stiff * dt;
        let push = ((rising + stiff * short) / soft - rising) / dt;
        let rising = rising + fmax(fmin(push, MOST_LIFT), -fall) * dt;
        body.vel = add(along, scale(normal, rising));
        slide(body, step);
        craft.contact = if step.medium == Medium::Air {
            Contact::Ground
        } else {
            Contact::Free
        };
    }
}
