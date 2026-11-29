//! The moving air that loose parts meet. The game gives one wind for the
//! whole body, and gusts vary it from point to point and over time, so cloth
//! in the wind flutters instead of standing out as one stiff piece.
//!
//! The gusts are a field of sine waves carried along by the wind, as eddies
//! drift with the air that holds them, and changing slowly as they go. They
//! scale with the wind's speed, so still air has none.

use glam::Vec3;

/// The gusts' typical speed against the wind's own (the root mean square of
/// each level component).
const GUST_SHARE: f32 = 0.45;
/// The gusts' up and down part against their level parts. Air near the
/// ground moves more along it than up or down.
const GUST_UP: f32 = 0.5;
/// The clock starts over after this many seconds, so that a point carried
/// with the wind stays a small number. The field jumps once when it does.
const CLOCK_WRAP: f32 = 600.0;

/// One wave of the field: its wave numbers (radians per metre), its turn
/// rate (radians a second) and its phase.
type Wave = ([f32; 3], f32, f32);

/// Three waves for each component of the gust. Their wave lengths run from
/// about 0.3 m, the size of a flap, to 1.7 m, the size of a body, and none of
/// them line up with another.
const WAVES: [[Wave; 3]; 3] = [
    [
        ([3.7, 1.9, 2.3], 2.3, 0.0),
        ([-8.9, 5.3, -6.1], 4.1, 1.7),
        ([16.3, -11.9, 9.7], 6.7, 4.1),
    ],
    [
        ([-2.1, 4.3, -1.7], 1.9, 2.9),
        ([6.7, 7.9, 5.3], 3.7, 0.6),
        ([-12.7, 15.1, -10.3], 7.3, 5.3),
    ],
    [
        ([2.9, -3.1, 4.7], 2.9, 1.1),
        ([-7.3, -6.7, 8.1], 4.7, 3.7),
        ([13.9, 10.7, -14.3], 6.1, 0.3),
    ],
];
/// Each wave's height, so that a component made of three has a root mean
/// square of 1.
const WAVE_HEIGHT: f32 = 0.816_496_6;

/// The air that a body's loose parts meet.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Air {
    /// The wind at the body (metres per second, world space).
    wind: Vec3,
    /// Seconds of game time the gusts have run.
    clock: f32,
}

impl Air {
    pub(crate) fn set_wind(&mut self, wind: Vec3) {
        self.wind = wind;
    }

    pub(crate) fn tick(&mut self, seconds: f32) {
        self.clock = (self.clock + seconds) % CLOCK_WRAP;
    }

    /// The air's speed at `point` (metres a second, world space, +Z up).
    pub(crate) fn at(&self, point: Vec3) -> Vec3 {
        let speed = self.wind.length();
        if speed == 0.0 {
            return Vec3::ZERO;
        }
        let drifted = point - self.wind * self.clock;
        let component = |waves: &[Wave; 3]| -> f32 {
            (waves.iter())
                .map(|&(k, turn, phase)| {
                    (Vec3::from(k).dot(drifted) + turn * self.clock + phase).sin()
                })
                .sum::<f32>()
                * WAVE_HEIGHT
        };
        let gust = Vec3::new(
            component(&WAVES[0]),
            component(&WAVES[1]),
            component(&WAVES[2]) * GUST_UP,
        );
        self.wind + gust * (speed * GUST_SHARE)
    }
}
