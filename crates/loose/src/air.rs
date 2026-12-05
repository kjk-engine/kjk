//! The moving air that loose parts meet. The game gives one wind for the
//! whole body, and gusts vary it from point to point and over time, so cloth
//! in the wind flutters instead of standing out as one stiff piece.
//!
//! The gusts are a field of sine waves carried along by the wind, as eddies
//! drift with the air that holds them, and changing slowly as they go. They
//! scale with the air's speed at each point, so still air has none.
//!
//! The game also gives short puffs of air near the body: the blast of a
//! Force power or a grenade, the swirl of Force Whirlwind and the air a
//! lightsaber's blade drags along ([`Puff`]).

use glam::Vec3;
use ragdoll::closest_on_segment;

/// The gusts' typical speed against the wind's own (the root mean square of
/// each level component).
const GUST_SHARE: f32 = 0.45;
/// The gusts' up and down part against their level parts. Air near the
/// ground moves more along it than up or down.
const GUST_UP: f32 = 0.5;
/// The clock and the drift start over after this many seconds, so that the
/// field's phases stay small numbers. The field jumps once when they do.
const CLOCK_WRAP: f32 = 600.0;

/// One wave of the field: its wave numbers (radians per metre), its turn
/// rate (radians a second) and its phase.
type Wave = ([f32; 3], f32, f32);

/// Three waves for each component of the gust. Their wave lengths run from
/// 0.28 m, the size of a flap, to 1.32 m, most of a body's height, and none
/// of them line up with another.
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

/// How fast a blast's front moves out from its centre (metres a second).
/// Cloth farther away meets the blast later. The sim throws a pushed foe
/// at the cast, so the front must reach it within a few frames, or the
/// foe flies off with its robe before the air arrives.
const FRONT_SPEED: f32 = 60.0;
/// How long the air behind a blast's front takes to fall to a third
/// (seconds).
const BLAST_FADE: f32 = 0.35;
/// The air a swirl lifts, against its speed around.
const SWIRL_LIFT: f32 = 0.4;
/// The share of a blade's own speed that the air next to it takes.
const BLADE_DRAG: f32 = 0.25;

/// A short movement of air near a body (world space, metres and metres a
/// second).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Puff {
    /// Air blown out from `centre`, or drawn in toward it when `speed` is
    /// below 0, inside the cone of the ways whose dot with `way` is at
    /// least `front` (−1 for every way). It is strongest at the centre and
    /// fades to nothing at `reach`. Its front leaves the centre `age`
    /// seconds before now.
    Blast {
        centre: Vec3,
        way: Vec3,
        front: f32,
        speed: f32,
        reach: f32,
        age: f32,
    },
    /// Air turning around the upright line through `centre`, at `speed`
    /// near it and rising, fading to nothing at `reach` from the line.
    Swirl {
        centre: Vec3,
        speed: f32,
        reach: f32,
    },
    /// The air dragged along by a blade from `ends[0]` to `ends[1]`, whose
    /// ends move at `speeds`, within `reach` of it.
    Blade {
        ends: [Vec3; 2],
        speeds: [Vec3; 2],
        reach: f32,
    },
}

