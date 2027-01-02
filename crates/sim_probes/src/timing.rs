//! The step time of a world with mod hooks (`docs/wasm-host-findings.md`).
//! The approved test `phase2a3_wasm_timing` times the proving ground with a
//! crowd of characters (`crowd`), and `kjk sim rates --sith-bleed` times
//! Sith Bleed's lightsaber scene on a KOTOR 2 install.
//!
//! Each case runs in a world of its own from the same start snapshot with
//! the same inputs. A run steps every case once, and the next run steps
//! them in the reverse order, so that a slow moment of the machine falls on
//! every case alike. A run first steps `WARM_UP_SECONDS` of sim time
//! untimed, then times `Scene::ticks` steps. After its steps, each case
//! rewinds: its world goes back to the snapshot `rewind` ticks before the
//! end, and steps those ticks again as a prediction. The figures are the
//! medians over the runs.
//!
//! Only the step itself is timed (`SimWorld::advance_only`). The snapshot
//! a scene's input reads, the snapshot kept for the rewind and the end
//! hash are made outside the timed part. The clock is read only around
//! whole steps, never inside one, so the timing changes nothing in the
//! worlds it measures.
//!
//! A prediction runs four of the five hook sites not at all: the status
//! and damage hooks (`world::harm::hurt` and `world::objects` return at
//! once), the power hook (`scripts::scripts` runs only on the authority)
//! and the enemy tactic hook (`minds::think` runs only on the authority).
//! The lightsaber move hook runs in a prediction too, in `move_actors` and
//! `sabers::sabers`. The move-hook test in `phase2a3_wasm_timing` registers
//! one to measure its cost in a rewind.

use std::time::{Duration, Instant};

use crate::hooks::Hooks;
use crate::input::TickInput;
use crate::rate::TickRate;
use crate::snapshot::{Snapshot, SnapshotHash};
use crate::world::{Level, SimWorld, StepReason};

/// The sim time each run steps untimed before its timed steps, as
/// `kjk sim rates` does, so that the world's first ticks (its scripts and
/// caches starting) are not timed.
pub const WARM_UP_SECONDS: u64 = 1;

/// One case: its name, and the hooks each of its worlds gets.
pub struct Case<'a> {
    pub name: &'a str,
    pub hooks: &'a dyn Fn() -> Hooks,
}

/// Where a scene's input for the next tick comes from.
pub enum Input<'a> {
    /// From the tick's number alone. No snapshot is made during the steps.
    ByTick(&'a dyn Fn(u64) -> TickInput),
    /// From the snapshot of the last tick, made untimed before each step.
    BySnapshot(&'a dyn Fn(&Snapshot) -> TickInput),
}

/// What is timed: the start, the level, the inputs and how long.
pub struct Scene<'a> {
    pub level: &'a Level,
    pub start: &'a Snapshot,
    /// A new world at `start` in `level`. The hooks it starts with are
    /// replaced by each case's.
    pub world: &'a dyn Fn() -> SimWorld,
    pub rate: TickRate,
    /// The input of each tick.
    pub input: Input<'a>,
    /// The ticks each run times, after the warm-up.
    pub ticks: u64,
    /// The ticks a rewind steps again.
    pub rewind: u64,
}

/// The medians of one case over the runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Timed {
    pub name: String,
    /// Microseconds per step, the step alone.
    pub step_us: f64,
    /// Microseconds per rewind: the restore and `Scene::rewind` steps.
    pub rewind_us: f64,
    /// The hash of the last snapshot. It is the same in every run.
    pub end: SnapshotHash,
}

/// What one run of one case measured.
struct Run {
    step_us: f64,
    rewind_us: f64,
    end: SnapshotHash,
}

/// Steps `world` from `tick - 1` to `tick` with `input`, as `step` does
/// but with no snapshot, and returns how long the step took.
fn timed_step(
    world: &mut SimWorld,
    tick: u64,
    input: &TickInput,
    rate: TickRate,
    reason: StepReason,
) -> Duration {
    let started = Instant::now();
    world.advance_only(tick, input, rate.msec(tick), reason);
    started.elapsed()
}

