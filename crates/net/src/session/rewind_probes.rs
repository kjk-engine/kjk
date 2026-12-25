//! The rewind job's evidence (`rebase`, issue 229), run by `kjk net
//! probes` ("rewinds"): on the proving ground, a player firing its pistol
//! (its bolts in flight), a rewind is made from a snapshot of the
//! authority's and compared with stepping the same world directly:
//! - made with a whole snapshot for every tick, without one for any, and
//!   from ticks in between: this seat's body and the bolts at every tick,
//!   and the world it ends in (its snapshot's hash), are the same each
//!   way, and the same as stepping it directly;
//! - made on the rewinder's thread, job after job: the same as in the
//!   caller, each with its generation;
//! - a snapshot that does not restore in the job's level fails the job,
//!   in the caller and on the thread, and the thread goes on;
//! - the live world's ticks stepped beside the frames (`Beside`), a few
//!   at a time on its thread and in the caller: the same snapshots as
//!   stepping it directly, landing once each, and nothing with none sent;
//! - a thread that dies with its job (as a panic in a step would): the
//!   rewind fails, the steps come back as none, and the jobs after run in
//!   the caller, the same as before. (The panics' messages are printed.)

use std::sync::Arc;

use sim::determinism::{self as pinned};
use sim::{
    Command, Level, Seat, SimWorld, Snapshot, StepReason, TickInput, TickRate, WorldConfig,
    buttons, step,
};

use super::rebase::{Beside, Bolts, Done, Job, Live, OwnTick, RebaseOn, Rebaser, Steps, run};
use super::spots::Spot;
use crate::probes::Probes;

/// The most ticks stepped to find a base with bolts in flight, and the
/// ticks rewound.
const BEFORE: u64 = 400;
const DEPTH: u64 = 24;

/// The player's command: fire, facing +X.
fn firing() -> Command {
    Command {
        angles: sim::moves::view_angles(2.0, 0.0),
        buttons: buttons::ATTACK,
        ..Command::default()
    }
}

/// The authority's world stepped to the first tick past `DEPTH` with bolts
/// in flight (`BEFORE` at the most), and its snapshot there.
fn authority() -> (Level, Snapshot) {
    let level = pinned::proving_ground();
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone())
        .unwrap_or_else(|error| panic!("the proving ground: {error}"));
    let mut last = world.snapshot();
    for tick in 1..=BEFORE {
        let mut input = TickInput::default();
        input.insert(Seat(0), firing());
        last = step(
            &mut world,
            tick,
            &input,
            TickRate::default().msec(tick),
            StepReason::Authority,
        );
        let bolts = Bolts::of(&last);
        if bolts.players + bolts.creatures > 0 && tick > DEPTH {
            break;
        }
    }
    (level, last)
}

/// A rewind of `DEPTH` ticks from `base` for seat 0, still firing, whole
/// snapshots from `full_from` on.
fn job(base: &Arc<Snapshot>, level: &Level, full_from: u64, generation: u64) -> Job {
    let seat = Seat(0);
    let rate = TickRate::default();
    let others = TickInput::default();
    let worked = SimWorld::from_snapshot(base, level.clone())
        .map(|world| world.worked_out())
        .unwrap_or_else(|error| panic!("the base: {error}"));
    Job {
        generation,
        base: base.clone().into(),
        level: level.clone(),
        rules: Arc::new(sim::RuleBook::defaults()),
        doorways: None,
        worked: Some(worked),
        seat,
        own_id: base.body(seat).map(|entity| entity.id),
        others,
        own: (base.tick + 1..=base.tick + DEPTH)
            .map(|tick| (tick, firing(), 40))
            .collect(),
        to: base.tick + DEPTH,
        rate,
        predicted_motion_mods: Arc::from([]),
        full_from,
        spares: Vec::new(),
        die: false,
    }
}

/// The same ticks stepped directly: this seat's body and bolts at each,
/// and the world's hash at the end.
fn direct(job: &Job) -> (Vec<OwnTick>, sim::SnapshotHash) {
    let base = &job.base.snapshot;
    let mut world = SimWorld::from_snapshot(base, job.level.clone())
        .unwrap_or_else(|error| panic!("the base: {error}"));
    let mut history = Vec::new();
    let mut last = (**base).clone();
    for tick in base.tick + 1..=job.to {
        let own = job
            .own
            .iter()
            .find(|(at, ..)| *at == tick)
            .map(|(_, command, lag)| (*command, *lag));
        let input = super::rebase::tick_input(&job.others, job.seat, own);
        last = step(
            &mut world,
            tick,
            &input,
            job.rate.msec(tick),
            StepReason::Predict,
        );
        if let Some(id) = job.own_id
            && let Some(entity) = last.get(id)
        {
            let comp_hash = sim::components::hash_entity_sections(
                &last.mod_components,
                id,
                &job.predicted_motion_mods,
            );
            history.push(OwnTick {
                tick,
                spot: Spot::default(),
                state: *entity,
                bolts: Bolts::of(&last),
                components: comp_hash,
            });
        }
    }
    (history, last.hash())
}

