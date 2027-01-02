//! Experiment E2: a character walks through the airlock of a ship that turns.
//!
//! The ship pitches and rolls at 110 degrees per second while it flies at 10,
//! 300 and 3,000 m/s. The character goes out 1,000 times and comes back. It
//! goes into open space, and into a station that flies beside the ship and
//! turns more slowly. Its place in the frame it enters has to be the one that
//! it had in the frame it left.
//!
//! A frame that follows a ship keeps its origin in millimetres and a remainder
//! in micrometres. Without the remainder, a character who walks from a ship
//! into a station is up to 1.4 mm wrong, because both origins are rounded. The
//! experiment prints that for comparison.

use sim_core::quat::DVec3;
use sim_core::{CraftPos, DetQuat, FRAME_STEP_MM, RigidXform, SimRng};

use crate::Verdict;

const MSEC: u32 = 8;
const CROSSINGS: u32 = 1_000;
const SPEEDS_M_S: [f32; 3] = [10.0, 300.0, 3_000.0];
const SPIN_DEG_S: f64 = 110.0;
/// The most that a place can be wrong, in millimetres.
const MOST_MM: f64 = 1.0;
/// Characters keep their places in Jedi Academy's inches.
const INCH_M: f64 = 0.0254;
/// How far from the origin of the space cell a crossing was, in metres.
const BANDS_M: [f64; 4] = [1_000.0, 4_000.0, 16_000.0, 131_072.0];
/// How far the origin moves when the ships are more than 60 km out, in steps.
const BACK_STEPS: i64 = -118;

/// How many parts a metre has in the origin of a frame that follows a ship.
#[derive(Clone, Copy)]
struct Origin(f64);

#[derive(Clone, Copy)]
struct Ship {
    at: CraftPos,
    turn: DetQuat,
    velocity: [f32; 3],
    spin: DVec3,
}

impl Ship {
    fn fly(&mut self) {
        self.at = (self.at.moved(self.velocity, MSEC)).expect("within reach");
        self.turn = self.turn.turned(self.spin, f64::from(MSEC) / 1_000.0);
    }

    /// Where the origin of the ship's interior is, in metres.
    fn origin(&self, Origin(parts): Origin) -> DVec3 {
        (self.at.metres()).map(|metres| (metres * parts).round() / parts)
    }

    fn outward(&self, at: DVec3, origin: Origin) -> DVec3 {
        plus(self.origin(origin), self.turn.turn(at))
    }

    fn inward(&self, at: DVec3, origin: Origin) -> DVec3 {
        (self.turn.inverse()).turn(plus(at, self.origin(origin).map(|part| -part)))
    }

    /// Where a place aboard is, from the ship's own exact place.
    fn truth(&self, at: DVec3) -> DVec3 {
        plus(self.at.metres(), self.turn.turn(at))
    }
}

fn plus(a: DVec3, b: DVec3) -> DVec3 {
    std::array::from_fn(|axis| a[axis] + b[axis])
}

/// A character's place as it is kept, in `f32` inches.
fn kept(at: DVec3) -> [f32; 3] {
    at.map(|metres| (metres / INCH_M) as f32)
}

fn metres(at: [f32; 3]) -> DVec3 {
    at.map(|units| f64::from(units) * INCH_M)
}

fn apart_mm(a: DVec3, b: DVec3) -> f64 {
    let way = plus(a, b.map(|part| -part));
    1_000.0 * sim_core::quat::dot(way, way).sqrt()
}

/// The largest errors, in millimetres.
#[derive(Default)]
struct Worst {
    /// Into open space and back, by the distance from the origin of the cell.
    space: [f64; BANDS_M.len()],
    /// Into the station.
    station: f64,
}

