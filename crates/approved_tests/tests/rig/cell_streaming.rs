//! The host side of a world with several cells: the thread that steps the
//! universe, and the policy that decides which cells are active.

use std::collections::BTreeMap;
use std::sync::Arc;

use kjk_game::stream_loader::CellKey;
use kjk_game::stream_policy::{
    CellApproachSample, CellKeepAlivePins, StreamPolicy, StreamPolicyAction, StreamPolicyConfig,
};
use kjk_game::universe_worker::{UniverseSlot, UniverseStepper};
use sim::hooks::{
    ComponentDescriptor, ComponentSize, ComponentSync, ComponentTick, HookKey, Hooks,
};
use sim::motion::AnimTable;
use sim::{CellFrame, CellId, Level, StepReason, TickInput, Universe, WorldConfig};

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
            0,
            vec![(0, 0), (1, 1), (2, 2)],
        ),
        // There is no room for a fourth cell.
        (vec![(3, 3)], vec![], 1, vec![(0, 0), (1, 1), (2, 2)]),
        // A cell that is active already keeps its level.
        (vec![(1, 9)], vec![], 0, vec![(0, 0), (1, 1), (2, 2)]),
        // The players are in cell 0, and cell 7 does not exist.
        (vec![], vec![0, 1, 7], 2, vec![(0, 0), (2, 2)]),
        // A cell comes back before the host hears that it was gone.
        (vec![], vec![2], 0, vec![(0, 0)]),
        (vec![(2, 5)], vec![], 0, vec![(0, 0), (2, 5)]),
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
        assert_eq!(stepper.take_errors().len(), errors, "tick {tick}");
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
    type Numbers = (f32, f32, f32, f32, f32, u64, u8);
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
        (|n| n.6 = 0, "is 0, and it has to be from 1 to 16"),
        (|n| n.6 = 17, "is 17, and it has to be from 1 to 16"),
        (|n| n.6 = 255, "is 255, and it has to be from 1 to 16"),
    ];
    for (change, told) in cases {
        let mut numbers = usual;
        change(&mut numbers);
        let error = policy(numbers).expect_err(told).to_string();
        assert!(error.contains(told), "{error}");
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
