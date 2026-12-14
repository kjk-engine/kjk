//! The named stages of the sim's tick.
//!
//! Every system in the tick's schedule belongs to exactly one [`Stage`]. A
//! stage's ID is a stable name, such as `combat.sabers`, that tests, tools
//! and later mod hooks use to refer to one system. Each stage also belongs to
//! one [`Phase`], a coarse step of the tick such as locomotion or combat.
//!
//! [`Stage`] is a plain enum, so a crate can name a stage without depending
//! on `bevy_ecs`. The schedule labels each system with the private set
//! [`StageSet`], which wraps the stage.
//!
//! The labels change nothing about the order of the systems. The order is
//! written in `build_schedule()`. The condition `on_authority` comes from
//! this table: [`staged`] adds it to every stage whose row says that the
//! stage runs only on the authority. `docs/SIM.md` (section "Stages")
//! explains how to add a system.

use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ScheduleConfigs;
use bevy_ecs::system::ScheduleSystem;

pub use sim_world::stages::{Phase, Stage, StageSet};

/// Labels `system` with its stage, and adds the condition `on_authority` when
/// [`Stage::authority_only`] is true for the stage.
///
/// `build_schedule()` adds every system through this function. No system
/// receives `on_authority` in any other way, so the condition and the table
/// cannot differ.
pub(super) fn staged<M>(
    system: impl IntoScheduleConfigs<ScheduleSystem, M>,
    stage: Stage,
) -> ScheduleConfigs<ScheduleSystem> {
    let system = system.in_set(StageSet(stage));
    if stage.authority_only() {
        system.run_if(super::on_authority)
    } else {
        system
    }
}

/// One system of the built tick schedule, in the order the tick runs it.
#[cfg(feature = "probes")]
#[derive(Debug, Clone)]
pub struct ScheduledSystem {
    /// The system's name, as `bevy_ecs` reports it.
    pub name: String,
    /// Every stage whose set the system belongs to. A correctly labelled
    /// system has exactly one.
    pub stages: Vec<Stage>,
    /// Whether the system runs under the condition `on_authority`, either
    /// its own or one of a set that contains it.
    pub on_authority: bool,
    /// Whether the system runs under the condition `party::running`, either
    /// its own or one of a set that contains it.
    pub while_running: bool,
    /// Whether the system runs under the condition `party::stepping`: in
    /// every step that runs and in every zero-time step.
    pub while_stepping: bool,
    /// Whether the system runs under the condition `party::zero_dt`: in
    /// zero-time steps only.
    pub while_zero_dt: bool,
    /// Whether the system runs under the condition
    /// `modes::combat_action_live`: only while no active `[sim]` mod
    /// replaces `"combat.action"`, or while a conversation holds the world
    /// (`ActiveSimModes::replaced_now`).
    pub while_combat_action: bool,
    /// How many points where `bevy_ecs` applies queued commands run right
    /// after this system and before the next one.
    pub syncs_after: usize,
}

/// The systems of the real tick schedule, in the order they run, each with
/// its [`Stage`] sets, its conditions, and the points after it where queued
/// commands are applied.
///
/// The function builds the schedule that `SimWorld` runs. It reads the sets
/// and conditions of each system from the schedule's graph, then initialises
/// the schedule against an empty world and reads the order of the systems. The points where
/// `bevy_ecs` applies queued commands are not systems of the game, so they
/// are counted in [`ScheduledSystem::syncs_after`] of the system before them.
#[cfg(feature = "probes")]
pub fn scheduled_systems() -> Vec<ScheduledSystem> {
    use std::any::{Any, TypeId};
    use std::collections::{HashMap, HashSet};

    use bevy_ecs::schedule::graph::Direction;
    use bevy_ecs::schedule::{ApplyDeferred, NodeId, ScheduleGraph, SystemKey, SystemSetKey};
    use bevy_ecs::system::System;

    /// Every set that contains `node`, directly or through other sets.
    fn ancestors(graph: &ScheduleGraph, node: NodeId) -> HashSet<SystemSetKey> {
        let parents = |node| {
            graph
                .hierarchy()
                .graph()
                .neighbors_directed(node, Direction::Incoming)
                .filter_map(|parent: NodeId| parent.as_set())
        };
        let mut found = HashSet::new();
        let mut open: Vec<SystemSetKey> = parents(node).collect();
        while let Some(set) = open.pop() {
            if found.insert(set) {
                open.extend(parents(NodeId::Set(set)));
            }
        }
        found
    }

    let authority = IntoSystem::into_system(super::on_authority).system_type();
    let running = IntoSystem::into_system(super::party::running).system_type();
    let stepping = IntoSystem::into_system(super::party::stepping).system_type();
    let zero_dt = IntoSystem::into_system(super::party::zero_dt).system_type();
    let combat_action = IntoSystem::into_system(super::modes::combat_action_live).system_type();

    // Building the schedule moves the conditions out of its graph, so the
    // sets and conditions of each system are read before the build.
    let mut schedule = super::state::build_schedule();
    let graph = schedule.graph();
    let mut labels: HashMap<SystemKey, (Vec<Stage>, Vec<TypeId>)> = graph
        .systems
        .iter()
        .map(|(key, _, own)| {
            let sets = ancestors(graph, NodeId::System(key));
            let mut stages: Vec<Stage> = sets
                .iter()
                .filter_map(|&set| {
                    let set = graph.system_sets.get(set)?;
                    (set as &dyn Any)
                        .downcast_ref::<StageSet>()
                        .map(|stage| stage.0)
                })
                .collect();
            stages.sort();
            let of_sets = sets
                .iter()
                .flat_map(|&set| graph.system_sets.get_conditions(set).unwrap_or(&[]));
            let conditions = own
                .iter()
                .chain(of_sets)
                .map(|condition| condition.condition.system_type())
                .collect();
            (key, (stages, conditions))
        })
        .collect();

    let mut world = World::new();
    schedule
        .initialize(&mut world)
        .expect("the tick schedule builds");
    let mut systems: Vec<ScheduledSystem> = Vec::new();
    for (key, system) in schedule.systems().expect("the schedule is initialised") {
        if system.system_type() == TypeId::of::<ApplyDeferred>() {
            systems
                .last_mut()
                .expect("the tick starts with a system")
                .syncs_after += 1;
            continue;
        }
        let (stages, conditions) = labels
            .remove(&key)
            .expect("every system of the built schedule was in its graph");
        systems.push(ScheduledSystem {
            name: system.name().to_string(),
            stages,
            on_authority: conditions.contains(&authority),
            while_running: conditions.contains(&running),
            while_stepping: conditions.contains(&stepping),
            while_zero_dt: conditions.contains(&zero_dt),
            while_combat_action: conditions.contains(&combat_action),
            syncs_after: 0,
        });
    }
    systems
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
