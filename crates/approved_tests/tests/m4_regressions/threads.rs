//! The cells of a universe step side by side on a few threads. Which thread a
//! cell is on changes nothing in the game, and the universe always knows in
//! which cell everybody is.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use bevy_ecs::prelude::{Res, Schedule};
use sim::inventory::PARTY;
use sim::rng::SimRng;
use sim::script::party::Npc;
use sim::script::xp::SWITCHED_OUT;
use sim::{CellId, Kind, Level, Seat, SimId, StagePlugin, Universe, UniversePartyView};

use crate::ids::enter;
use crate::{
    A, B, C, avatar, commoner, edit, load, move_over, save, shot, step, universe, with_module,
};

const D: CellId = CellId(3);
const CELLS: [CellId; 4] = [A, B, C, D];
/// How long a cell waits for another one before the test fails.
const PATIENCE: Duration = Duration::from_secs(20);

/// Notes on which thread each cell steps, and panics in the cell `fails`. The
/// first cell of `waits` stands still until the second one has stepped as often.
#[derive(Clone, Default)]
struct Watcher {
    seen: Arc<Mutex<Vec<(CellId, ThreadId)>>>,
    fails: Arc<Mutex<Option<CellId>>>,
    waits: Option<(CellId, CellId)>,
}

impl Watcher {
    /// How often `cell` has stepped.
    fn steps(&self, cell: CellId) -> usize {
        let seen = self.seen.lock().expect("no panic with the lock");
        seen.iter().filter(|(stepped, _)| *stepped == cell).count()
    }
}

impl StagePlugin for Watcher {
    fn register_systems(&self, schedule: &mut Schedule) {
        let watcher = self.clone();
        schedule.add_systems(move |view: Res<UniversePartyView>| {
            let cell = view.local_cell;
            let fails = *watcher.fails.lock().expect("no panic with the lock");
            assert_ne!(fails, Some(cell), "this cell is told to fail");
            let mut seen = watcher.seen.lock().expect("no panic with the lock");
            seen.push((cell, thread::current().id()));
            drop(seen);
            let Some((_, other)) = watcher.waits.filter(|(waits, _)| *waits == cell) else {
                return;
            };
            let began = Instant::now();
            while watcher.steps(other) < watcher.steps(cell) {
                assert!(began.elapsed() < PATIENCE, "no thread took {other:?}");
                thread::yield_now();
            }
        });
    }
}

/// A universe with all of [`CELLS`] that steps them on up to `threads` threads,
/// and what watches them.
fn watched(threads: usize) -> (Universe, Watcher) {
    watched_by(threads, Watcher::default())
}

fn watched_by(threads: usize, watcher: Watcher) -> (Universe, Watcher) {
    let mut plugins = approved_tests::stage_plugins().to_vec();
    plugins.push(Arc::new(watcher.clone()));
    let level = Level::arena().with_stage_plugins(plugins);
    let mut universe = universe(&CELLS.map(|cell| (cell, level.clone())), 1);
    universe.set_threads(threads);
    (universe, watcher)
}

/// Every cell steps once a tick, on no more threads than there may be. With one
/// thread, that is the thread of the caller.
#[test]
fn the_cells_step_on_the_threads_there_are() {
    const TICKS: u64 = 20;
    for threads in [1, 3, 8] {
        let (mut universe, watcher) = watched(threads);
        for tick in 1..=TICKS {
            step(&mut universe, tick);
        }
        for cell in CELLS {
            assert_eq!(watcher.steps(cell), TICKS as usize, "{threads}, {cell:?}");
        }
        let seen = watcher.seen.lock().expect("no panic with the lock");
        let used: HashSet<_> = seen.iter().map(|(_, thread)| *thread).collect();
        assert!(
            used.len() <= threads.min(CELLS.len()),
            "{threads}, {used:?}"
        );
        assert!(threads > 1 || used.contains(&thread::current().id()));
    }
}

/// With three threads, the first and the last cell belong to the same one. When
/// the first one takes long, another thread takes the last one.
#[test]
fn an_idle_thread_takes_a_waiting_cell() {
    let watcher = Watcher {
        waits: Some((A, D)),
        ..Watcher::default()
    };
    let (mut universe, watcher) = watched_by(3, watcher);
    for tick in 1..20 {
        step(&mut universe, tick);
    }
    assert_eq!(watcher.steps(A), watcher.steps(D));
}

/// When a cell panics, the caller hears of it and still has all the cells.
#[test]
fn a_panic_in_a_cell_reaches_the_caller() {
    for (threads, fails) in [(1, B), (4, A), (4, D)] {
        let (mut universe, watcher) = watched(threads);
        step(&mut universe, 1);
        *watcher.fails.lock().expect("no panic with the lock") = Some(fails);
        let caught = catch_unwind(AssertUnwindSafe(|| step(&mut universe, 2).tick));
        let why = caught.expect_err("the cell panics");
        let why = why.downcast_ref::<String>().expect("a message");
        assert!(why.contains("told to fail"), "{why}");
        assert_eq!(universe.active_cell_ids(), CELLS);
    }
}

