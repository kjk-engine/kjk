//! Test drives without a level. [`trial`] puts a new vehicle over flat ground, or
//! into empty space, and measures how it handles. `kjk mod drive` prints the
//! result.

use sim_core::math::{Vec3, dot, sub};
use sim_core::{CraftPos, DetQuat, Medium, PartInstanceId};
use sim_world::craft::{ControlFrame, CraftBody, CraftStats, RigidState, vehicle_buttons};

use crate::{HandlingStep, Surroundings, Touch, Tuning, VehicleCatalog, VehicleDef};

/// The largest value of [`ControlFrame::translate`].
const FULL_TRANSLATE: i8 = 127;
/// The largest value of [`ControlFrame::rotate`].
const FULL_ROTATE: i16 = 32_767;

/// How long a vehicle gets to come to its height before the test starts.
const SETTLES_MS: u32 = 3_000;
/// How long one part of the test takes at most.
const LONGEST_MS: u32 = 120_000;
/// How long a vehicle turns before the turn is measured.
const TURNS_IN_MS: u32 = 2_000;
/// How far apart two looks at the speed are.
const LOOKS_MS: u32 = 1_000;

/// A vehicle that gets faster or slower by less than this in a second has
/// reached its speed, in metres per second.
const STEADY_M_S: f32 = 0.05;
/// A vehicle that is slower than this stands still, in metres per second.
const STANDS_M_S: f32 = 0.1;
/// The share of the top speed that the time to speed up is measured to.
const NEARLY: f32 = 0.9;

/// How a vehicle stopped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub seconds: f32,
    pub metres: f32,
}

/// What a test drive measured.
#[derive(Debug, Clone, PartialEq)]
pub struct Trial {
    /// How high the vehicle's middle is over the ground when it stands still. In
    /// space there is no ground.
    pub height_m: Option<f32>,
    /// The speed at full throttle, in metres per second.
    pub top_speed: f32,
    /// How long the vehicle needs from standing still to 90% of its top speed.
    pub nearly_top_s: f32,
    /// The speed with the boost key held. A vehicle without a boost has none.
    pub boost_speed: Option<f32>,
    /// From the top speed with the brake held. A vehicle that never stops has
    /// none.
    pub brakes: Option<Stop>,
    /// From the top speed with every key let go.
    pub coasts: Option<Stop>,
    /// How fast the vehicle pitches, yaws and rolls while it stands still, in
    /// degrees per second.
    pub turns: [f32; 3],
    /// How fast it turns to the side at its top speed, in degrees per second.
    pub turns_at_speed: f32,
    /// The width of the circle that it drives then, in metres.
    pub circle_m: Option<f32>,
}

/// Flat ground at the height 0.
struct Flat;

/// Where a way that starts `high` over the ground and ends `low` over it meets
/// the ground.
fn meets(high: f32, low: f32) -> Option<Touch> {
    (low < 0.0 && low < high).then(|| Touch {
        fraction: if high > 0.0 { high / (high - low) } else { 0.0 },
        normal: [0.0, 0.0, 1.0],
        inside: false,
        entity: None,
    })
}

impl Surroundings for Flat {
    fn ray(&self, from: [f32; 3], to: [f32; 3]) -> Option<Touch> {
        meets(from[2], to[2])
    }

    fn sweep(&self, from: [f32; 3], to: [f32; 3], radius: f32) -> Option<Touch> {
        meets(from[2] - radius, to[2] - radius)
    }
}

/// Nothing at all.
struct Empty;

impl Surroundings for Empty {
    fn ray(&self, _: [f32; 3], _: [f32; 3]) -> Option<Touch> {
        None
    }

    fn sweep(&self, _: [f32; 3], _: [f32; 3], _: f32) -> Option<Touch> {
        None
    }
}

/// The pilot's controls. The throttle and the three turns (pitch, yaw and roll)
/// are full ahead with 1, full back with -1 and let go with 0.
fn controls(throttle: i8, turn: [i16; 3], buttons: u16) -> ControlFrame {
    ControlFrame {
        translate: [throttle * FULL_TRANSLATE, 0, 0],
        rotate: turn.map(|way| way * FULL_ROTATE),
        buttons,
        ..ControlFrame::default()
    }
}

/// A vehicle on its test ground.
#[derive(Clone)]
struct Course<'a> {
    vehicle: &'a VehicleDef,
    tuning: &'a Tuning,
    stats: CraftStats,
    medium: Medium,
    gravity: Vec3,
    msec: u32,
    craft: CraftBody,
}

