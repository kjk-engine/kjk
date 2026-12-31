//! The host side of a world with several cells: the thread that steps the
//! universe, and the policy that decides which cells are active.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use kjk_game::host_cells::{GameCells, KnownCell, LoadedCell, LoadsCells};
use kjk_game::stream_loader::CellKey;
use kjk_game::stream_policy::{
    CellApproachSample, CellKeepAlivePins, StreamPolicy, StreamPolicyAction, StreamPolicyConfig,
};
use kjk_game::universe_worker::{Tried, UniverseSlot, UniverseStepper};
use net::NetTime;
use net::session::cells_msg::CellPlace;
use net::session::msg::LevelRequest;
use net::session::probes::config_of;
use net::session::server::{CellAbout, Server};
use sim::hooks::{
    ComponentDescriptor, ComponentSize, ComponentSync, ComponentTick, HookKey, Hooks,
};
use sim::interest::AddedInterest;
use sim::motion::AnimTable;
use sim::{CellFrame, CellId, Kind, Level, Seat, StepReason, TickInput, Universe, WorldConfig};
use universe_host::host::{CellChange, Cells, HostEvent, UniverseHost, Used};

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
            stepped.extend(stepper.wait_all(&mut slot));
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

/// The host has the level of each active cell, and of no other one. The level
/// goes when its cell is stored, and never comes when a cell cannot be activated.
#[test]
fn the_host_keeps_only_the_levels_of_active_cells() {
    approved_tests::init_stage_plugins();
    let config = WorldConfig::one_seat();
    let level = |name: u32| {
        let floor = Arc::new(collision::BoxWorld::floor(100.0, 0.0, 1.0));
        Level::new(
            &format!("level{name}"),
            floor,
            Arc::new(AnimTable::stand_in()),
        )
    };
    let first = CellId(0);
    let place = CellFrame::at_units(first, [0; 3]);
    let universe = Universe::new_multi_cell(3, first, place, config, level(0)).expect("a cell");
    let mut slot = UniverseSlot::new(universe, BTreeMap::from([(first, level(0))]));
    let mut stepper = UniverseStepper::new();
    stepper.check_in(&mut slot);
    let mut tick = 0;
    for (activated, demoted, errors, kept) in [
        (
            vec![(1, 1), (2, 2)],
            vec![],
            vec![],
            vec![(0, 0), (1, 1), (2, 2)],
        ),
        // There is no room for a fourth cell.
        (
            vec![(3, 3)],
            vec![],
            vec![(3, Tried::Activate)],
            vec![(0, 0), (1, 1), (2, 2)],
        ),
        // A cell that is active already keeps its level.
        (vec![(1, 9)], vec![], vec![], vec![(0, 0), (1, 1), (2, 2)]),
        // The players are in cell 0, and cell 7 does not exist.
        (
            vec![],
            vec![0, 1, 7],
            vec![(0, Tried::Store), (7, Tried::Store)],
            vec![(0, 0), (2, 2)],
        ),
        // A cell comes back before the host hears that it was gone.
        (vec![], vec![2], vec![], vec![(0, 0)]),
        (vec![(2, 5)], vec![], vec![], vec![(0, 0), (2, 5)]),
    ] {
        for id in &demoted {
            stepper.queue_demote_cell(CellId(*id));
        }
        for (id, name) in activated {
            let place = CellFrame::at_units(CellId(id), [id as i32 * 200, 0, 0]);
            stepper.queue_activate_cell(CellId(id), place, level(name), config, [0; 32]);
        }
        tick += 1;
        stepper.queue_step(tick, TickInput::default(), 8, StepReason::Authority);
        assert_eq!(stepper.wait_all(&mut slot).len(), 1);
        let failed = stepper.take_errors().into_iter();
        let failed: Vec<_> = failed.map(|one| (one.cell.0, one.tried)).collect();
        assert_eq!(failed, errors, "tick {tick}");
        let levels: Vec<_> = (slot.levels().iter())
            .map(|(id, level)| (id.0, level.name().to_string()))
            .collect();
        let kept: Vec<_> = (kept.into_iter())
            .map(|(id, name): (u32, u32)| (id, format!("level{name}")))
            .collect();
        assert_eq!(levels, kept, "tick {tick}");
    }
    // The host stores a cell itself while it has the universe.
    stepper.check_out(&mut slot);
    let universe = slot.universe_mut().expect("home");
    universe.demote_cell(CellId(2)).expect("nobody is in it");
    stepper.check_in(&mut slot);
    assert!(slot.levels().keys().eq([&first]));
}