fn crossings(speed: f32, origin: Origin, digest: &mut blake3::Hasher) -> Worst {
    let mut rng = SimRng::new(0x5eed, u64::from(speed as u32));
    let spin = SPIN_DEG_S.to_radians();
    let place = |at| CraftPos::from_metres(at).expect("within reach");
    let mut ship = Ship {
        // The slow ship stays close to the origin.
        at: place([-f64::from(speed) * 16.0, 200.0, -50.0]),
        turn: DetQuat::IDENTITY,
        // Uneven numbers. A velocity of whole millimetres per tick would hide
        // that an origin is rounded.
        velocity: [1.000_37, 0.011_3, -0.007_1].map(|part| part * speed),
        spin: [spin, spin, 0.0],
    };
    let mut station = Ship {
        at: place(plus(ship.at.metres(), [0.0, 40.0, 0.0])),
        // It drifts away slowly. With the same velocity, both origins would be
        // rounded the same way and the errors would cancel.
        velocity: sim_core::math::add(ship.velocity, [0.013_7, 0.211_9, -0.031_3]),
        spin: [0.0, 0.0, 0.05],
        ..ship
    };
    let mut worst = Worst::default();
    for _ in 0..CROSSINGS {
        for _ in 0..4 {
            ship.fly();
            station.fly();
        }
        // The group has come far, so the origin of its cell follows. That is a
        // whole number of steps for the crafts.
        if ship.at.metres()[0] > 60_000.0 {
            let back = RigidXform::by_mm([BACK_STEPS * FRAME_STEP_MM, 0, 0]);
            for craft in [&mut ship, &mut station] {
                craft.at = back.apply_craft(craft.at).expect("within reach");
            }
        }
        // The airlock is up to 40 m from the middle of the ship.
        let aboard = kept([40.0, 15.0, 5.0].map(|far: f32| f64::from(rng.range(-far, far))));
        let there = ship.truth(metres(aboard));
        // Out into open space, and back in the same tick.
        let outside = kept(ship.outward(metres(aboard), origin));
        let back = kept(ship.inward(metres(outside), origin));
        let far = there.iter().fold(0.0f64, |far, axis| far.max(axis.abs()));
        let band = (BANDS_M.iter().position(|band| far <= *band)).expect("within reach");
        let wrong = apart_mm(metres(outside), there).max(apart_mm(metres(back), metres(aboard)));
        worst.space[band] = worst.space[band].max(wrong);
        // Into the station, through the space cell that both fly in. The place
        // is never rounded to that cell's `f32` steps.
        let docked = kept(station.inward(ship.outward(metres(aboard), origin), origin));
        let wrong = apart_mm(station.truth(metres(docked)), there);
        worst.station = worst.station.max(wrong);
        for place in [outside, back, docked] {
            digest.update(&place.map(|part| part.to_bits().to_le_bytes()).concat());
        }
        digest.update(&ship.turn.raw().map(i32::to_le_bytes).concat());
    }
    worst
}

pub fn run(digest: &mut blake3::Hasher) -> Vec<Verdict> {
    let mut verdicts = Vec::new();
    for (origin, name, counts) in [
        (Origin(1e3), "origins in millimetres", false),
        (Origin(1e6), "origins in micrometres", true),
    ] {
        let mut station = 0.0f64;
        let mut near = 0.0f64;
        for speed in SPEEDS_M_S {
            let worst = crossings(speed, origin, digest);
            let [km1, km4, km16, km131] = worst.space;
            println!(
                "  {name}, {speed} m/s: into a station {:.4} mm wrong, into space {km1:.4} mm \
                 within 1 km, {km4:.4} within 4 km, {km16:.4} within 16 km, {km131:.4} within \
                 131 km",
                worst.station
            );
            station = station.max(worst.station);
            near = near.max(km1).max(km4);
        }
        for (what, worst) in [
            ("into a station", station),
            ("into space within 4 km", near),
        ] {
            if !counts {
                continue;
            }
            verdicts.push(Verdict {
                rule: format!("{name}, {what}: at most {worst:.4} mm wrong (limit 1 mm)"),
                passed: worst < MOST_MM,
            });
        }
    }
    verdicts
}
