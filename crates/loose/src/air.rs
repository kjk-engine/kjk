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
use wide::f32x4;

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

/// How strong the swells of the wind are that hair meets, along the wind,
/// across it and up, against the wind's own speed (`Air::breeze`).
const SWELL: Vec3 = Vec3::new(0.40, 0.30, 0.16);
/// The waves of each of those three: the turn rate (radians a second), the
/// height, and the phase. The slowest takes about 7 s and the fastest 1.3 s.
const SWELLS: [[(f32, f32, f32); 3]; 3] = [
    [(0.9, 0.62, 0.4), (2.1, 0.40, 2.6), (4.3, 0.18, 5.1)],
    [(1.2, 0.58, 3.3), (2.7, 0.40, 0.9), (4.9, 0.20, 4.4)],
    [(1.5, 0.60, 1.9), (3.1, 0.36, 5.7), (4.6, 0.20, 0.2)],
];
/// How far apart in the same swell two places are (radians per metre), so
/// that the locks of one head do not all move at the same moment.
const SWELL_APART: Vec3 = Vec3::new(2.3, 1.7, 2.9);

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
    /// Whether this puff can affect any point inside the sphere `(center, radius)`.
    #[inline]
    fn reaches_sphere(&self, center: Vec3, radius: f32) -> bool {
        match *self {
            Puff::Blast {
                centre, reach, age, ..
            } => {
                if age < 0.0 {
                    return false;
                }
                let r = reach + radius;
                center.distance_squared(centre) < r * r
            }
            Puff::Swirl { centre, reach, .. } => {
                let d = (center - centre).truncate();
                let r = reach + radius;
                d.length_squared() < r * r
            }
            Puff::Blade { ends, reach, .. } => {
                let mid = (ends[0] + ends[1]) * 0.5;
                let half = ends[0].distance(ends[1]) * 0.5;
                let r = reach + radius + half;
                center.distance_squared(mid) < r * r
            }
        }
    }

    /// The puff's air at `point`.
    #[inline]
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
                let dist2 = out.length_squared();
                if dist2 >= reach * reach || dist2 <= 1e-12 {
                    return Vec3::ZERO;
                }
                let distance = dist2.sqrt();
                let behind = age - distance / FRONT_SPEED;
                if behind < 0.0 {
                    return Vec3::ZERO;
                }
                let out_n = out / distance;
                if out_n.dot(way) < front {
                    return Vec3::ZERO;
                }
                out_n * (speed * fade(distance / reach) * (-behind / BLAST_FADE).exp())
            }
            Puff::Swirl {
                centre,
                speed,
                reach,
            } => {
                let out = (point - centre).truncate();
                let dist2 = out.length_squared();
                if dist2 >= reach * reach {
                    return Vec3::ZERO;
                }
                let distance = dist2.sqrt();
                let around = if distance > 1e-6 {
                    Vec3::new(-out.y / distance, out.x / distance, 0.0)
                } else {
                    Vec3::ZERO
                };
                (around + Vec3::Z * SWIRL_LIFT) * (speed * fade(distance / reach))
            }
            Puff::Blade {
                ends,
                speeds,
                reach,
            } => {
                let lo = ends[0].min(ends[1]) - Vec3::splat(reach);
                let hi = ends[0].max(ends[1]) + Vec3::splat(reach);
                if point.x < lo.x
                    || point.x > hi.x
                    || point.y < lo.y
                    || point.y > hi.y
                    || point.z < lo.z
                    || point.z > hi.z
                {
                    return Vec3::ZERO;
                }
                let near = closest_on_segment(point, ends[0], ends[1]);
                let dist2 = point.distance_squared(near);
                if dist2 >= reach * reach {
                    return Vec3::ZERO;
                }
                let distance = dist2.sqrt();
                let seg = ends[1] - ends[0];
                let seg_len_sq = seg.length_squared();
                let share = if seg_len_sq > 0.0 {
                    ((near - ends[0]).dot(seg) / seg_len_sq).clamp(0.0, 1.0)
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
    /// Subset of `puffs` whose reach overlaps the active body's bounding sphere.
    active: Vec<Puff>,
    gusts: Gusts,
}

impl Air {
    pub(crate) fn set_wind(&mut self, wind: Vec3) {
        self.wind = wind;
    }

    pub(crate) fn set_puffs(&mut self, puffs: &[Puff]) {
        self.puffs.clear();
        self.puffs.extend_from_slice(puffs);
        self.active.clear();
        self.active.extend_from_slice(puffs);
    }

    /// Narrows `active` to puffs whose reach intersects the sphere `(center, radius)`.
    pub(crate) fn filter_near(&mut self, center: Vec3, radius: f32) {
        self.active.clear();
        for &puff in &self.puffs {
            if puff.reaches_sphere(center, radius) {
                self.active.push(puff);
            }
        }
    }

    pub(crate) fn set_gusts(&mut self, gusts: Gusts) {
        self.gusts = gusts;
    }

    pub(crate) fn tick(&mut self, seconds: f32) {
        self.gusts.advance(self.wind, seconds);
    }

    #[inline]
    pub(crate) fn is_still(&self) -> bool {
        self.wind == Vec3::ZERO && self.active.is_empty()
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

    /// The air that hair meets at `point`. The eddies of `at` are as small as
    /// 28 cm. The wind carries them past a head many times a second, and a
    /// lock that followed them all shook. A lock is long and gives way, so
    /// only the slow changes of the wind reach it. Here the wind swells and
    /// fades and turns a little to each side, and a gust takes seconds.
    pub(crate) fn breeze(&self, point: Vec3) -> Vec3 {
        let mut steady = self.wind;
        for puff in &self.active {
            steady += puff.at(point);
        }
        let speed = steady.length();
        if speed == 0.0 {
            return Vec3::ZERO;
        }
        let (along, clock) = (steady / speed, self.gusts.clock);
        let apart = point.dot(SWELL_APART);
        let swell = SWELLS.map(|waves| {
            (waves.iter())
                .map(|&(rate, height, phase)| height * (rate * clock + apart + phase).sin())
                .sum::<f32>()
        });
        let swell = Vec3::from(swell) * SWELL * speed;
        let across = Vec3::Z.cross(along).normalize_or_zero();
        steady + along * swell.x + across * swell.y + Vec3::Z * swell.z
    }

    /// The air's speed at `point` (metres a second, world space, +Z up).
    #[inline]
    pub(crate) fn at(&self, point: Vec3) -> Vec3 {
        let mut steady = self.wind;
        for puff in &self.active {
            steady += puff.at(point);
        }
        let speed_sq = steady.length_squared();
        if speed_sq == 0.0 {
            return Vec3::ZERO;
        }
        let speed = speed_sq.sqrt();
        let Gusts { clock, drift } = self.gusts;
        let drifted = point - drift;
        let component = |waves: &[Wave; 3]| -> f32 {
            let p0 = Vec3::from(waves[0].0).dot(drifted) + waves[0].1 * clock + waves[0].2;
            let p1 = Vec3::from(waves[1].0).dot(drifted) + waves[1].1 * clock + waves[1].2;
            let p2 = Vec3::from(waves[2].0).dot(drifted) + waves[2].1 * clock + waves[2].2;
            let s = f32x4::new([p0, p1, p2, 0.0]).sin().to_array();
            (s[0] + s[1] + s[2]) * WAVE_HEIGHT
        };
        let gust = Vec3::new(
            component(&WAVES[0]),
            component(&WAVES[1]),
            component(&WAVES[2]) * GUST_UP,
        );
        steady + gust * (speed * GUST_SHARE)
    }
}