/// Steps `scene` once with `hooks`, then rewinds once.
fn run(scene: &Scene, hooks: Hooks) -> Run {
    let mut world = (scene.world)();
    world.set_hooks(hooks);
    let warm = u64::from(scene.rate.hz()) * WARM_UP_SECONDS;
    let rewind_from = warm + scene.ticks.saturating_sub(scene.rewind);
    let mut kept = None;
    let mut inputs = Vec::with_capacity(scene.ticks as usize);
    let mut stepping = Duration::ZERO;
    let mut last = scene.start.clone();
    let first = scene.start.tick + 1;
    for done in 0..warm + scene.ticks {
        let tick = first + done;
        if done == rewind_from {
            kept = Some(world.snapshot());
        }
        let input = match &scene.input {
            Input::ByTick(input) => input(tick),
            Input::BySnapshot(input) => {
                if done > 0 {
                    last = world.snapshot();
                }
                input(&last)
            }
        };
        let took = timed_step(&mut world, tick, &input, scene.rate, StepReason::Authority);
        if done >= warm {
            stepping += took;
        }
        inputs.push(input);
    }
    let step_us = stepping.as_secs_f64() * 1e6 / scene.ticks.max(1) as f64;
    let end = world.snapshot().hash();
    let kept = kept.unwrap_or_else(|| world.snapshot());
    let started = Instant::now();
    world
        .restore_from(&kept, scene.level)
        .unwrap_or_else(|error| panic!("the rewind's snapshot: {error}"));
    for (at, input) in inputs.iter().enumerate().skip(rewind_from as usize) {
        let tick = first + at as u64;
        world.advance_only(tick, input, scene.rate.msec(tick), StepReason::Predict);
    }
    let rewind_us = started.elapsed().as_secs_f64() * 1e6;
    Run {
        step_us,
        rewind_us,
        end,
    }
}

/// The proving ground (`determinism::proving_ground`) with `count`
/// characters: 4 players at the entry and `count - 4` creatures on a grid
/// 0.5 m apart in the half of the room the players arrive in. The level and
/// its start, after which no character is added.
///
/// In a fight the creatures are hostile Jedi with lightsabers, and the
/// players are Jedi who cannot die. Otherwise the creatures are neutral
/// soldiers. Every character starts with one lasting icon effect
/// (`Modifies::Icon`) of the power row `row` that never ends. An icon effect
/// changes no stats on its own, and `Modifies::Icon` is in `MOD_MODIFIES`, so
/// a status hook's edits to the slot are written back when the step settles. A
/// status hook therefore runs once for each character in each step, and a
/// damage hook that looks for the row finds it on every target.
pub fn crowd(count: u32, fight: bool, row: u16) -> (Level, Snapshot) {
    use crate::combat::Sheet;
    use crate::combat::effects::{self, Lasting, Modifies};
    use crate::combat::sheet::{factions, flags};
    use crate::module::{ObjectData, Placement};

    let seats = 4u8;
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().expect("the proving ground has a module")).clone();
    if fight {
        data.repute = crate::module::Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    }
    let creature = |n: usize, at: [f32; 3]| {
        let mut sheet = if fight {
            Sheet::dev_jedi()
        } else {
            Sheet::dev_soldier()
        };
        sheet.faction = if fight {
            factions::HOSTILE_1
        } else {
            factions::NEUTRAL
        };
        let tag = format!("crowd_{n}");
        Placement::Own(ObjectData {
            sheet: Some(sheet),
            template: "crowd".to_string(),
            ..ObjectData::bare(crate::module::ObjectKind::Creature, &tag, at)
        })
    };
    // The cells of the arrival half from -5.5 m to -0.5 m along the room
    // and from -2.5 m to 5.5 m across it, which keeps them off the ramp and
    // the wedge. The cells within 1.2 m of the entry, at -4 m along the
    // room, are left out, because the players stand there.
    let cells =
        (0..11).flat_map(|i| (0..17).map(move |j| (-5.5 + 0.5 * i as f32, -2.5 + 0.5 * j as f32)));
    let free = cells.filter(|(x, y)| (x + 4.0) * (x + 4.0) + y * y > 1.2 * 1.2);
    let wanted = count.saturating_sub(u32::from(seats)) as usize;
    data.placements.extend(
        free.take(wanted)
            .enumerate()
            .map(|(n, (x, y))| creature(n, crate::determinism::ground_point(x, y, 0.0))),
    );
    let nav = crate::party_fights_probes::ground_nav(&ground);
    // A lightsaber move needs animations, which the proving ground's
    // stand-in table lacks. The duels' made-up animations have them.
    let ground = if fight {
        let anims = crate::trace::duels::duel_anims(&crate::trace::duels::Missing::None)
            .expect("the duels' animations");
        Level::new(
            "crowd",
            ground.collision().clone(),
            std::sync::Arc::new(anims),
        )
    } else {
        ground
    };
    // The level has no scripts, so the creatures pick their own foes.
    let level = ground.with_module(data).with_nav(nav);
    let mut sheet = Sheet::dev_jedi();
    if fight {
        sheet.flags |= flags::IMMORTAL;
    }
    let config = crate::WorldConfig {
        seats,
        sheet,
        ..crate::WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level.clone()).expect("the crowd's world");
    let mut start = world.snapshot();
    let characters = start
        .entities
        .iter()
        .filter(|e| e.fighter.is_some())
        .count();
    assert_eq!(
        characters, count as usize,
        "the crowd has {characters} characters"
    );
    for fighter in start.entities.iter_mut().filter_map(|e| e.fighter.as_mut()) {
        let lasting = Lasting {
            modifies: Modifies::Icon,
            amount: 0,
            of: 0,
            until: u64::MAX,
            spell: row,
            by: 0,
            id: 0,
            at: 0,
            third: 0,
            subtype: Default::default(),
        };
        effects::add(fighter, lasting, 0);
    }
    (level, start)
}