/// The first player plays a companion in the same cell or in another one, also
/// after a load, until the companion is gone. The own character waits in its cell
/// meanwhile, and in TSL it is out of the area. The party's XP then goes back
/// once to what it was, although there are two cells.
#[test]
fn a_seat_is_found_where_it_plays() {
    const COMPANION: u8 = 3;
    for (game, waits, home) in [("k1", A, A), ("tsl", A, A), ("k1", A, B), ("tsl", B, A)] {
        let ground = with_module(&approved_tests::proving_ground(), |module| {
            module.game = game.into();
        });
        let mut universe = universe(&[A, B].map(|cell| (cell, ground.clone())), 1);
        let own = avatar(&mut universe, Seat(0));
        if waits != A {
            move_over(&mut universe, own, A, waits);
        }
        let other = commoner(&mut universe, home);
        universe.with_cell_script_state_mut(A, |state| {
            let companion = Npc {
                template: "n_common".into(),
                object: Some(other.0),
                kept: None,
                template_data: None,
            };
            state.party.available.insert(COMPANION, companion);
            state.party.switched = Some(COMPANION);
            state.xp = [(PARTY, 1_500), (SWITCHED_OUT, 1_000)].into();
        });
        let plays = |universe: &mut Universe, first: u64| {
            for tick in first..first + 4 {
                step(universe, tick);
            }
            let cell = universe.seat_cell(Seat(0)).expect("the seat has a body");
            let body = crate::snapshot(universe, cell).body(Seat(0)).map(|e| e.id);
            let state = universe.cell_script_state(cell).expect("an active cell");
            (cell, body, state.party.switched, state.xp[&PARTY])
        };
        let there = (home, Some(other), Some(COMPANION), 1_500);
        assert_eq!(plays(&mut universe, 1), there, "{game}, {home:?}");
        assert!(universe.demote_cell(waits).is_err(), "{game}, {home:?}");
        let mut universe = load(&save(&mut universe), &ground);
        assert_eq!(plays(&mut universe, 5), there, "{game}, {home:?}, loaded");
        edit(&mut universe, home, |cell| {
            cell.entities.retain(|entity| entity.id != other);
        });
        let back = (waits, Some(own), None, 1_000);
        assert_eq!(plays(&mut universe, 9), back, "{game}, {home:?}, gone");
    }
}

/// Which cells the characters and the shots are in, by the cells themselves.
fn look(universe: &mut Universe) -> (BTreeMap<SimId, CellId>, BTreeMap<Seat, CellId>) {
    let (mut entities, mut seats) = (BTreeMap::new(), BTreeMap::new());
    for cell in universe.active_cell_ids() {
        for entity in crate::snapshot(universe, cell).entities {
            entities.insert(entity.id, cell);
            if let Kind::Avatar(slot) = entity.kind {
                seats.insert(Seat(slot.0), cell);
            }
        }
    }
    (entities, seats)
}

/// The universe finds everybody after each tick while characters and shots
/// come, go and change cells, and while cells start, are stored and are loaded.
#[test]
fn the_universe_finds_everybody() {
    let level = approved_tests::proving_ground();
    for seed in 0..4 {
        let rng = &mut SimRng::new(seed, 11);
        let mut universe = universe(&CELLS.map(|cell| (cell, level.clone())), 2);
        let owner = avatar(&mut universe, Seat(0));
        let guest = avatar(&mut universe, Seat(1));
        let mut met = BTreeSet::new();
        for tick in 1..400 {
            let cells = universe.active_cell_ids();
            let mut any = |cells: &[CellId]| cells[rng.below(cells.len() as u32) as usize];
            let (from, to, one) = (any(&cells), any(&cells), any(&CELLS));
            match rng.below(9) {
                0 => {
                    let mut bolt = shot(owner, [0.0, 0.0, 40.0], [100.0, 0.0, 0.0]);
                    bolt.until_ms = tick * 8 + 40;
                    universe.spawn_bolt_in_cell(from, bolt);
                }
                1 => {
                    commoner(&mut universe, from);
                }
                2 => {
                    // There, and now and then back again before the next tick.
                    let home = universe.seat_cell(Seat(1)).expect("it is in a cell");
                    if home != to {
                        move_over(&mut universe, guest, home, to);
                        if rng.below(2) == 0 {
                            move_over(&mut universe, guest, to, home);
                        }
                    }
                }
                3 => edit(&mut universe, from, |cell| {
                    let last = cell.entities.iter().rposition(|entity| {
                        matches!(
                            entity.kind,
                            Kind::Object(sim::module::ObjectKind::Creature, _)
                        )
                    });
                    last.map(|last| cell.entities.remove(last));
                }),
                4 => {
                    // It is refused when a player is there or no other cell is.
                    let _ = universe.demote_cell(from);
                }
                5 => enter(&mut universe, one, level.clone()).expect("room for it"),
                6 if rng.below(8) == 0 => universe = load(&save(&mut universe), &level),
                _ => {}
            }
            step(&mut universe, tick);

            let (entities, seats) = look(&mut universe);
            met.extend(entities.keys().copied());
            for id in &met {
                let cell = entities.get(id).copied();
                assert_eq!(universe.entity_cell(*id), cell, "{id:?}, tick {tick}");
            }
            for seat in [0, 1].map(Seat) {
                let cell = seats.get(&seat).copied();
                assert_eq!(universe.seat_cell(seat), cell, "{seat:?}, tick {tick}");
            }
        }
        assert!(met.len() > 60, "only {} came by", met.len());
    }
}
