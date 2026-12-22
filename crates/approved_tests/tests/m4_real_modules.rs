//! Cells with real modules of both games, in real-time mode and in Classic
//! mode. A module whose game is not installed is left out, and the test says so.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sim::action::{Action, ArenaOrder, CheatOrder, ObjectIndex};
use sim::combat::Fighter;
use sim::module::{ObjectKind, Placement};
use sim::rng::SimRng;
use sim::script::State;
use sim::script::dialogue::Pick;
use sim::{
    CellId, CellWorld, Command, Level, Seat, SimWorld, Snapshot, StepReason, TickInput, TickRate,
    Universe, WorldConfig, buttons,
};
use vfs::Game;

const MODULES: [(Game, &str); 4] = [
    (Game::Kotor1, "end_m01aa"),
    (Game::Kotor1, "tar_m02aa"),
    (Game::Kotor2, "101per"),
    (Game::Kotor2, "401dxn"),
];

/// A module as a new game enters it.
struct Start {
    name: &'static str,
    snapshot: Snapshot,
    scripts: State,
    level: Level,
}

impl Start {
    fn of(discovery: &vfs::Discovery, game: Game, name: &'static str) -> Result<Self, String> {
        let source = approved_tests::module_source(discovery, game, name)?;
        let request = session::Request::new(game.key(), name, None, 1);
        let anims = Arc::new(sim::motion::AnimTable::stand_in());
        let mut plan = session::plan(&source, &request, anims).expect("it plans");
        plan.level = plan.level.with_combat_modes(approved_tests::combat_modes());
        let mut world =
            SimWorld::new(WorldConfig::one_seat(), approved_tests::arena()).expect("a first world");
        plan.commit(&mut world).expect("it installs");
        Ok(Self {
            name,
            snapshot: world.snapshot(),
            scripts: world.script_state().clone(),
            level: world.level().clone(),
        })
    }

    fn cell(&self) -> CellWorld {
        let mut world =
            SimWorld::from_snapshot(&self.snapshot, self.level.clone()).expect("a world");
        world.set_script_state(self.scripts.clone());
        CellWorld::from_sim(CellId::ROOT, world)
    }
}

/// Calls `check` with every module, first for real-time mode (`false`) and then
/// for Classic mode (`true`).
fn in_every_module(mut check: impl FnMut(&Start, bool)) {
    approved_tests::init_stage_plugins();
    let discovery = approved_tests::discovery();
    for (game, name) in MODULES {
        match Start::of(&discovery, game, name) {
            Ok(start) => {
                for classic in [false, true] {
                    check(&start, classic);
                }
            }
            Err(why) => println!("{name} skipped: {why}"),
        }
    }
}

fn switch_mode(input: &mut TickInput, classic: bool) {
    let mode = Action::SetModMode {
        mod_index: combat_rtwp::MOD_INDEX,
        active: classic,
    };
    input.act(Seat(0), mode);
}

/// What seat 0 does in `tick`: it walks in a circle, uses what it faces now
/// and then, and strikes now and then.
fn walk(tick: u64, classic: bool) -> TickInput {
    let mut input = TickInput::default();
    if tick == 1 && classic {
        switch_mode(&mut input, classic);
    }
    let mut held = 0;
    if tick % 97 < 5 {
        held |= buttons::USE;
    }
    if tick % 211 < 20 {
        held |= buttons::ATTACK;
    }
    input.insert(
        Seat(0),
        Command {
            angles: sim::moves::view_angles(0.0, (tick % 2_000) as f32 * 0.18),
            forward: if tick % 400 < 300 { 127 } else { 0 },
            buttons: held,
            ..Command::default()
        },
    );
    input
}