/// Whoever sets a number of the policy that makes no sense gets an error that
/// names it.
#[test]
fn a_policy_with_a_wrong_number_is_an_error() {
    type Numbers = (f32, f32, f32, f32, f32, u64, u16);
    type Change = fn(&mut Numbers);
    let usual: Numbers = (8.0, 16.0, 26.0, 9.0, 0.75, 750, 3);
    let policy = |(near, far, gone, speed, loads, ticks, cells): Numbers| {
        StreamPolicyConfig::new(near, far, gone, speed, loads, ticks, cells, true)
    };
    assert_eq!(policy(usual), Ok(StreamPolicyConfig::default()));
    let cases: [(Change, &str); 13] = [
        (|n| n.0 = 0.5, "is 0.5, and it has to be from 1 to"),
        (|n| n.0 = f32::NAN, "is NaN,"),
        (|n| n.1 = 9.9, "is 9.9, and it has to be from 14.75 to"),
        (|n| n.1 = f32::INFINITY, "is inf,"),
        (|n| n.2 = 21.5, "is 21.5, and it has to be from 21.6"),
        (|n| n.3 = -1.0, "is -1, and it has to be from 0 to"),
        (|n| n.3 = 20.0, "is 16, and it has to be from 23 to"),
        (|n| n.4 = -0.1, "is -0.1, and it has to be from 0 to"),
        (|n| n.5 = 624, "is 624, and it has to be from 625 to 1250"),
        (|n| n.5 = 1251, "is 1251, and it has to be from 625 to 1250"),
        (|n| n.6 = 0, "is 0, and it has to be from 1 to 257"),
        (|n| n.6 = 258, "is 258, and it has to be from 1 to 257"),
        (
            |n| n.6 = u16::MAX,
            "is 65535, and it has to be from 1 to 257",
        ),
    ];
    for (change, told) in cases {
        let mut numbers = usual;
        change(&mut numbers);
        let error = policy(numbers).expect_err(told).to_string();
        assert!(error.contains(told), "{error}");
    }
}

fn key(cell: CellId) -> CellKey {
    CellKey::record(&format!("cell{}", cell.0))
}

/// The cell `id` with its way in at this distance from a player.
fn sample(id: u32, distance_to_seam_m: f32) -> CellApproachSample {
    CellApproachSample {
        cell_id: CellId(id),
        key: key(CellId(id)),
        distance_to_seam_m,
        mandatory_seam_reached: false,
        pins: CellKeepAlivePins::default(),
    }
}

/// Two cells that are loaded at the same time become active one after the
/// other. The one that a character waits for is the first.
#[test]
fn one_cell_becomes_active_in_a_tick() {
    for waited_for in [1, 2] {
        let mut policy = StreamPolicy::new(StreamPolicyConfig::default());
        policy.seed_active(CellId(0), key(CellId(0)), 0);
        let samples = [0, 1, 2].map(|id| CellApproachSample {
            mandatory_seam_reached: id == waited_for,
            ..sample(id, 1.0)
        });
        policy.evaluate_tick(1, &samples);
        for id in [1, 2] {
            policy.notify_cpu_ready(CellId(id));
        }
        let activated = [2, 3, 4].map(|tick| {
            let actions = policy.evaluate_tick(tick, &samples).into_iter();
            let cells = actions.filter_map(|action| match action {
                StreamPolicyAction::ActivateCell { cell_id, .. } => Some(cell_id.0),
                _ => None,
            });
            cells.collect::<Vec<_>>()
        });
        assert_eq!(activated, [vec![waited_for], vec![3 - waited_for], vec![]]);
    }
}

/// Two characters wait for a cell each, and there is no room. When one place
/// becomes free, one of the two cells becomes active, and its character goes
/// there. The game keeps saying that there is no room for the other one, in
/// every tick.
#[test]
fn no_room_is_said_without_a_break() {
    let mut policy = StreamPolicy::new(StreamPolicyConfig::default());
    for id in 0..3 {
        policy.seed_active(CellId(id), key(CellId(id)), 0);
    }
    let [first, second] = [CellId(3), CellId(4)];
    let samples = |occupied: [u32; 3]| {
        [0, 1, 2, 3, 4].map(|id| CellApproachSample {
            mandatory_seam_reached: id > 2 && !occupied.contains(&id),
            pins: CellKeepAlivePins {
                occupied_seats: occupied.contains(&id),
                ..CellKeepAlivePins::default()
            },
            ..sample(id, 1.0)
        })
    };
    policy.evaluate_tick(1, &samples([0, 1, 2]));
    for cell in [first, second] {
        policy.notify_cpu_ready(cell);
    }
    let said = [2, 3, 4, 5, 6].map(|tick| {
        let occupied = match tick {
            2 => [0, 1, 2],
            // The character of cell 0 has gone to cell 1.
            3 | 4 => [1, 1, 2],
            _ => [1, 2, 3],
        };
        policy.evaluate_tick(tick, &samples(occupied));
        if tick == 3 {
            policy.notify_demoted(CellId(0));
        }
        [first, second].map(|cell| policy.has_no_room(cell))
    });
    assert_eq!(said[0], [true, true]);
    assert_eq!(said[1..], [[false, true]; 4]);
    // A cell that fails is broken, and that has nothing to do with the room.
    policy.notify_activation_failed(second);
    assert!(!policy.has_no_room(second));
}

