//! The named stages of the sim's tick and the [`SimPlugin`] trait that
//! external crates use to register stage systems into `sim`'s schedule.

use bevy_ecs::prelude::*;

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
            #[inline]
            pub const fn id(self) -> &'static str {
                match self {
                    $(Stage::$variant => $id,)*
                }
            }

            /// The coarse step of the tick that the stage belongs to.
            #[inline]
            pub const fn phase(self) -> Phase {
                match self {
                    $(Stage::$variant => Phase::$phase,)*
                }
            }

            /// Whether the stage's system runs only on the authority. A client
            /// skips these systems on the steps it predicts ahead of the host.
            /// The host's steps and replays run them.
            #[inline]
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
    /// `craft_seats::vehicle_seats`. This stage and the other stages of
    /// vehicles run only in a cell that has a craft.
    InputVehicleSeats => ("input.vehicle_seats", InputResolve, true),
    /// `craft_stages::vehicle_controls`.
    InputVehicleControls => ("input.vehicle_controls", InputResolve, false),
    /// `made_faces`.
    DecideFaces => ("decide.faces", Decision, false),
    /// `minds::think`.
    DecideMinds => ("decide.minds", Decision, true),
    /// `craft_pilots::vehicle_pilots`.
    DecideVehiclePilots => ("decide.vehicle_pilots", Decision, true),
    /// `powers::force`.
    PreForce => ("pre.force", PreMotion, false),
    /// `stances::picks`.
    PreStances => ("pre.stances", PreMotion, false),
    /// `feat_styles::feat_styles`.
    PreFeatStyles => ("pre.feat_styles", PreMotion, false),
    /// `craft_stages::space_frames`.
    MoveSpaceFrames => ("move.space_frames", Locomotion, false),
    /// `move_actors`.
    MoveActors => ("move.actors", Locomotion, false),
    /// `remote::flight::fly`.
    MoveRemoteFlight => ("move.remote_flight", Locomotion, false),
    /// `remote::kit::kit`.
    MoveRemoteKit => ("move.remote_kit", Locomotion, true),
    /// `craft_pilots::vehicle_steer`.
    MoveVehicleSteer => ("move.vehicle_steer", Locomotion, false),
    /// `craft_stages::vehicles`.
    MoveVehicles => ("move.vehicles", Locomotion, false),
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
    /// `craft_guns::vehicle_weapons`, which starts with `craft_ramming::run_over`.
    CombatVehicleWeapons => ("combat.vehicle_weapons", ActionCombat, false),
    /// `hurt`.
    HitHurt => ("hit.hurt", HitResolution, false),
    /// `objects::objects`.
    HitObjects => ("hit.objects", HitResolution, false),
    /// `party::combat`.
    HitPartyCombat => ("hit.party_combat", HitResolution, false),
    /// `falls::falls`.
    HitFalls => ("hit.falls", HitResolution, true),
    /// `craft_guns::vehicle_hits`.
    HitVehicles => ("hit.vehicles", HitResolution, false),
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
    /// `craft_stages::vehicle_systems`.
    PostVehicleSystems => ("post.vehicle_systems", PostMotion, false),
    /// `craft_stages::attach`.
    PostAttach => ("post.attach", PostMotion, false),
    /// `craft_stages::space_crossings`.
    PostSpaceCrossings => ("post.space_crossings", PostMotion, false),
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
    /// `craft_stages::space_travel`.
    StorySpaceTravel => ("story.space_travel", ScriptAndStory, true),
    /// `mod_systems`: the systems of mods that run at a fixed rate. Does nothing in a cell of a
    /// universe, where the universe runs them once a tick.
    ModSystems => ("story.mod_systems", ScriptAndStory, true),
    /// `mod_events`: lossless bounded-wave authority-only `ModEventBus` dispatch (PR 4.5).
    ModEvents => ("story.mod_events", ScriptAndStory, true),
    /// `mod_mirror`: deterministic authority-to-`all_peers` component
    /// mirroring. Runs in zero-time steps too.
    ModMirror => ("story.mod_mirror", ScriptAndStory, true),
}

/// Opening animations and spacing for a scripted saber lock in probes.
#[cfg(feature = "probes")]
pub type LockOpening = ((crate::motion::Anim, f32), (crate::motion::Anim, f32), f32);

impl Stage {
    /// The stage whose ID is `id`, or `None` when no stage has that ID.
    #[inline]
    pub fn from_id(id: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|stage| stage.id() == id)
    }
}

/// The schedule's label for the systems of one [`Stage`].
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StageSet(pub Stage);

/// Ordering label for `sim`'s own core system inside a shared [`Stage`].
///
/// WASM hooks run here, before native [`SimPlugin`] systems in the same stage.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StageCoreSet(pub Stage);

