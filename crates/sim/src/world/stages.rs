//! The tick's systems as the built schedule runs them, for the checks of
//! the stage labels. The stages themselves are `sim_core::stages`'s.

#[cfg(feature = "probes")]
use bevy_ecs::prelude::*;
pub use sim_core::stages::{Phase, Stage};

/// One system of the built tick schedule, in the order the tick runs it.
#[cfg(feature = "probes")]
#[derive(Debug, Clone)]
pub struct ScheduledSystem {
    /// The system's name, as `bevy_ecs` reports it.
    pub name: String,
    /// Every set of type [`Stage`] that the system belongs to. A correctly
    /// labelled system has exactly one.
    pub stages: Vec<Stage>,
}

/// The systems of the real tick schedule, in the order they run, each with
/// its [`Stage`] sets.
///
/// The function builds the schedule that `SimWorld` runs and initialises it
/// against an empty world. It then reads the order from the built schedule
/// and the set membership from the schedule's graph. The points where
/// `bevy_ecs` applies queued commands are left out, because they are not
/// systems of the game.
#[cfg(feature = "probes")]
pub fn scheduled_systems() -> Vec<ScheduledSystem> {
    use std::any::{Any, TypeId};
    use std::collections::HashMap;

    use bevy_ecs::schedule::ApplyDeferred;

    let mut schedule = super::state::build_schedule();
    let mut world = World::new();
    schedule
        .initialize(&mut world)
        .expect("the tick schedule builds");
    let graph = schedule.graph();
    let mut stages_of = HashMap::new();
    for (_, set, _) in graph.system_sets.iter() {
        let Some(&stage) = (set as &dyn Any).downcast_ref::<Stage>() else {
            continue;
        };
        let systems = graph
            .systems_in_set(stage.intern())
            .expect("a set of the built schedule has its systems");
        for &system in systems {
            stages_of.entry(system).or_insert_with(Vec::new).push(stage);
        }
    }
    schedule
        .systems()
        .expect("the schedule is initialised")
        .filter(|(_, system)| system.system_type() != TypeId::of::<ApplyDeferred>())
        .map(|(key, system)| {
            let mut stages = stages_of.remove(&key).unwrap_or(Vec::new());
            stages.sort_by_key(|stage| Stage::ALL.iter().position(|s| s == stage));
            ScheduledSystem {
                name: system.name().to_string(),
                stages,
            }
        })
        .collect()
}

/// The stages of the real tick schedule, in the order they run.
///
/// The order comes from [`scheduled_systems`]. A system with no stage adds
/// nothing to the list, and a system with two stages adds both, so either
/// mistake makes the list differ from [`Stage::ALL`].
#[cfg(feature = "probes")]
pub fn stage_order() -> Vec<Stage> {
    scheduled_systems()
        .into_iter()
        .flat_map(|system| system.stages)
        .collect()
}
