//! The named stages of the sim's tick.
//!
//! Every system in the tick's schedule belongs to exactly one [`Stage`]. A
//! stage's ID is a stable name, such as `combat.sabers`, that tests, tools
//! and later mod hooks use to refer to one system. Each stage also belongs to
//! one [`Phase`], a coarse step of the tick such as locomotion or combat.
//!
//! The labels change nothing about the order or the conditions of the
//! systems. The order and the conditions are written in `build_schedule()`.
//! `docs/SIM.md` (section "Stages") explains how to add a system.

use bevy_ecs::prelude::*;

/// One of the ten coarse steps of a tick, in the order they run.
///
/// The spec names an eleventh step, the packing of the snapshot. It runs
/// after the schedule in `SimWorld::step` and has no system, so it has no
/// variant here.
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
}

/// Writes the [`Stage`] enum and its tables from one list of rows.
///
/// Each row names the variant, its ID, its phase, and whether the system runs
/// only on the authority.
macro_rules! stages {
    ($($(#[$doc:meta])* $variant:ident => ($id:literal, $phase:ident, $authority:literal),)*) => {
        /// The name of one system in the tick. See the module documentation.
        #[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
            pub const fn authority_only(self) -> bool {
                match self {
                    $(Stage::$variant => $authority,)*
                }
            }
        }
    };
}

stages! {
    /// `party::breaks`. The only stage that runs while the party is paused.
    SessionBreaks => ("session.breaks", SessionGate, false),
    /// `drivers::assign`.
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
    /// `fire`.
    CombatFire => ("combat.fire", ActionCombat, false),
    /// `sabers::sabers`.
    CombatSabers => ("combat.sabers", ActionCombat, false),
    /// `strikes::strikes`.
    CombatStrikes => ("combat.strikes", ActionCombat, false),
    /// `grapples::grapples`.
    CombatGrapples => ("combat.grapples", ActionCombat, false),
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
}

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
