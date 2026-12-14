//! The probes of a player's bloom and kick (`kjk sim probes --only bloom`,
//! `combat::bloom`), no install:
//! - the rifle's bloom grows by its step, stops at its most, holds while
//!   resting and falls away after;
//! - walking and running add spread, crouching takes some off, the air and
//!   aiming multiply it; the pace comes from the speed;
//! - the kick stops at its limit, holds, then settles back;
//! - shots stray evenly inside the disc, never beyond it;
//! - putting the gun away clears bloom and kick;
//! - shooting state round-trips, and older snapshots read no bloom.

use crate::combat::bloom::{
    Pace, Stance, Tune, cone, disc, kick_at, on_shot, settled, stance, tune,
};
use crate::combat::sheet::Blaster;
use crate::combat::specials::{Shooting, ShootingWire as _};
use crate::probe::{Checks, check};
use crate::rng::SimRng;
use crate::wire::{Reader, Versions, Writer};

const EPS: f32 = 1e-3;

pub fn probes() -> Checks {
    vec![
        ("bloom_follows_shots", follows_shots()),
        ("cone_by_stance", by_stance()),
        ("stance_of_motion", stance_of_motion()),
        ("kick_caps_and_recovers", kick_caps()),
        ("disc_stays_inside", stays_inside()),
        ("interrupt_clears_bloom", interrupt_clears()),
        ("shooting_round_trips", round_trips()),
        ("old_snapshots_read_no_bloom", old_snapshots()),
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

/// A spread of 2° (1.4 base, 0.6 bloom) in each stance: walking adds 0.4,
/// running 1.0, a fresh gun runs at 1.0 alone, crouching takes 40% off,
/// the air multiplies by 2.5, and the aimed state multiplies by the
/// "aiming" value of `weapons.bloom.stance`.
fn by_stance() -> Result<String, String> {
    let at = |pace, crouched, airborne, aiming| Stance {
        pace,
        crouched,
        airborne,
        aiming,
    };
    // Each row: the base spread, the stance, the spread before the hip's
    // extra and the stance's factor. A shot not aimed adds the hip's extra
    // before the factor.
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

/// A body's pace and crouch read from its movement: under 20 units/s
/// still, up to 160 walking, past it running; ducked is crouched.
fn stance_of_motion() -> Result<String, String> {
    let moving = |speed: f32, ducked: bool| {
        let mut ps = crate::motion::MotionState::standing([0.0; 3], 0.0);
        ps.velocity = [speed, 0.0, 0.0];
        if ducked {
            ps.flags |= crate::motion::motion_flags::DUCKED;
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
        .fold(0.0f32, f32::max);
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

fn sample() -> Shooting {
    Shooting {
        bloom_mdeg: 1234,
        kick_mdeg: [-2500, 300],
        fired_at: 98_765,
        ..Shooting::default()
    }
}

fn round_trips() -> Result<String, String> {
    let mut out = Writer::default();
    sample().encode(&mut out);
    let read = Shooting::decode(&mut Reader::new("probe", &out.0));
    check(read.as_ref() == Ok(&sample()), format!("{read:?}"))
}

fn old_snapshots() -> Result<String, String> {
    let mut out = Writer::default();
    sample().encode(&mut out);
    let versions = Versions {
        snapshot: crate::since::snapshot::FEAT_DYNAMIC_CROSSHAIR.1 - 1,
        ..Versions::THIS_BUILD
    };
    // The bytes an older build wrote: no bloom, kick, shot time, aim or hybrid shot counters.
    let cut = out.0.len() - 2 - 4 - 8 - 4 - 2;
    let mut input = Reader::new("probe", &out.0[..cut]).with_versions(versions);
    let read = Shooting::decode(&mut input).map(|s| (s.bloom_mdeg, s.kick_mdeg, s.fired_at));
    let ok = read == Ok((0, [0, 0], 0)) && input.finish().is_ok();
    check(ok, format!("older snapshot reads {read:?}"))
}