/// What a restless player does in `tick`. It holds random keys for a while,
/// sends nothing in some ticks, and does random things to random objects. It
/// cannot die, and it calls up creatures of the module to fight.
fn rush(tick: u64, classic: bool, level: &Level) -> TickInput {
    let mut input = TickInput::default();
    if tick == 1 {
        switch_mode(&mut input, classic);
        let allowed = CheatOrder::Policy(sim::cheats::Rule::Host);
        input.act(Seat(0), Action::Cheat(allowed));
        input.act(Seat(0), Action::Arena(ArenaOrder::God));
    }
    let held = &mut SimRng::new(tick / 16, 1);
    let now = &mut SimRng::new(tick, 2);
    let stance = &mut SimRng::new(tick / 256, 3);
    if now.below(12) != 0 {
        let mut way = || [-127, 0, 0, 127][held.below(4) as usize];
        let (forward, right, up) = (way(), way(), way());
        let strike = [buttons::ATTACK, 0][held.below(2) as usize];
        let command = Command {
            angles: sim::moves::view_angles(0.0, stance.below(360) as f32),
            forward,
            right,
            up,
            buttons: strike | 1 << held.below(16),
            holds: 1 << held.below(9),
            weapon: stance.below(4) as u8,
            force: held.below(20) as u16,
            ..Command::default()
        };
        input.insert(Seat(0), command);
    }
    if now.below(8) == 0 {
        let module = level.module().expect("a module");
        let foes: Vec<&String> = (module.placements.iter())
            .filter_map(|placement| match placement {
                Placement::Template { template, .. } => Some(template),
                Placement::Own(data) => {
                    (data.kind == ObjectKind::Creature).then_some(&data.template)
                }
            })
            .collect();
        let foe = foes.get(now.below(foes.len().max(1) as u32) as usize);
        let object = now.below(module.placements.len().max(1) as u32) as ObjectIndex;
        let action = match now.below(12) {
            0..3 => foe.map(|foe| Action::Arena(ArenaOrder::Spawn(foe.to_string()))),
            3 => Some(Action::SwitchWeapons),
            4 => Some(Action::Holster),
            5 => Some(Action::Open(object)),
            6 => Some(Action::Bash(object)),
            7 => Some(Action::Unlock {
                object,
                spike: None,
            }),
            8 => Some(Action::Solo(now.below(2) == 0)),
            9 => Some(Action::Break),
            _ => Some(Action::NextFeat { hand: 0 }),
        };
        if let Some(action) = action {
            input.act(Seat(0), action);
        }
    }
    if tick.is_multiple_of(16) {
        input.act(Seat(0), Action::Resume);
        input.act(Seat(0), Action::DialogPick(Pick::Skip));
        input.act(Seat(0), Action::DialogPick(Pick::Reply(0)));
    }
    input
}

/// How many characters of `snapshot` are as `is` asks.
fn count(snapshot: &Snapshot, is: impl Fn(&Fighter) -> bool) -> usize {
    let fighters = snapshot.entities.iter();
    let fighters = fighters.filter_map(|entity| entity.fighter.as_ref());
    fighters.filter(|fighter| is(fighter)).count()
}

/// How many characters lost health between two snapshots.
fn wounds(before: &Snapshot, after: &Snapshot) -> usize {
    let health = |snapshot: &Snapshot| -> BTreeMap<_, _> {
        let entities = snapshot.entities.iter();
        entities
            .filter_map(|entity| Some((entity.id, entity.fighter?.hp)))
            .collect()
    };
    let before = health(before);
    let after = health(after).into_iter();
    after
        .filter(|(id, hp)| before.get(id).is_some_and(|old| hp < old))
        .count()
}