/// Ordering label for native [`SimPlugin`] systems inside a shared [`Stage`].
///
/// Runs after [`StageCoreSet`], so WASM hooks run before native stage plugins
/// in the same stage.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StagePluginSet(pub Stage);

/// Ordering label for `sim`'s post-plugin flush system inside [`Stage::ModCombat`],
/// running after [`StagePluginSet`].
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StageFlushSet(pub Stage);

/// A plugin that registers systems into [`StageSet`]s of `sim`'s tick schedule.
///
/// Combat, vehicle and space crates and downstream programs all plug in with
/// this trait. A plugin that supplies combat also answers [`Self::combat`].
pub trait SimPlugin: Send + Sync {
    /// Adds this plugin's systems to `schedule`, each placed in its [`StageSet`].
    fn register_systems(&self, schedule: &mut Schedule);

    /// The plugin's type name. Two plugin lists build the same schedule when
    /// they contain the same names in the same order.
    fn name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

    /// The hooks of the plugin for a new world, when it has any. They do the same as the
    /// functions of a WASM module.
    fn hooks(&self) -> Option<crate::NativeHooks> {
        None
    }

    /// What the plugin supplies for combat, when it supplies any.
    fn combat(&self) -> Option<&dyn CombatStageExt> {
        None
    }
}

/// What the plugins of `plugins` supply for combat, in the order of the list.
pub fn combat_stages(
    plugins: &[std::sync::Arc<dyn SimPlugin>],
) -> impl Iterator<Item = &dyn CombatStageExt> {
    plugins.iter().filter_map(|plugin| plugin.combat())
}

/// The part of a [`SimPlugin`] that supplies combat. `sim` calls these methods
/// from its own systems, where a combat crate has no system of its own.
pub trait CombatStageExt: Send + Sync {
    /// Whether this plugin mutates mod component tables during
    /// [`Stage::ModCombat`] so `sim` must run the post-plugin
    /// [`StageFlushSet`] cleanup and `MoveComponents` refresh before
    /// [`Stage::CombatBolts`].
    fn needs_mod_combat_flush(&self) -> bool {
        false
    }

    /// Returns the real-time weapon and saber motion driver, when this plugin provides one.
    fn action_motion(&self) -> Option<&dyn crate::motion::ActionMotion> {
        None
    }

    /// Returns the real-time combat AI pacing driver, when this plugin provides one.
    fn action_mind(&self) -> Option<&dyn crate::mind::ActionMind> {
        None
    }

    /// Returns the real-time combat AI probe helpers, when this plugin provides them.
    #[cfg(feature = "probes")]
    fn action_mind_probes(&self) -> Option<&dyn crate::mind::ActionMindProbes> {
        None
    }

    /// Runs the pre-damage blade block check for a creature strike inside `hit.hurt`.
    #[allow(clippy::too_many_arguments)]
    fn strike_block(
        &self,
        _rules: (crate::saber::SaberRules, bool),
        _fighter: &mut crate::combat::Fighter,
        _ps: &crate::motion::MotionState,
        _sheet: &crate::combat::Sheet,
        _blow: crate::saber::StrikeBlow,
        _now: u64,
        _rng: &mut sim_core::SimRng,
        _book: &::rules::RuleBook,
    ) -> bool {
        false
    }

    /// Returns true when this plugin supplies the real-time combat stages
    /// (`CombatFire`, `CombatSabers`, `CombatStrikes`, `CombatGrapples`,
    /// `CombatBolts`). When no plugin returns true, `sim` registers its
    /// lightweight cutscene combat and Classic grenade fallback systems.
    fn provides_action_combat(&self) -> bool {
        false
    }

    /// Computes predicted client-side blade sweep cuts for contact sparks.
    #[allow(clippy::too_many_arguments)]
    fn seen_cuts(
        &self,
        _anims: &crate::motion::AnimTable,
        _ps: &crate::motion::MotionState,
        _sheet: &crate::combat::Sheet,
        _before: &crate::combat::Fighter,
        _now: &crate::combat::Fighter,
        _now_ms: u64,
        _bodies: &[collision::Body],
        _walled: &dyn Fn(f32, crate::math::Vec3, crate::math::Vec3) -> bool,
        _book: &::rules::RuleBook,
    ) -> Vec<(sim_core::SimId, crate::math::Vec3, crate::math::Vec3)> {
        Vec::new()
    }

    /// Computes the opening animations and spacing for a scripted saber lock in probes.
    #[cfg(feature = "probes")]
    fn lock_opening(
        &self,
        _kind: u8,
        _att: crate::saber::Style,
        _def: crate::saber::Style,
    ) -> Option<LockOpening> {
        None
    }

    /// Runs cleanup on `world` when a combat mode switches on or off.
    fn on_mode_switch_cleanup(&self, _world: &mut World) {}
}
