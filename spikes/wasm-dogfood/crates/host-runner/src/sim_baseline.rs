use std::hint::black_box;
use std::time::Instant;

use sim::combat::Sheet;
use sim::determinism::pilot;
use sim::{Guests, Level, SimWorld, StepReason, TickRate, WorldConfig, step};

use crate::scenarios::median_p95_us;

pub struct SimBaselineResult {
    pub actors: usize,
    pub step_median_us: f64,
    pub step_p95_us: f64,
    pub rollback_50_median_ms: f64,
    pub rollback_50_p95_ms: f64,
}

pub fn bench_sim_world(total_actors: usize, ticks_per_rep: usize, reps: usize) -> SimBaselineResult {
    let seats: u8 = 4;
    let wanderers = (total_actors as u32).saturating_sub(u32::from(seats));
    let config = WorldConfig {
        seed: 1,
        seats,
        wanderers,
        spawn: [0.0; 3],
        yaw: 90.0,
        sheet: Sheet::dev_soldier(),
        guests: Guests::Avatars,
    };
    let level = Level::arena();
    let rate = TickRate::default();

    // Warmup
    let mut warmup_world = SimWorld::new(config, level.clone()).expect("arena SimWorld");
    for t in 1..=30u64 {
        let input = pilot(7, t, seats);
        let snap = step(
            &mut warmup_world,
            t,
            &input,
            rate.msec(t),
            StepReason::Authority,
        );
        black_box(snap);
    }

    // Timed step reps
    let mut step_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let mut world = SimWorld::new(config, level.clone()).expect("arena SimWorld");
        let start = Instant::now();
        for t in 1..=(ticks_per_rep as u64) {
            let input = pilot(7, t, seats);
            let snap = step(&mut world, t, &input, rate.msec(t), StepReason::Authority);
            black_box(snap);
        }
        let elapsed_us = start.elapsed().as_secs_f64() * 1e6;
        step_samples.push(elapsed_us / ticks_per_rep as f64);
    }
    let (step_median_us, step_p95_us) = median_p95_us(&mut step_samples);

    // Timed 50-tick rollback reps (snapshot + from_snapshot + 50 steps)
    let mut base_world = SimWorld::new(config, level.clone()).expect("arena SimWorld");
    for t in 1..=20u64 {
        let input = pilot(7, t, seats);
        let _ = step(&mut base_world, t, &input, rate.msec(t), StepReason::Authority);
    }
    let snap_20 = base_world.snapshot();
    let mut rb_samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let start = Instant::now();
        let mut world = SimWorld::from_snapshot(&snap_20, level.clone()).expect("restore snapshot");
        for dt in 1..=50u64 {
            let t = 20 + dt;
            let input = pilot(7, t, seats);
            let snap = step(&mut world, t, &input, rate.msec(t), StepReason::Predict);
            black_box(snap);
        }
        rb_samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let (rollback_50_median_ms, rollback_50_p95_ms) = median_p95_us(&mut rb_samples);

    SimBaselineResult {
        actors: total_actors,
        step_median_us,
        step_p95_us,
        rollback_50_median_ms,
        rollback_50_p95_ms,
    }
}
