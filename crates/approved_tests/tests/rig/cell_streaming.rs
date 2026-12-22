//! The host side of a world with several cells: the thread that steps the
//! universe, and the policy that decides which cells are active.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use kjk_game::host_cells::{GameCells, KnownCell, LoadedCell, LoadsCells};
use kjk_game::stream_loader::CellKey;
use kjk_game::stream_policy::{
    CellApproachSample, CellKeepAlivePins, StreamPolicy, StreamPolicyAction, StreamPolicyConfig,
};
use kjk_game::universe_worker::{UniverseSlot, UniverseStepper};
use net::session::cells_msg::CellPlace;
use net::session::server::CellAbout;
use sim::hooks::{
    ComponentDescriptor, ComponentSize, ComponentSync, ComponentTick, HookKey, Hooks,
};
use sim::{CellFrame, CellId, Level, StepReason, TickInput, Universe, WorldConfig};
use universe_host::host::{CellChange, Cells, Used};

const BAD_TICK: u64 = 3;
const LAST_TICK: u64 = 6;

/// A mod's component whose tick panics in tick [`BAD_TICK`].
struct Faulty;

impl ComponentTick for Faulty {
    fn tick_component(
        &self,
        now_ms: u64,
        dt_ms: u32,
        _component: u16,
        _stride: u16,
        _rows: &mut [sim::hooks::ComponentRowMut],
        _deltas: &mut [sim::hooks::StatDelta],
    ) {
        assert!(now_ms < BAD_TICK * u64::from(dt_ms), "a broken mod");
    }
}

fn faulty_universe() -> Universe {
    let mut universe = Universe::new_multi_cell(
        3,
        CellId(0),
        CellFrame::at_units(CellId(0), [0; 3]),
        WorldConfig::one_seat(),
        Level::arena(),
    )
    .expect("the first cell");
    let mut hooks = Hooks {
        components: vec![ComponentDescriptor {
            mod_id: "test.faulty".into(),
            component_id: "row".into(),
            size: ComponentSize::Fixed(4),
            sync: ComponentSync::AllPeers,
            mod_index: 0,
            local_index: 0,
        }],
        ..Hooks::default()
    };
    let key = HookKey {
        priority: 0,
        mod_index: 0,
        entry: 0,
    };
    (hooks.component_tick.insert(key, Box::new(Faulty))).expect("a free key");
    let world = universe.cell_mut(CellId(0)).expect("active").sim_mut();
    let body = world.snapshot().entities[0].id;
    world.set_hooks(hooks);
    world.mod_components_mut().set(0, body, vec![0; 4]);
    universe
}

/// A tick that panics ends the wait for the ticks queued after it, and the
/// universe comes back to the host, which can step it again.
#[test]
fn a_tick_that_panics_returns_the_universe() {
    approved_tests::init_stage_plugins();
    for waits_first in [true, false] {
        let mut slot = UniverseSlot::new(faulty_universe(), BTreeMap::new());
        let mut stepper = UniverseStepper::new();
        stepper.check_in(&mut slot);
        for tick in 1..=LAST_TICK {
            stepper.queue_step(tick, TickInput::default(), 8, StepReason::Authority);
        }
        let mut stepped = Vec::new();
        if waits_first {
            stepped.extend(stepper.wait_all());
        }
        stepped.extend(stepper.check_out(&mut slot));
        assert_eq!(stepped.len() as u64, BAD_TICK - 1, "the ticks before it");
        assert!(slot.home(), "the universe is back");
        assert_eq!(stepper.take_errors().len(), 1, "one error is reported");

        // The host can go on with the same universe and the same thread.
        let world = slot.universe_mut().expect("home").cell_mut(CellId(0));
        (world.expect("active").sim_mut()).set_hooks(Hooks::default());
        stepper.check_in(&mut slot);
        let next = BAD_TICK + 1;
        stepper.queue_step(next, TickInput::default(), 8, StepReason::Authority);
        assert_eq!(stepper.check_out(&mut slot).len(), 1);
        assert!(slot.home());
    }
}

/// With all three places taken, a new cell sends one cell away and waits until
/// that cell is gone, however long that takes.
#[test]
fn one_new_cell_sends_one_cell_away() {
    let mut policy = StreamPolicy::new(StreamPolicyConfig::default());
    let key = |id: CellId| CellKey::record(&format!("cell{}", id.0));
    let sample = |id: u32, distance_to_seam_m: f32| CellApproachSample {
        cell_id: CellId(id),
        key: key(CellId(id)),
        distance_to_seam_m,
        mandatory_seam_reached: false,
        pins: CellKeepAlivePins::default(),
    };
    for id in 0..3 {
        policy.seed_active(CellId(id), key(CellId(id)), 0);
    }
    let new_cell = CellId(3);
    let samples = [
        sample(0, 1.0),
        sample(1, 5.0),
        sample(2, 9.0),
        sample(3, 1.0),
    ];
    policy.evaluate_tick(1, &samples);
    policy.notify_cpu_ready(new_cell);

    let demoted = |actions: &[StreamPolicyAction]| -> Vec<CellId> {
        (actions.iter())
            .filter_map(|action| match action {
                StreamPolicyAction::DemoteCell { cell_id } => Some(*cell_id),
                _ => None,
            })
            .collect()
    };
    let farthest = CellId(2);
    assert_eq!(demoted(&policy.evaluate_tick(2, &samples)), [farthest]);
    for tick in 3..40 {
        let actions = policy.evaluate_tick(tick, &samples);
        assert!(demoted(&actions).is_empty(), "tick {tick}: {actions:?}");
    }
    policy.notify_demoted(farthest);
    let actions = policy.evaluate_tick(40, &samples);
    let activated = StreamPolicyAction::ActivateCell {
        cell_id: new_cell,
        key: key(new_cell),
    };
    assert!(actions.contains(&activated), "{actions:?}");
    assert_eq!(policy.demotions(), 1);
}

