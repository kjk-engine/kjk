//! The host side of a world with several cells: the thread that steps the
//! universe, and the policy that decides which cells are active.

use std::collections::BTreeMap;

use kjk_game::stream_loader::CellKey;
use kjk_game::stream_policy::{
    CellApproachSample, CellKeepAlivePins, StreamPolicy, StreamPolicyAction, StreamPolicyConfig,
};
use kjk_game::universe_worker::{UniverseSlot, UniverseStepper};
use sim::hooks::{
    ComponentDescriptor, ComponentSize, ComponentSync, ComponentTick, HookKey, Hooks,
};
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