/// What a rewind left: this seat's body and bolts, the world's hash, and
/// the ticks it made whole.
fn made(done: &mut Done) -> (Vec<OwnTick>, sim::SnapshotHash, Vec<u64>) {
    let hash = done.live.world.snapshot().hash();
    let whole = done
        .snapshots
        .iter()
        .map(|made| made.snapshot.tick)
        .collect();
    (done.history.clone(), hash, whole)
}

pub fn probes() -> Probes {
    let mut probes = Probes::default();
    let (level, base) = authority();
    let base = Arc::new(base);
    let bolts = Bolts::of(&base);
    probes.check(
        "rewind base",
        "the base has seat 0's body and its bolts in flight",
        base.body(Seat(0)).is_some() && bolts.players + bolts.creatures > 0,
        format!(
            "tick {}: seat 0's body {:?}, bolts in flight {} (players') and {} (others')",
            base.tick,
            base.body(Seat(0)).map(|entity| entity.id),
            bolts.players,
            bolts.creatures
        ),
    );
    let reference = job(&base, &level, 0, 1);
    let (direct_history, direct_hash) = direct(&reference);
    let mut results = Vec::new();
    for (name, full_from) in [
        ("every tick whole", 0),
        ("the last two whole", base.tick + DEPTH - 1),
        ("from the middle on whole", base.tick + DEPTH / 2),
        ("none whole", u64::MAX),
    ] {
        let done = run(job(&base, &level, full_from, 1));
        let Some(mut done) = done else {
            probes.check(
                &format!("rewind: {name}"),
                "the job is made",
                false,
                "the base did not restore".into(),
            );
            continue;
        };
        let (history, hash, whole) = made(&mut done);
        let expected_whole: Vec<u64> = (base.tick + 1..=base.tick + DEPTH)
            .filter(|tick| *tick >= full_from)
            .collect();
        probes.check(
            &format!("rewind: {name}"),
            "this seat's body and the bolts at every tick, and the world it ends in, as when stepped directly; whole snapshots for the ticks asked",
            history == direct_history && hash == direct_hash && whole == expected_whole,
            format!(
                "{} ticks of history ({} directly), the same: {}; the world {} ({} directly); {} whole (asked {})",
                history.len(),
                direct_history.len(),
                history == direct_history,
                hash.short(),
                direct_hash.short(),
                whole.len(),
                expected_whole.len()
            ),
        );
        results.push(hash);
    }

    // On the thread: the same, job after job.
    let mut rebaser = Rebaser::new(RebaseOn::Thread);
    let mut same = 0;
    let rounds = 4;
    for round in 0..rounds {
        rebaser.start(job(&base, &level, base.tick + 2 + round, 10 + round));
        let result = rebaser.wait();
        if let Some(Some(mut done)) = result {
            let (history, hash, _) = made(&mut done);
            if done.generation == 10 + round && history == direct_history && hash == direct_hash {
                same += 1;
            }
        }
    }
    probes.check(
        "rewind on its thread",
        "each job made on the rewinder's thread is the same as in the caller, its generation kept",
        same == rounds && !rebaser.lost,
        format!(
            "{same} of {rounds} the same; the thread lost: {}",
            rebaser.lost
        ),
    );

    // A snapshot that does not restore in the job's level fails the job,
    // on the thread too, and the thread goes on.
    let mut wrong = job(&base, &level, 0, 20);
    wrong.level = Level::arena();
    let caller = run(wrong);
    let mut wrong = job(&base, &level, 0, 21);
    wrong.level = Level::arena();
    rebaser.start(wrong);
    let threaded = rebaser.wait();
    rebaser.start(job(&base, &level, 0, 22));
    let after = rebaser.wait();
    let after_same = matches!(&after, Some(Some(done)) if done.generation == 22);
    probes.check(
        "rewind of a snapshot of another level",
        "fails in the caller and on the thread (no world), and the thread makes the next job",
        caller.is_none() && matches!(threaded, Some(None)) && after_same && !rebaser.lost,
        format!(
            "in the caller: failed {}; on the thread: failed {}; the next job made: {after_same}; the thread lost: {}",
            caller.is_none(),
            matches!(threaded, Some(None)),
            rebaser.lost
        ),
    );
    probes.extend(beside(&base, &level));
    probes.extend(dying(&base, &level, &direct_history, direct_hash));
    probes.check(
        "rewinds agree",
        "every way of making the rewind ends in one world",
        results.windows(2).all(|pair| pair[0] == pair[1]),
        format!("{} ways", results.len()),
    );
    probes
}