/// Two cells do the same ticks. One of them does each tick twice. The first
/// time it does something else, and then it goes back. Both cells have to be
/// the same after every tick.
fn do_ticks_again(ticks: u64) {
    in_every_module(|start, classic| {
        let [mut once, mut twice] = [start.cell(), start.cell()];
        let mode = if classic { "Classic" } else { "real-time" };
        let [mut keeping, mut going_back] = [Duration::ZERO; 2];
        let [mut wounded, mut fighting] = [0; 2];
        for tick in 1..=ticks {
            let at = start.snapshot.tick + tick;
            let msec = TickRate::default().msec(tick);
            let go = |cell: &mut CellWorld, input: &TickInput| {
                cell.step(at, input, msec, StepReason::Authority).hash()
            };

            let campaign = twice.extract_campaign();
            // A universe has this snapshot from the tick before.
            twice.shared_snapshot();
            let begin = Instant::now();
            let point = twice.rewind_point(at);
            keeping += begin.elapsed();
            let mut other = rush(tick + 137, classic, &start.level);
            if tick.is_multiple_of(50) {
                switch_mode(&mut other, !classic);
            }
            go(&mut twice, &other);
            let begin = Instant::now();
            twice.rewind(point, &campaign, &campaign);
            going_back += begin.elapsed();

            let input = rush(tick, classic, &start.level);
            let context = format!("{} in {mode} mode, tick {tick}", start.name);
            let before = once.shared_snapshot();
            assert_eq!(go(&mut once, &input), go(&mut twice, &input), "{context}");
            let after = once.shared_snapshot();
            wounded += wounds(&before, &after);
            fighting = fighting.max(count(&after, |who| who.combat_until > after.time_ms));
            let scripts = [&once, &twice].map(|cell| cell.sim().script_state());
            assert!(scripts[0] == scripts[1], "the scripts of {context}");
            let told = [&mut once, &mut twice].map(CellWorld::take_notices);
            assert_eq!(told[0], told[1], "the notices of {context}");
        }
        let mean = |time: Duration| time.as_secs_f64() * 1e6 / ticks as f64;
        let end = once.snapshot();
        println!(
            "{} {mode}: {ticks} ticks done again in {} ms of game time, up to {fighting} \
             characters in a fight, {wounded} wounds, {} characters alive and {} dead. \
             {:.1} us to keep a cell, {:.1} us to go back",
            start.name,
            end.time_ms - start.snapshot.time_ms,
            count(&end, Fighter::alive),
            count(&end, |fighter| !fighter.alive()),
            mean(keeping),
            mean(going_back),
        );
    });
}

/// A cell that goes back and does its tick again ends like a cell that did the
/// tick once. A universe needs this when two cells take the same thing.
#[test]
fn a_tick_done_again_ends_the_same() {
    do_ticks_again(1_000);
}

#[test]
#[ignore = "takes minutes"]
fn many_ticks_done_again_end_the_same() {
    do_ticks_again(20_000);
}

/// The step time and the final hash of a universe with one cell. Run it on two
/// commits and compare what it prints.
#[test]
#[ignore = "prints times and asserts nothing"]
fn one_cell_step_times() {
    const TICKS: u64 = 5_000;
    const RUNS: usize = 5;
    in_every_module(|start, classic| {
        let mut runs = [(); RUNS].map(|()| {
            let mut universe = Universe::from_single_cell(start.cell(), 1);
            let mut hash = None;
            let begin = Instant::now();
            for tick in 1..=TICKS {
                let input = walk(tick, classic);
                let msec = TickRate::default().msec(tick);
                let at = start.snapshot.tick + tick;
                let step = universe.step(at, &input, msec, StepReason::Authority);
                hash = Some(step.universe_hash);
            }
            (begin.elapsed().as_secs_f64() * 1e6 / TICKS as f64, hash)
        });
        runs.sort_by(|one, other| one.0.total_cmp(&other.0));
        println!(
            "{} {} least {:.1} us, middle {:.1} us, hash {}",
            start.name,
            if classic { "classic " } else { "realtime" },
            runs[0].0,
            runs[RUNS / 2].0,
            runs[0].1.expect("it took steps"),
        );
        assert!(
            runs.iter().all(|run| run.1 == runs[0].1),
            "every run ends the same"
        );
    });
}
