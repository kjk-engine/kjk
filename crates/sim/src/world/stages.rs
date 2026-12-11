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

/// One of the eleven coarse steps of a tick, in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Phase {
    /// The check that decides whether the rest of the tick runs.
    SessionGate,
    /// The players' and drivers' inputs become actions.
    InputResolve,
    /// The creatures that the sim controls choose what to do.
    Decision,
    /// Force powers and combat stances take effect before anything moves.
    PreMotion,
    /// Characters, the remote droid and its tools move.
    Locomotion,
    /// Shots, saber swings, strikes and grapples start, and bolts fly.
    ActionCombat,
    /// Damage is applied, objects break, and characters fall.
    HitResolution,
    /// Doors, containers, locks, stealth and the wanderers act on the world.
    WorldInteract,
    /// Positions are integrated, the map is charted, and history is kept.
    PostMotion,
    /// Scripts run and their effects are applied.
    ScriptAndStory,
    /// The snapshot of the world is packed. `SimWorld::step` does this after
    /// the schedule has run. No system of the schedule belongs to this phase,
    /// so no [`Stage`] names it.
    SnapshotPack,
}

/// Writes the [`Stage`] enum and its tables from one list of rows.
///
/// Each row names the variant, its ID, its phase, and whether the system runs
/// only on the authority.
macro_rules! stages {
    ($($(#[$doc:meta])* $variant:ident => ($id:literal, $phase:ident, $authority:literal),)*) => {
        /// The name of one system in the tick. See the module documentation.
        ///
        /// The variants are declared in the order the tick runs them, so the
        /// derived order of two stages is their order in the tick.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Stage {
            $($(#[$doc])* $variant,)*
        }

        impl Stage {
            /// Every stage, in the order the tick runs them.
            pub const ALL: [Stage; [$(Stage::$variant),*].len()] = [$(Stage::$variant),*];

            /// The stage's stable ID, such as `combat.sabers`.
            pub const fn id(self) -> &'static str {
                match self {
                    $(Stage::$variant => $id,)*
                }
            }

            /// The coarse step of the tick that the stage belongs to.
            pub const fn phase(self) -> Phase {
                match self {
                    $(Stage::$variant => Phase::$phase,)*
                }
            }

            /// Whether the stage's system runs only on the authority. A client
            /// skips these systems on the steps it predicts ahead of the host.
            /// The host's steps and replays run them.
            ///
            /// The schedule reads this value. [`staged`] adds the condition
            /// `on_authority` to a stage exactly when this value is true.
            pub const fn authority_only(self) -> bool {
                match self {
                    $(Stage::$variant => $authority,)*
                }
            }
        }
    };
}

stages! {
    /// `party::breaks`. The only stage that runs in every step, also while
    /// the party is paused.
    SessionBreaks => ("session.breaks", SessionGate, false),
    /// `modes::mode_switch`: the first seat turns a switchable `[sim]` mod
    /// on or off (PR 5.1). Runs in zero-time steps too.
    ModModeSwitch => ("session.mod_mode_switch", SessionGate, false),
    /// `modes::paused_actions`: the leader and solo orders and the mod
    /// actions that run while the party is paused (PR 5.1). Runs in
    /// zero-time steps only.
    ModPausedActions => ("session.mod_paused", SessionGate, true),
    /// `drivers::assign`. Runs in zero-time steps too.
    InputDrivers => ("input.drivers", InputResolve, true),
    /// `minigame::steer`.
    InputMinigame => ("input.minigame", InputResolve, false),
    /// `scene::hold`, its first run in the tick.
    InputSceneHold => ("input.scene_hold", InputResolve, false),
    /// `remote::launch`.
    InputRemoteLaunch => ("input.remote_launch", InputResolve, true),
    /// `hold_talkers`.
    InputHoldTalkers => ("input.hold_talkers", InputResolve, false),
    /// `restrict_seats`.
    InputRestrictSeats => ("input.restrict_seats", InputResolve, false),
    /// `ready_grenades`.
    InputReadyGrenades => ("input.ready_grenades", InputResolve, false),
    /// `tick_opening_doors`.
    InputOpeningDoors => ("input.opening_doors", InputResolve, false),
    /// `made_faces`.
    DecideFaces => ("decide.faces", Decision, false),
    /// `minds::think`.
    DecideMinds => ("decide.minds", Decision, true),
    /// `powers::force`.
    PreForce => ("pre.force", PreMotion, false),
    /// `stances::picks`.
    PreStances => ("pre.stances", PreMotion, false),
    /// `feat_styles::feat_styles`.
    PreFeatStyles => ("pre.feat_styles", PreMotion, false),
    /// `move_actors`.
    MoveActors => ("move.actors", Locomotion, false),
    /// `remote::flight::fly`.
    MoveRemoteFlight => ("move.remote_flight", Locomotion, false),
    /// `remote::kit::kit`.
    MoveRemoteKit => ("move.remote_kit", Locomotion, true),
    /// `modes::pre_combat_reset`: the step's shared item-use list cleared
    /// before combat, whoever runs it (PR 5.1).
    PreCombatReset => ("combat.pre_reset", ActionCombat, false),
    /// `modes::mod_combat`: the `[sim]` mods' combat stage (PR 5.1).
    ModCombat => ("combat.mod", ActionCombat, true),
    /// `fire`. This stage and the next four run only while no active
    /// `[sim]` mod replaces `"combat.action"`.
    CombatFire => ("combat.fire", ActionCombat, false),
    /// `sabers::sabers`.
    CombatSabers => ("combat.sabers", ActionCombat, false),
    /// `strikes::strikes`.
    CombatStrikes => ("combat.strikes", ActionCombat, false),
    /// `grapples::grapples`.
    CombatGrapples => ("combat.grapples", ActionCombat, true),
    /// `fly`, the flight of bolts and thrown objects.
    CombatBolts => ("combat.bolts", ActionCombat, false),
    /// `hurt`.
    HitHurt => ("hit.hurt", HitResolution, false),
    /// `objects::objects`.
    HitObjects => ("hit.objects", HitResolution, false),
    /// `party::combat`.
    HitPartyCombat => ("hit.party_combat", HitResolution, false),
    /// `falls::falls`.
    HitFalls => ("hit.falls", HitResolution, true),
    /// `interact`.
    WorldInteract => ("world.interact", WorldInteract, false),
    /// `party::ready`.
    WorldPartyReady => ("world.party_ready", WorldInteract, false),
    /// `containers::containers`.
    WorldContainers => ("world.containers", WorldInteract, false),
    /// `locks::locks`.
    WorldLocks => ("world.locks", WorldInteract, true),
    /// `covert::covert`.
    WorldCovert => ("world.covert", WorldInteract, true),
    /// `wander`.
    WorldWander => ("world.wander", WorldInteract, false),
    /// `spawn_wanderers`.
    WorldSpawnWanderers => ("world.spawn_wanderers", WorldInteract, true),
    /// `integrate`.
    PostIntegrate => ("post.integrate", PostMotion, false),
    /// `charting::explore`.
    PostExplore => ("post.explore", PostMotion, true),
    /// `expire`.
    PostExpire => ("post.expire", PostMotion, false),
    /// `history::remember`.
    PostHistory => ("post.history", PostMotion, true),
    /// `scripts::scripts`.
    StoryScripts => ("story.scripts", ScriptAndStory, true),
    /// `scene::hold`, its second run in the tick.
    StorySceneHold => ("story.scene_hold", ScriptAndStory, true),
    /// `scripts::apply`.
    StoryApply => ("story.apply", ScriptAndStory, true),
    /// `locks::refused`.
    StoryLocksRefused => ("story.locks_refused", ScriptAndStory, true),
    /// `shut_in::free_shut_in`.
    StoryFreeShutIn => ("story.free_shut_in", ScriptAndStory, true),
    /// `bars::settle`.
    StoryBars => ("story.bars", ScriptAndStory, true),
    /// `mod_events`: lossless bounded-wave authority-only `ModEventBus` dispatch (PR 4.5).
    ModEvents => ("story.mod_events", ScriptAndStory, true),
    /// `mod_mirror`: deterministic authority-to-`all_peers` component
    /// mirroring. Runs in zero-time steps too.
    ModMirror => ("story.mod_mirror", ScriptAndStory, true),
}

impl Stage {
    /// The stage whose ID is `id`, or `None` when no stage has that ID.
    pub fn from_id(id: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|stage| stage.id() == id)
    }
}

/// The schedule's label for the systems of one [`Stage`]. Only the sim uses
/// it, so the public [`Stage`] needs no `bevy_ecs` trait.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct StageSet(pub(super) Stage);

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