/// The head of a Markdown table of `rows`, for rewinds of `rewind` ticks.
pub fn header(rewind: u64) -> String {
    format!(
        "| characters | case | step µs | added | rewind of {rewind} ticks µs | added |\n\
         |---|---|---|---|---|---|\n"
    )
}

/// The Markdown rows of `timed` for a scene of `characters` characters:
/// each case's step and rewind times, and how much each adds to the first
/// case's, in percent.
pub fn rows(characters: usize, timed: &[Timed]) -> String {
    let Some(first) = timed.first() else {
        return String::new();
    };
    let more = |with: f64, without: f64| 100.0 * (with - without) / without;
    timed
        .iter()
        .map(|case| {
            format!(
                "| {characters} | {} | {:.1} | {:+.1}% | {:.0} | {:+.1}% |\n",
                case.name,
                case.step_us,
                more(case.step_us, first.step_us),
                case.rewind_us,
                more(case.rewind_us, first.rewind_us)
            )
        })
        .collect()
}

/// The median of `values`.
pub fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    match values.len() {
        0 => f64::NAN,
        n if n % 2 == 1 => values[n / 2],
        n => (values[n / 2 - 1] + values[n / 2]) / 2.0,
    }
}

/// Times each of `cases` on `scene` in `runs` runs, alternating the order
/// of the cases from one run to the next. A `runs` of 0 counts as 1. A case
/// whose end hash differs between two of its runs panics, because its hooks
/// then made the world differ.
pub fn time(scene: &Scene, cases: &[Case], runs: usize) -> Vec<Timed> {
    let mut measured: Vec<Vec<Run>> = cases.iter().map(|_| Vec::new()).collect();
    for round in 0..runs.max(1) {
        let order: Vec<usize> = if round % 2 == 0 {
            (0..cases.len()).collect()
        } else {
            (0..cases.len()).rev().collect()
        };
        for at in order {
            measured[at].push(run(scene, (cases[at].hooks)()));
        }
    }
    cases
        .iter()
        .zip(measured)
        .map(|(case, runs)| {
            let end = runs[0].end;
            assert!(
                runs.iter().all(|run| run.end == end),
                "the case {} ended with different hashes in its runs",
                case.name
            );
            let mut steps: Vec<f64> = runs.iter().map(|run| run.step_us).collect();
            let mut rewinds: Vec<f64> = runs.iter().map(|run| run.rewind_us).collect();
            Timed {
                name: case.name.to_string(),
                step_us: median(&mut steps),
                rewind_us: median(&mut rewinds),
                end,
            }
        })
        .collect()
}
