//! Probes covering real-time player blaster bloom, stance spread, recoil kick,
//! and uniform disc sampling.

use sim_core::rng::SimRng;
use sim_world::combat::sheet::Blaster;
use sim_world::combat::specials::Shooting;
use sim_world::motion::{MotionState, motion_flags};

use super::bloom::{Pace, Stance, Tune, cone, disc, kick_at, on_shot, settled, stance, tune};

const EPS: f32 = 1e-3;

fn check(ok: bool, detail: impl Into<String>) -> Result<String, String> {
    if ok {
        Ok(detail.into())
    } else {
        Err(detail.into())
    }
}

pub fn probes() -> Vec<(&'static str, Result<String, String>)> {
    vec![
        ("bloom_follows_shots", follows_shots()),
        ("cone_by_stance", by_stance()),
        ("stance_of_motion", stance_of_motion()),
        ("kick_caps_and_recovers", kick_caps()),
        ("disc_stays_inside", stays_inside()),
        ("interrupt_clears_bloom", interrupt_clears()),
    ]
}

fn fired(blaster: Blaster, shots: &[u64]) -> (Shooting, Tune) {
    let tune = tune(blaster);
    let mut shooting = Shooting::default();
    for &at in shots {
        on_shot(&mut shooting, &tune, at, 0.0);
    }
    (shooting, tune)
}

fn follows_shots() -> Result<String, String> {
    let twenty: Vec<u64> = (0..20).map(|n| 1000 + n * 100).collect();
    let rows: [(&str, &[u64], u64, f32); 4] = [
        ("one shot", &[1000], 1000, 0.3),
        ("twenty shots cap", &twenty, 2900, 3.0),
        ("still resting", &[1000], 1450, 0.3),
        ("rested away", &[1000], 1500, 0.0),
    ];
    let seen: Vec<(&str, f32, f32)> = rows
        .iter()
        .map(|&(name, shots, at, expected)| {
            let (shooting, tune) = fired(Blaster::Rifle, shots);
            (name, settled(&shooting, &tune, at), expected)
        })
        .collect();
    let ok = seen.iter().all(|(_, got, want)| (got - want).abs() < EPS);
    check(ok, format!("rifle bloom (got, want): {seen:?}"))
}

fn by_stance() -> Result<String, String> {
    let at = |pace, crouched, airborne, aiming| Stance {
        pace,
        crouched,
        airborne,
        aiming,
    };
    let rows = [
        ("still", 1.4, at(Pace::Still, false, false, false), 2.0, 1.0),
        (
            "walking",
            1.4,
            at(Pace::Walking, false, false, false),
            2.4,
            1.0,
        ),
        (
            "running",
            1.4,
            at(Pace::Running, false, false, false),
            3.0,
            1.0,
        ),
        (
            "fresh running",
            0.0,
            at(Pace::Running, false, false, false),
            1.0,
            1.0,
        ),
        (
            "crouched",
            1.4,
            at(Pace::Still, true, false, false),
            2.0,
            0.6,
        ),
        (
            "crouch-walking",
            1.4,
            at(Pace::Walking, true, false, false),
            2.4,
            0.6,
        ),
        (
            "running in the air",
            1.4,
            at(Pace::Running, false, true, false),
            3.0,
            2.5,
        ),
        ("aiming", 1.4, at(Pace::Still, false, false, true), 2.0, 0.5),
    ];
    let hip = rules::weapons::bloom::HIP_SPREAD;
    let seen: Vec<(&str, f32, f32)> = rows
        .iter()
        .map(|&(name, base, stance, sum, factor)| {
            let bloom = if base > 0.0 { 0.6 } else { 0.0 };
            let extra = if stance.aiming { 0.0 } else { hip };
            (name, cone(base, bloom, stance), (sum + extra) * factor)
        })
        .collect();
    let ok = seen.iter().all(|(_, got, want)| (got - want).abs() < EPS);
    check(ok, format!("spread (got, want): {seen:?}"))
}

fn stance_of_motion() -> Result<String, String> {
    let moving = |speed: f32, ducked: bool| {
        let mut ps = MotionState::standing([0.0; 3], 0.0);
        ps.velocity = [speed, 0.0, 0.0];
        if ducked {
            ps.flags |= motion_flags::DUCKED;
        }
        let stance = stance(&ps, &Shooting::default());
        (stance.pace, stance.crouched)
    };
    let seen = [
        moving(10.0, false),
        moving(100.0, false),
        moving(250.0, false),
        moving(100.0, true),
    ];
    let want = [
        (Pace::Still, false),
        (Pace::Walking, false),
        (Pace::Running, false),
        (Pace::Walking, true),
    ];
    check(seen == want, format!("10, 100, 250, 100 ducked: {seen:?}"))
}

fn kick_caps() -> Result<String, String> {
    let shots: Vec<u64> = (0..20).map(|n| 1000 + n * 10).collect();
    let (shooting, _) = fired(Blaster::Bowcaster, &shots);
    let seen: Vec<(u64, f32, f32)> = [(0, -4.0), (80, -4.0), (413, 0.0)]
        .iter()
        .map(|&(after, want)| (after, kick_at(&shooting, 1190 + after)[0], want))
        .collect();
    let ok = seen.iter().all(|(_, got, want)| (got - want).abs() < 0.01);
    check(
        ok,
        format!("bowcaster pitch kick (ms after, got, want): {seen:?}"),
    )
}

fn stays_inside() -> Result<String, String> {
    let mut rng = SimRng::new(7, 9);
    let points: Vec<[f32; 2]> = (0..10_000).map(|_| disc(&mut rng, 2.0)).collect();
    let farthest = points
        .iter()
        .map(|[x, y]| (x * x + y * y).sqrt())
        .fold(0.0f32, sim_core::math::fmax);
    let mean = points
        .iter()
        .fold([0.0f32; 2], |sum, [x, y]| [sum[0] + x, sum[1] + y])
        .map(|sum| sum / points.len() as f32);
    let ok = farthest <= 2.0 + EPS && mean.iter().all(|m| m.abs() < 0.05);
    check(ok, format!("radius 2: farthest {farthest}, mean {mean:?}"))
}

fn interrupt_clears() -> Result<String, String> {
    let (mut shooting, tune) = fired(Blaster::Rifle, &[1000, 1100, 1200]);
    shooting.interrupt();
    let (bloom, kick) = (settled(&shooting, &tune, 1200), kick_at(&shooting, 1200));
    check(
        bloom == 0.0 && kick == [0.0, 0.0],
        format!("after interrupt: bloom {bloom}, kick {kick:?}"),
    )
}
