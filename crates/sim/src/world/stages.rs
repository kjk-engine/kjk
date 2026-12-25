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

use std::sync::{Arc, OnceLock};

use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ScheduleConfigs;
use bevy_ecs::system::ScheduleSystem;

pub use sim_world::stages::{Phase, Stage, StagePlugin, StageSet};

static DEFAULT_STAGE_PLUGINS: OnceLock<Arc<[Arc<dyn StagePlugin>]>> = OnceLock::new();

/// Sets the default stage plugins used by levels without an explicit plugin
/// list. Calls after the first have no effect.
pub fn set_default_stage_plugins(plugins: impl Into<Arc<[Arc<dyn StagePlugin>]>>) {
    let _ = DEFAULT_STAGE_PLUGINS.set(plugins.into());
}

/// Returns the process default stage plugins.
///
/// # Panics
///
/// Panics when no default was set. A world built without its plugins would
/// silently run without real-time combat, so every program that builds a
/// world must choose. The launcher sets the default at startup. Tests use
/// `approved_tests::init_stage_plugins` or give the level its plugins with
/// `Level::with_stage_plugins`. A build without real-time combat sets an
/// empty list.
pub fn default_stage_plugins() -> Arc<[Arc<dyn StagePlugin>]> {
    DEFAULT_STAGE_PLUGINS.get().map(Arc::clone).expect(
        "no stage plugins were chosen: call sim::set_default_stage_plugins at startup, \
         or build the level with Level::with_stage_plugins",
    )
}

/// Labels `system` with its stage set. `build_schedule()` attaches stage
/// ordering, parent group conditions, and `on_authority` to each [`StageSet`],
/// so both `sim` systems and external [`StagePlugin`] systems inherit the same
/// rules.
pub(super) fn staged<M>(
    system: impl IntoScheduleConfigs<ScheduleSystem, M>,
    stage: Stage,
) -> ScheduleConfigs<ScheduleSystem> {
    system.in_set(StageSet(stage))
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
    /// Ancestor set identifier for `party::running`, when attached to a set.
    /// Systems sharing an ID evaluate the condition once as a group.
    pub running_group: Option<u32>,
    /// Ancestor set identifier for `party::stepping`, when attached to a set.
    pub stepping_group: Option<u32>,
    /// Ancestor set identifier for `party::zero_dt`, when attached to a set.
    pub zero_dt_group: Option<u32>,
    /// Ancestor set identifier for `modes::combat_action_live`, when attached
    /// to a set.
    pub combat_action_group: Option<u32>,
}

/// The systems of the real tick schedule using the process default plugins.
#[cfg(feature = "probes")]
pub fn scheduled_systems() -> Vec<ScheduledSystem> {
    scheduled_systems_with(&default_stage_plugins())
}

/// The systems of the real tick schedule with `plugins` registered, in the
/// order they run, each with its [`Stage`] sets, its conditions, its condition
/// group identifiers, and the points after it where queued commands are
/// applied.
///
/// The function builds the schedule that `SimWorld` runs. It reads the sets
/// and conditions of each system from the schedule's graph, then initialises
/// the schedule against an empty world and reads the order of the systems. The
/// points where `bevy_ecs` applies queued commands are not systems of the game,
/// so they are counted in [`ScheduledSystem::syncs_after`] of the system before
/// them.
#[cfg(feature = "probes")]
#[allow(clippy::disallowed_types)] // Diagnostic schedule inspection only; SystemSetKey/SystemKey are not Ord.
pub fn scheduled_systems_with(plugins: &[Arc<dyn StagePlugin>]) -> Vec<ScheduledSystem> {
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
    let mut schedule = super::state::build_schedule(plugins);
    let graph = schedule.graph();
    let mut set_ids: HashMap<SystemSetKey, u32> = HashMap::new();
    let mut id_of = |set: SystemSetKey| -> u32 {
        let next = set_ids.len() as u32;
        *set_ids.entry(set).or_insert(next)
    };
    type LabelInfo = (Vec<Stage>, Vec<TypeId>, [Option<u32>; 4]);
    let mut labels: HashMap<SystemKey, LabelInfo> = graph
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
            let mut groups = [None; 4];
            let targets = [running, stepping, zero_dt, combat_action];
            for &set in &sets {
                let Some(conds) = graph.system_sets.get_conditions(set) else {
                    continue;
                };
                for (slot, &target) in groups.iter_mut().zip(&targets) {
                    if slot.is_none()
                        && conds
                            .iter()
                            .any(|cond| cond.condition.system_type() == target)
                    {
                        *slot = Some(id_of(set));
                    }
                }
            }
            let of_sets = sets
                .iter()
                .flat_map(|&set| graph.system_sets.get_conditions(set).unwrap_or(&[]));
            let conditions = own
                .iter()
                .chain(of_sets)
                .map(|condition| condition.condition.system_type())
                .collect();
            (key, (stages, conditions, groups))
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
        let (
            stages,
            conditions,
            [
                running_group,
                stepping_group,
                zero_dt_group,
                combat_action_group,
            ],
        ) = labels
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
            running_group,
            stepping_group,
            zero_dt_group,
            combat_action_group,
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
    stage_order_with(&default_stage_plugins())
}

/// The stages of the tick schedule built with `plugins`, in the order they run.
#[cfg(feature = "probes")]
pub fn stage_order_with(plugins: &[Arc<dyn StagePlugin>]) -> Vec<Stage> {
    scheduled_systems_with(plugins)
        .into_iter()
        .flat_map(|system| system.stages)
        .collect()
}