/// The live world's ticks beside the frames, on the thread and in the
/// caller, against stepping them directly.
fn beside(base: &Arc<Snapshot>, level: &Level) -> Probes {
    let mut probes = Probes::default();
    let ticks: Vec<(u64, TickInput, u32)> = (base.tick + 1..=base.tick + DEPTH)
        .map(|tick| {
            let mut input = TickInput::default();
            input.insert(Seat(0), firing());
            (tick, input, TickRate::default().msec(tick))
        })
        .collect();
    let world = || {
        Box::new(
            SimWorld::from_snapshot(base, level.clone())
                .unwrap_or_else(|error| panic!("the base: {error}")),
        )
    };
    let mut direct = world();
    let expected: Vec<sim::SnapshotHash> = ticks
        .iter()
        .map(|(tick, input, msec)| {
            step(&mut direct, *tick, input, *msec, StepReason::Predict).hash()
        })
        .collect();
    for on in [RebaseOn::Caller, RebaseOn::Thread] {
        let mut beside = Beside::new(on);
        let nothing = beside.land().is_none();
        let mut live = Some(Live::alone(world()));
        let mut hashes = Vec::new();
        let mut landings = 0;
        // Three ticks a frame, the last frame one.
        for chunk in ticks.chunks(3) {
            beside.send(Steps {
                generation: 7,
                live: live.take().expect("home"),
                ticks: chunk.to_vec(),
                die: false,
            });
            let away = beside.away();
            if let Some(stepped) = beside.land() {
                landings += usize::from(away && stepped.generation == 7);
                hashes.extend(stepped.snapshots.iter().map(|made| made.snapshot.hash()));
                live = Some(stepped.live);
            }
        }
        let again = beside.land().is_none();
        probes.check(
            &format!("live steps beside the frames ({on:?})"),
            "every tick's snapshot as stepped directly, each job landing once, nothing to land with none away",
            hashes == expected
                && landings == ticks.chunks(3).count()
                && nothing
                && again
                && !beside.lost,
            format!(
                "{} of {} ticks the same, {landings} landings of {} jobs; nothing before: {nothing}, after: {again}; the thread lost: {}",
                hashes.iter().zip(&expected).filter(|(a, b)| a == b).count(),
                expected.len(),
                ticks.chunks(3).count(),
                beside.lost
            ),
        );
    }
    probes
}

/// Threads that die with their jobs: the rewinder's and the stepper's.
fn dying(
    base: &Arc<Snapshot>,
    level: &Level,
    direct_history: &[OwnTick],
    direct_hash: sim::SnapshotHash,
) -> Probes {
    let mut probes = Probes::default();
    let mut rebaser = Rebaser::new(RebaseOn::Thread);
    let mut dies = job(base, level, 0, 30);
    dies.die = true;
    rebaser.start(dies);
    let died = rebaser.wait();
    rebaser.start(job(base, level, 0, 31));
    let after = rebaser.wait();
    let same = match after {
        Some(Some(mut done)) => {
            let (history, hash, _) = made(&mut done);
            done.generation == 31 && history == direct_history && hash == direct_hash
        }
        _ => false,
    };
    probes.check(
        "rewind thread dies",
        "the job it dies with fails, and the next is made in the caller, the same as stepping directly",
        matches!(died, Some(None)) && rebaser.lost && same && !rebaser.busy(),
        format!(
            "the job it died with failed: {}; lost: {}; the next the same: {same}; busy after: {}",
            matches!(died, Some(None)),
            rebaser.lost,
            rebaser.busy()
        ),
    );

    let mut beside = Beside::new(RebaseOn::Thread);
    let world = || {
        Box::new(
            SimWorld::from_snapshot(base, level.clone())
                .unwrap_or_else(|error| panic!("the base: {error}")),
        )
    };
    let tick = base.tick + 1;
    let mut input = TickInput::default();
    input.insert(Seat(0), firing());
    let ticks = vec![(tick, input, TickRate::default().msec(tick))];
    beside.send(Steps {
        generation: 1,
        live: Live::alone(world()),
        ticks: ticks.clone(),
        die: true,
    });
    let lost_world = beside.land().is_none();
    beside.send(Steps {
        generation: 2,
        live: Live::alone(world()),
        ticks: ticks.clone(),
        die: false,
    });
    let again = beside.land();
    let mut direct = world();
    let expected = step(
        &mut direct,
        tick,
        &ticks[0].1,
        ticks[0].2,
        StepReason::Predict,
    )
    .hash();
    let same = again.as_ref().is_some_and(|stepped| {
        let first = stepped.snapshots.first();
        stepped.generation == 2 && first.map(|made| made.snapshot.hash()) == Some(expected)
    });
    probes.check(
        "step thread dies",
        "the steps it dies with come back as none (the world with them), and the next are stepped in the caller, the same as directly",
        lost_world && beside.lost && same && !beside.away(),
        format!(
            "came back as none: {lost_world}; lost: {}; the next the same: {same}; away after: {}",
            beside.lost,
            beside.away()
        ),
    );
    probes
}
