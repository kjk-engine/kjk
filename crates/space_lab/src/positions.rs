//! Experiment E7: does a craft move at the speed it was told to, wherever it
//! is in its cell? It compares places in `f32` metres with [`CraftPos`].

use sim_core::CraftPos;

use crate::Verdict;

const MSEC: u32 = 8;
/// How far the craft starts from the origin of its cell, in metres.
const FROM_ORIGIN_M: [f64; 7] = [0.0, 100.0, 1_000.0, 4_000.0, 16_000.0, 60_000.0, 100_000.0];
const DOCKING_M_S: [f32; 5] = [0.01, 0.02, 0.05, 0.1, 0.5];
/// How fast a chaser comes closer to a craft that flies at 3,000 m/s.
const CLOSING_M_S: [f32; 4] = [0.1, 0.5, 2.0, 20.0];
const CHASE_M_S: f32 = 3_000.0;
const TICKS: u32 = 1_250;
/// The most that a speed can be wrong.
const MOST_WRONG: f64 = 0.01;

/// How wrong a speed is, as a part of what it should be.
fn wrong(measured_m: f64, speed: f32) -> f64 {
    let seconds = f64::from(TICKS * MSEC) / 1_000.0;
    (measured_m / seconds / f64::from(speed) - 1.0).abs()
}

/// Where a craft starts and ends, in whole numbers.
fn whole(at: f64, velocity: f32) -> [CraftPos; 2] {
    let start = CraftPos::from_metres([at, -at, 0.0]).expect("within reach");
    let end = (0..TICKS).fold(start, |at, _| {
        at.moved([velocity, 0.0, 0.0], MSEC).expect("within reach")
    });
    [start, end]
}

/// The same in `f32` metres.
fn float(at: f64, velocity: f32) -> [f32; 2] {
    let seconds = MSEC as f32 / 1_000.0;
    let start = at as f32;
    let end = (0..TICKS).fold(start, |at, _| at + velocity * seconds);
    [start, end]
}

fn docking(at: f64, speed: f32, digest: &mut blake3::Hasher) -> [f64; 2] {
    let [start, end] = whole(at, speed);
    digest.update(&end.steps.map(i32::to_le_bytes).concat());
    digest.update(&end.parts);
    let craft = wrong(f64::from(end.minus(start)[0]), speed);
    let [start, end] = float(at, speed);
    [craft, wrong(f64::from(end) - f64::from(start), speed)]
}

fn chase(at: f64, closing: f32, digest: &mut blake3::Hasher) -> [f64; 2] {
    // They fly towards the origin, so they stay within reach.
    let fast = [-CHASE_M_S, -(CHASE_M_S + closing)];
    let [ahead, chaser] = fast.map(|speed| whole(at, speed)[1]);
    for end in [ahead, chaser] {
        digest.update(&end.steps.map(i32::to_le_bytes).concat());
        digest.update(&end.parts);
    }
    let craft = wrong(f64::from(ahead.minus(chaser)[0]), closing);
    let [ahead, chaser] = fast.map(|speed| float(at, speed)[1]);
    [craft, wrong(f64::from(ahead) - f64::from(chaser), closing)]
}

pub fn run(digest: &mut blake3::Hasher) -> Vec<Verdict> {
    let mut all =
        |name: &str, speeds: &[f32], one: fn(f64, f32, &mut blake3::Hasher) -> [f64; 2]| {
            let mut worst = [0.0f64; 2];
            for at in FROM_ORIGIN_M {
                let mut here = [0.0f64; 2];
                for speed in speeds {
                    let both = one(at, *speed, digest);
                    here = std::array::from_fn(|kind| here[kind].max(both[kind]));
                }
                println!(
                    "  {name}, {at} m out: {:.3}% wrong with whole numbers, {:.1}% with f32",
                    100.0 * here[0],
                    100.0 * here[1]
                );
                worst = std::array::from_fn(|kind| worst[kind].max(here[kind]));
            }
            Verdict {
                rule: format!(
                    "{name}: at most {:.3}% wrong with whole numbers (limit 1%), {:.0}% with f32",
                    100.0 * worst[0],
                    100.0 * worst[1]
                ),
                passed: worst[0] < MOST_WRONG,
            }
        };
    vec![
        all("docking at 0.01 to 0.5 m/s", &DOCKING_M_S, docking),
        all("a chase at 3,000 m/s", &CLOSING_M_S, chase),
    ]
}
