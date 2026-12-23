//! The throttle of vehicles that go along the ground.

use sim_core::math::Vec3;
use sim_world::craft::{ControlFrame, CraftStats, vehicle_buttons};

use crate::{FULL_TRANSLATE, toward};

/// What the pilot asks of the engine, and what the engine can do.
pub(crate) struct Throttle {
    /// The speed that the pilot wants, in metres per second. It is negative
    /// backwards.
    pub aim: f32,
    pub boost: bool,
    pub brake: bool,
}

/// How much faster and slower a vehicle can get in a second.
pub(crate) struct Pushes {
    pub accel: f32,
    pub brake: f32,
    /// When the pilot lets go of the throttle.
    pub coast: f32,
    /// How many times stronger the engine is with the boost.
    pub boost: f32,
}

impl Throttle {
    pub fn read(control: &ControlFrame, stats: &CraftStats, reverse: f32) -> Self {
        let pressed = |button: u16| control.buttons & button != 0;
        let throttle = f32::from(control.translate[0]) / FULL_TRANSLATE;
        let boost = pressed(vehicle_buttons::BOOST) && stats.boost_speed > 0.0 && throttle > 0.0;
        let brake = pressed(vehicle_buttons::BRAKE);
        let most = match (throttle >= 0.0, boost) {
            (true, true) => stats.boost_speed,
            (true, false) => stats.top_speed,
            (false, _) => reverse,
        };
        Self {
            aim: if brake { 0.0 } else { throttle * most },
            boost,
            brake,
        }
    }

    /// `speed` after `seconds` of these pushes.
    pub fn change(&self, speed: f32, pushes: &Pushes, seconds: f32) -> f32 {
        let aim = self.aim;
        let faster = aim * speed >= 0.0 && aim.abs() > speed.abs();
        let push = if self.brake || aim * speed < 0.0 {
            pushes.brake
        } else if faster && self.boost {
            pushes.accel * pushes.boost
        } else if faster {
            pushes.accel
        } else {
            pushes.coast
        };
        toward(speed, aim, push * seconds)
    }
}

/// How hard things fall, in metres per second squared, and the direction that
/// they fall in. Without gravity it is the way that the vehicle's belly looks.
pub(crate) fn falling(gravity: Vec3, belly: Vec3) -> (f32, Vec3) {
    let fall = sim_core::math::dot(gravity, gravity).sqrt();
    (fall, crate::unit(gravity).unwrap_or(belly))
}