const A: CellId = CellId(0);
const B: CellId = CellId(1);

/// Loads nothing by itself. The test says which cells are finished.
#[derive(Default)]
struct Loads {
    begun: Vec<CellId>,
    cancelled: Vec<CellId>,
    finished: Vec<(CellId, Result<LoadedCell, String>)>,
}

struct Loader(Arc<Mutex<Loads>>);

impl LoadsCells for Loader {
    fn begin(&mut self, cell: CellId, _: &CellKey) {
        self.0.lock().expect("one thread").begun.push(cell);
    }

    fn cancel(&mut self, cell: CellId) {
        self.0.lock().expect("one thread").cancelled.push(cell);
    }

    fn finished(&mut self) -> Vec<(CellId, Result<LoadedCell, String>)> {
        std::mem::take(&mut self.0.lock().expect("one thread").finished)
    }
}

/// The game's cells A and B, without a universe. A is active and the players
/// always need it.
struct Game {
    cells: GameCells,
    loads: Arc<Mutex<Loads>>,
    active: BTreeSet<CellId>,
    tick: u64,
}

impl Game {
    fn new() -> Game {
        let known = [A, B].map(|cell| {
            let known = KnownCell {
                key: CellKey::record(&format!("cell{}", cell.0)),
                frame: CellFrame::at_units(cell, [200 * cell.0 as i32, 0, 0]),
                about: CellAbout {
                    place: CellPlace::Record(format!("cell{}", cell.0)),
                    level: None,
                },
            };
            (cell, known)
        });
        let loads = Arc::new(Mutex::new(Loads::default()));
        let loader = Box::new(Loader(loads.clone()));
        let config = StreamPolicyConfig::default();
        Game {
            cells: GameCells::new(config, known.into(), &[A], loader),
            loads,
            active: [A].into(),
            tick: 0,
        }
    }

    /// Lets `ticks` ticks go by while a player needs B or not. Returns after how
    /// many of them B began to run or was stored.
    fn run(&mut self, ticks: u64, needs_b: bool) -> Option<u64> {
        let mut used = BTreeMap::from([(A, Used::default())]);
        used.extend(needs_b.then_some((B, Used::default())));
        let mut changed = None;
        for after in 1..=ticks {
            self.tick += 1;
            for change in self.cells.choose(self.tick, &used, &self.active) {
                let is_right = match &change {
                    CellChange::Activate(new) => new.cell == B && self.active.insert(B),
                    CellChange::Store(cell) => *cell == B && self.active.remove(&B),
                    CellChange::MoveOrigin { .. } => false,
                };
                assert!(is_right && changed.is_none(), "tick {}", self.tick);
                changed = Some(after);
            }
        }
        changed
    }

    /// The loader is done with B.
    fn finish(&mut self, works: bool) {
        let loaded = works.then(|| LoadedCell {
            level: Level::arena(),
            config: WorldConfig::one_seat(),
            digest: [1; 32],
        });
        let done = (B, loaded.ok_or_else(|| "no such file".to_string()));
        self.loads.lock().expect("one thread").finished.push(done);
    }

    /// How often B was loaded, and how often a load was cancelled.
    fn loads(&self) -> [usize; 2] {
        let loads = self.loads.lock().expect("one thread");
        assert!(
            loads
                .begun
                .iter()
                .chain(&loads.cancelled)
                .all(|cell| *cell == B)
        );
        [loads.begun.len(), loads.cancelled.len()]
    }
}

/// A cell is loaded when a player needs it, and it runs one tick after it is
/// loaded. It is stored when nobody has needed it for 750 ticks, which are 6
/// seconds. A player who comes back earlier finds it running.
#[test]
fn a_cell_runs_while_a_player_needs_it() {
    let mut game = Game::new();
    assert_eq!(game.run(50, false), None);
    assert_eq!(game.loads(), [0, 0]);
    assert_eq!(game.run(50, true), None);
    assert_eq!(game.loads(), [1, 0]);
    game.finish(true);
    assert_eq!(game.run(50, true), Some(1));

    let cooldown = StreamPolicyConfig::default().cooldown_ticks;
    for _ in 0..3 {
        assert_eq!(game.run(cooldown - 10, false), None, "it waits");
        assert_eq!(game.run(10, true), None, "it still runs");
    }
    assert_eq!(game.run(2 * cooldown, false), Some(cooldown + 1));
    assert_eq!(game.loads(), [1, 0]);

    // It is loaded again for the next player.
    game.run(1, true);
    game.finish(true);
    assert_eq!(game.run(5, true), Some(1));
    assert_eq!(game.loads(), [2, 0]);
}

/// A load that fails is not tried again. A load that nobody needs any more is
/// cancelled, and when it finishes all the same, the cell does not run.
#[test]
fn a_load_can_fail_or_come_too_late() {
    let mut game = Game::new();
    game.run(5, true);
    game.finish(false);
    assert_eq!(game.run(2_000, true), None);
    assert_eq!(game.loads(), [1, 0]);
    assert_eq!(*game.cells.broken(), BTreeSet::from([B]));

    let mut game = Game::new();
    game.run(5, true);
    assert_eq!(game.run(5, false), None);
    assert_eq!(game.loads(), [1, 1]);
    game.finish(true);
    assert_eq!(game.run(5, false), None);
    assert_eq!(game.run(5, true), None, "the late one was dropped");
    assert_eq!(game.loads(), [2, 1]);
    game.finish(true);
    assert_eq!(game.run(5, true), Some(1));
}