impl Course<'_> {
    fn step(&mut self, control: ControlFrame) {
        self.craft.control = control;
        let around: &dyn Surroundings = match self.medium {
            Medium::Vacuum => &Empty,
            Medium::Air | Medium::Water => &Flat,
        };
        let step = HandlingStep {
            msec: self.msec,
            numbers: &self.tuning.numbers,
            vehicle: self.vehicle,
            stats: &self.stats,
            medium: self.medium,
            gravity: self.gravity,
            around,
        };
        self.tuning.model.step(&mut self.craft, &step);
    }

    fn run(&mut self, control: ControlFrame, msec: u32) {
        for _ in 0..msec.div_ceil(self.msec) {
            self.step(control);
        }
    }

    fn speed(&self) -> f32 {
        let vel = self.craft.body.vel;
        dot(vel, vel).sqrt()
    }

    fn place(&self) -> Vec3 {
        self.craft.body.pos.metres_f32()
    }

    /// Holds `control` until the speed stays the same for a second.
    fn steady(&mut self, control: ControlFrame) -> f32 {
        let mut before = self.speed();
        for _ in 0..LONGEST_MS / LOOKS_MS {
            self.run(control, LOOKS_MS);
            let now = self.speed();
            if (now - before).abs() < STEADY_M_S {
                break;
            }
            before = now;
        }
        self.speed()
    }

    /// How long it takes to reach `speed` with `control`.
    fn seconds_to(&mut self, control: ControlFrame, speed: f32) -> f32 {
        let mut spent = 0;
        while self.speed() < speed && spent < LONGEST_MS {
            self.step(control);
            spent += self.msec;
        }
        spent as f32 / 1_000.0
    }

    /// How the vehicle stops with `control`.
    fn stop(mut self, control: ControlFrame) -> Option<Stop> {
        let from = self.place();
        let mut spent = 0;
        while self.speed() > STANDS_M_S {
            if spent >= LONGEST_MS {
                return None;
            }
            self.step(control);
            spent += self.msec;
        }
        let way = sub(self.place(), from);
        Some(Stop {
            seconds: spent as f32 / 1_000.0,
            metres: dot(way, way).sqrt(),
        })
    }

    /// How fast the vehicle turns with `control` after a while, in degrees per
    /// second.
    fn turning(&mut self, control: ControlFrame) -> f32 {
        self.run(control, TURNS_IN_MS);
        let spin = self.craft.body.spin;
        dot(spin, spin).sqrt() * 180.0 / std::f32::consts::PI
    }
}

/// Drives a new `vehicle` in `medium` with ticks of `msec` milliseconds.
/// `gravity` is in metres per second squared. A vehicle that cannot move in the
/// medium has no result.
pub fn trial(
    catalog: &VehicleCatalog,
    vehicle: &VehicleDef,
    medium: Medium,
    gravity: f32,
    msec: u32,
) -> Option<Trial> {
    let tuning = catalog.tuning(vehicle.tuning(medium))?;
    let floats = medium != Medium::Vacuum;
    // The vehicle starts a metre above the ground and comes to its own height.
    let high = if floats {
        1.0 - vehicle.bounds.0[2]
    } else {
        0.0
    };
    let place = CraftPos::from_metres([0.0, 0.0, f64::from(high)])?;
    let mut parts = 0;
    let craft = catalog.new_craft(
        vehicle,
        RigidState::at(place, DetQuat::IDENTITY),
        medium,
        || {
            parts += 1;
            PartInstanceId(parts)
        },
    );
    let mut still = Course {
        vehicle,
        tuning,
        stats: craft.stats?,
        medium,
        gravity: [0.0, 0.0, if floats { -gravity } else { 0.0 }],
        msec: msec.max(1),
        craft: craft.body?,
    };
    const AHEAD: [i16; 3] = [0; 3];
    const LEFT: [i16; 3] = [0, 1, 0];
    let loose = controls(0, AHEAD, 0);
    still.run(loose, SETTLES_MS);
    let full = controls(1, AHEAD, 0);

    let mut fast = still.clone();
    let top_speed = fast.steady(full);
    let boost_speed = (still.stats.boost_speed > 0.0)
        .then(|| (fast.clone()).steady(controls(1, AHEAD, vehicle_buttons::BOOST)));
    let mut circling = fast.clone();
    let turned = circling.turning(controls(1, LEFT, 0));
    let around = turned * std::f32::consts::PI / 180.0;
    Some(Trial {
        height_m: floats.then(|| still.place()[2]),
        top_speed,
        nearly_top_s: still.clone().seconds_to(full, top_speed * NEARLY),
        boost_speed,
        brakes: (fast.clone()).stop(controls(0, AHEAD, vehicle_buttons::BRAKE)),
        coasts: fast.clone().stop(loose),
        turns: std::array::from_fn(|axis| {
            let turn = std::array::from_fn(|other| i16::from(other == axis));
            still.clone().turning(controls(0, turn, 0))
        }),
        turns_at_speed: turned,
        circle_m: (around > 0.0).then(|| 2.0 * circling.speed() / around),
    })
}