/// With all three places taken, a new cell sends one cell away and waits until
/// that cell is gone, however long that takes. A cell that could not be stored
/// stays, and another one is sent away in its place.
#[test]
fn one_new_cell_sends_one_cell_away() {
    let mut policy = StreamPolicy::new(StreamPolicyConfig::default());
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
    policy.notify_demotion_refused(farthest, 39);
    let next = CellId(1);
    assert_eq!(demoted(&policy.evaluate_tick(39, &samples)), [next]);
    policy.notify_demoted(next);
    let actions = policy.evaluate_tick(40, &samples);
    let activated = StreamPolicyAction::ActivateCell {
        cell_id: new_cell,
        key: key(new_cell),
    };
    assert!(actions.contains(&activated), "{actions:?}");
    assert_eq!(policy.demotions(), 2);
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
        let loads = Arc::new(Mutex::new(Loads::default()));
        let loader = Box::new(Loader(loads.clone()));
        Game {
            cells: known(&[A, B], &[A], loader),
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

    let cooldown = StreamPolicyConfig::default().cooldown_ticks();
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

/// A cell that the simulation did not store still runs. It is not one of the
/// broken cells, and the game asks for it again after another cooldown.
#[test]
fn a_cell_that_was_not_stored_is_asked_for_again() {
    let mut game = Game::new();
    game.run(5, true);
    game.finish(true);
    assert_eq!(game.run(5, true), Some(1));
    let cooldown = StreamPolicyConfig::default().cooldown_ticks();
    for _ in 0..3 {
        assert_eq!(game.run(cooldown + 1, false), Some(cooldown + 1));
        game.active.insert(B);
        game.cells.not_stored(B, "somebody is in it");
        assert!(game.cells.broken().is_empty());
    }
    // It runs for a player who needs it, without another load.
    assert_eq!(game.run(2 * cooldown, true), None);
    assert_eq!(game.loads(), [1, 0]);
}

/// Every load is done at once.
struct AtOnce(Vec<CellId>);

impl LoadsCells for AtOnce {
    fn begin(&mut self, cell: CellId, _: &CellKey) {
        self.0.push(cell);
    }

    fn cancel(&mut self, _: CellId) {}

    fn finished(&mut self) -> Vec<(CellId, Result<LoadedCell, String>)> {
        let loaded = |_: &CellId| LoadedCell {
            level: Level::arena(),
            config: WorldConfig::one_seat(),
            digest: [0; 32],
        };
        let done = std::mem::take(&mut self.0).into_iter();
        done.map(|cell| (cell, Ok(loaded(&cell)))).collect()
    }
}

/// The game's cells `ids`, side by side, of which `active` run already.
fn known(ids: &[CellId], active: &[CellId], loader: Box<dyn LoadsCells>) -> GameCells {
    let known = ids.iter().map(|cell| {
        let name = format!("cell{}", cell.0);
        let known = KnownCell {
            key: CellKey::record(&name),
            frame: CellFrame::at_units(*cell, [200 * cell.0 as i32, 0, 0]),
            about: CellAbout {
                place: CellPlace::Record(name),
                level: None,
            },
        };
        (*cell, known)
    });
    GameCells::new(
        StreamPolicyConfig::default(),
        known.collect(),
        active,
        loader,
    )
}

/// A real host with the game's cells and no player at all. The character of a
/// seat without a player keeps its cell active, as it does for the 60 seconds in
/// which a player who lost the connection can come back. A cell without a
/// character is stored.
#[test]
fn a_character_without_a_player_keeps_its_cell() {
    approved_tests::init_stage_plugins();
    let c = CellId(2);
    let ids = [A, B, c];
    let config = WorldConfig {
        seats: 2,
        ..WorldConfig::one_seat()
    };
    let frame = |cell: CellId| CellFrame::at_units(cell, [200 * cell.0 as i32, 0, 0]);
    let mut universe =
        Universe::new_multi_cell(3, A, frame(A), config, Level::arena()).expect("the first cell");
    for cell in [B, c] {
        let done = universe.activate_cell(cell, frame(cell), Level::arena(), config);
        done.expect("there is room");
    }
    let first = universe.cell_mut(A).expect("active").snapshot();
    let second = first
        .entities
        .iter()
        .find(|one| one.kind == Kind::Avatar(Seat(1)));
    assert!(universe.rehome_entity(second.expect("the second character").id, A, B));

    let mut server = Server::new(config_of(2), LevelRequest::Stage(Level::arena().id()));
    let mut now = NetTime(1_000_000);
    let cells = Box::new(known(&ids, &ids, Box::new(AtOnce(Vec::new()))));
    let added = AddedInterest::default();
    let mut host = UniverseHost::start(now, &mut server, universe, cells, added);
    let mut events = Vec::new();
    while host.tick() < 3 * StreamPolicyConfig::default().cooldown_ticks() {
        now = now.plus(8_000);
        host.turn(now, &mut server);
        host.wait(now, &mut server);
        events.extend(std::iter::from_fn(|| host.poll_event()));
    }
    let failed = |event: &HostEvent| matches!(event, HostEvent::Failed { .. });
    assert!(!events.iter().any(failed), "{events:?}");
    assert_eq!(*host.active(), BTreeSet::from([A, B]));
}

/// Three cells may run. When a character waits in a doorway to a fourth one, a
/// cell that is only near a player is stored for it, and that cell comes back
/// only when there is room. When all three have to stay, nothing is stored, and
/// the game can say that there is no room.
#[test]
fn a_cell_that_a_character_waits_for_goes_first() {
    let ids: [CellId; 5] = std::array::from_fn(|id| CellId(id as u32));
    let [a, b, third, near, waited] = ids;
    let occupied = Used {
        occupied: true,
        ..Used::default()
    };
    let waited_for = Used {
        waited_for: true,
        ..Used::default()
    };
    let seen = Used {
        seen: true,
        ..Used::default()
    };
    for (used, waits, goes) in [
        (Used::default(), true, true),
        (Used::default(), false, false),
        (occupied, true, false),
        (waited_for, true, false),
        (seen, true, false),
    ] {
        let mut cells = known(&ids, &ids[..3], Box::new(AtOnce(Vec::new())));
        let mut active = BTreeSet::from([a, b, third]);
        let behind = if waits { waited_for } else { Used::default() };
        let needed = BTreeMap::from([
            (a, occupied),
            (b, occupied),
            (third, used),
            (near, Used::default()),
            (waited, behind),
        ]);
        let mut changes = Vec::new();
        for tick in 1..=2_000 {
            for change in cells.choose(tick, &needed, &active) {
                let (cell, runs) = match change {
                    CellChange::Activate(new) => (new.cell, true),
                    CellChange::Store(cell) => (cell, false),
                    CellChange::MoveOrigin { .. } => panic!("no origin moves"),
                };
                match runs {
                    true => assert!(active.insert(cell)),
                    false => assert!(active.remove(&cell)),
                }
                assert!(active.len() <= 3);
                changes.push((cell, runs));
            }
        }
        let expected: &[(CellId, bool)] = match goes {
            true => &[(third, false), (waited, true)],
            false => &[],
        };
        assert_eq!(changes, expected, "{used:?}, waits: {waits}");
        assert_eq!(cells.has_no_room(waited), waits && !goes);
    }
}

/// A load that fails is not tried again. A load that nobody needs any more is
/// cancelled, and when it finishes all the same, the cell does not run. When it
/// fails after that, the cell is loaded again for the next player who needs it.
#[test]
fn a_load_can_fail_or_come_too_late() {
    let mut game = Game::new();
    game.run(5, true);
    game.finish(false);
    assert_eq!(game.run(2_000, true), None);
    assert_eq!(game.loads(), [1, 0]);
    assert_eq!(*game.cells.broken(), BTreeSet::from([B]));

    for late_works in [true, false] {
        let mut game = Game::new();
        game.run(5, true);
        assert_eq!(game.run(5, false), None);
        assert_eq!(game.loads(), [1, 1]);
        game.finish(late_works);
        assert_eq!(game.run(5, false), None);
        assert_eq!(game.run(5, true), None, "the late one was dropped");
        assert_eq!(game.loads(), [2, 1], "the late one works: {late_works}");
        game.finish(true);
        assert_eq!(game.run(5, true), Some(1));
        assert!(game.cells.broken().is_empty());
    }
}