impl Puff {
    /// The puff's air at `point`.
    fn at(&self, point: Vec3) -> Vec3 {
        match *self {
            Puff::Blast {
                centre,
                way,
                front,
                speed,
                reach,
                age,
            } => {
                let out = point - centre;
                let distance = out.length();
                let behind = age - distance / FRONT_SPEED;
                let Some(out) = out.try_normalize() else {
                    return Vec3::ZERO;
                };
                if distance >= reach || behind < 0.0 || out.dot(way) < front {
                    return Vec3::ZERO;
                }
                out * (speed * fade(distance / reach) * (-behind / BLAST_FADE).exp())
            }
            Puff::Swirl {
                centre,
                speed,
                reach,
            } => {
                let out = (point - centre).truncate();
                let distance = out.length();
                if distance >= reach {
                    return Vec3::ZERO;
                }
                let around = Vec3::new(-out.y, out.x, 0.0).normalize_or_zero();
                (around + Vec3::Z * SWIRL_LIFT) * (speed * fade(distance / reach))
            }
            Puff::Blade {
                ends,
                speeds,
                reach,
            } => {
                let near = closest_on_segment(point, ends[0], ends[1]);
                let distance = point.distance(near);
                if distance >= reach {
                    return Vec3::ZERO;
                }
                let length = ends[0].distance(ends[1]);
                let share = if length > 0.0 {
                    near.distance(ends[0]) / length
                } else {
                    0.0
                };
                speeds[0].lerp(speeds[1], share) * (BLADE_DRAG * fade(distance / reach))
            }
        }
    }
}

/// 1 at 0, falling smoothly to 0 at 1.
fn fade(x: f32) -> f32 {
    let left = 1.0 - x * x;
    left * left
}

/// Where the gusts' field is in its run. A body's solvers each step their
/// own copy, and the game gives them all the body's at the start of each
/// frame (`Cloth::set_gusts`), so that they meet the same gusts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gusts {
    /// Seconds of game time the field has run.
    clock: f32,
    /// How far the wind has carried the field (metres, world space). It
    /// adds up the wind of each step, so a change of the wind changes only
    /// how the field moves from then on.
    drift: Vec3,
}

impl Gusts {
    /// The field `seconds` later, carried by `wind` meanwhile.
    pub fn advance(&mut self, wind: Vec3, seconds: f32) {
        self.clock += seconds;
        self.drift += wind * seconds;
        if self.clock >= CLOCK_WRAP {
            *self = Gusts::default();
        }
    }
}

/// The air that a body's loose parts meet.
#[derive(Clone, Debug, Default)]
pub(crate) struct Air {
    /// The wind at the body (metres per second, world space).
    wind: Vec3,
    puffs: Vec<Puff>,
    gusts: Gusts,
}

impl Air {
    pub(crate) fn set_wind(&mut self, wind: Vec3) {
        self.wind = wind;
    }

    pub(crate) fn set_puffs(&mut self, puffs: &[Puff]) {
        self.puffs.clear();
        self.puffs.extend_from_slice(puffs);
    }

    pub(crate) fn set_gusts(&mut self, gusts: Gusts) {
        self.gusts = gusts;
    }

    pub(crate) fn tick(&mut self, seconds: f32) {
        self.gusts.advance(self.wind, seconds);
    }

    #[inline]
    pub(crate) fn is_still(&self) -> bool {
        self.wind == Vec3::ZERO && self.puffs.is_empty()
    }

    /// The wind without the puffs and the gusts, for a point that meets no
    /// air drag.
    #[inline]
    pub(crate) fn wind(&self) -> Vec3 {
        self.wind
    }

    #[inline]
    pub(crate) fn clock(&self) -> f32 {
        self.gusts.clock
    }

    /// The air's speed at `point` (metres a second, world space, +Z up).
    #[inline]
    pub(crate) fn at(&self, point: Vec3) -> Vec3 {
        let steady = self.wind + self.puffs.iter().map(|puff| puff.at(point)).sum::<Vec3>();
        let speed = steady.length();
        if speed == 0.0 {
            return Vec3::ZERO;
        }
        let Gusts { clock, drift } = self.gusts;
        let drifted = point - drift;
        let component = |waves: &[Wave; 3]| -> f32 {
            (waves.iter())
                .map(|&(k, turn, phase)| (Vec3::from(k).dot(drifted) + turn * clock + phase).sin())
                .sum::<f32>()
                * WAVE_HEIGHT
        };
        let gust = Vec3::new(
            component(&WAVES[0]),
            component(&WAVES[1]),
            component(&WAVES[2]) * GUST_UP,
        );
        steady + gust * (speed * GUST_SHARE)
    }
}
