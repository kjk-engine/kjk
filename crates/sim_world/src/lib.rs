//! Shared ECS data types, tick stages, and deterministic leaf helpers below
//! both `sim` and the combat crates (`combat_action`, `combat_rtwp`).
//!
//! This crate holds only ECS components, resources, the `Stage`/`Phase` table,
//! the `SimPlugin` contract, the `EngineBuilder`, and small leaf helpers. It contains no tick
//! systems, no `Snapshot`, no `Level`, and no `scripts::Scripts`.

pub mod bolts;
pub mod bulk;
pub mod classic_bridge;
pub mod combat;
pub mod components;
pub mod contacts;
pub mod craft;
pub mod craft_history;
pub mod engine;
pub mod factions;
pub mod ground_nav;
pub mod history;
pub mod hooks;
pub mod input;
pub mod kv;
pub mod level;
pub mod location;
pub mod math;
pub mod mind;
pub mod mod_data;
pub mod mod_state;
pub mod modes;
pub mod motion;
pub mod muzzle;
pub mod native_hooks;
pub mod notice;
mod notice_wire;
pub mod object;
pub mod party;
pub mod rebase;
pub mod saber;
pub mod shared_sections;
pub mod skeleton;
pub mod stages;
pub mod stances;
pub mod step;
pub mod travel;
pub mod universe_views;
pub mod walk;
pub mod world;

pub use bulk::Bulk;
pub use classic_bridge::{
    ClassicInputAction, ClassicModAction, ClassicScriptCmd, ClassicSimOps, ClassicStepView,
    ClassicUseItem,
};
pub use combat::{
    Bash, Battering, Bolt, Fighter, Fighting, Hit, Hits, Missile, PlayerSheet, Sheet, Struck,
    Weapon,
};
pub use components::ModComponentTables;
pub use engine::{Engine, EngineBuilder, EngineError, NativePlugin, Register};
pub use ground_nav::{
    ActiveCombatExchanges, CombatExchange, CombatExchangeKind, EXCHANGE_FLAG_CLOSE_THROW,
    EXCHANGE_FLAG_DEFLECTED, FacingGoalEntry, Goal, MAX_MOD_FACING_GOALS, MAX_MOD_NAV_GOALS,
    MAX_REPLICATED_EXCHANGES, ModFacingGoals, ModNavGoals, NavGoalEntry, WeaponGripStyle,
    classify_exchange_kind, creature_model, opt_sim_id, walks_or_runs_motion,
};
pub use history::{Fence, HISTORY, History, REWIND_MS, RehomedHistory, Stand, Undo};
pub use hooks::{
    ComponentRowReader, MoveComponents, MoveSite, SaberMoveHooks, SharedSaberMoves, mod_inputs_for,
};
pub use input::{Command, SEATS, Seat, buttons, holds};
pub use kv::ModKvStore;
pub use level::{CombatLevel, trap_centre};
pub use location::{Location, locate, locate_with_rules};
#[cfg(feature = "probes")]
pub use mind::ActionMindProbes;
pub use mind::{ActionMind, GunSpec, MindNav, OwnMind, PerchPlan, TargetView};
pub use mod_data::{Heard, ModData};
pub use mod_state::{
    DamageTaken, Feedback, InCombat, MAX_BUFFERED_MOD_RECORDS, ModCombatExchangeBuffer,
    ModCombatLogBuffer, ModFloatingFeedbackBuffer, ModPause, ModPauseState, ModSettings,
    ModWeaponSets, SeatsHeld, push_capped,
};
pub use modes::{ActiveSimModes, LocomotionMode, ModeTransition, PendingModeSwitch, SimModeSpec};
pub use motion::{ActionMotion, Arms, MotionHit, MotionState, MotionStepCtx, Other, Player};
pub use muzzle::{
    AIM_STEP, CROSSHAIR_ABOVE_EYE, SIGHTS_REACH, aim, aim_for, chest, chest_of, crosshair, eye,
    hand_muzzle, muzzle, shot_muzzle,
};
pub use native_hooks::{NativeComponent, NativeHooks, NativeSystem};
pub use notice::{ModNotice, ModNoticeSink, Notice, Notices};
pub use object::{Object, ObjectData, ObjectKind, ObjectState, Repute, Side, Standing};
pub use party::{PartyState, ReadyCheck};
pub use saber::{Blades, Kit, Rules, SaberRules, SaberState, StrikeBlow, Style};
pub use shared_sections::SharedSections;
#[cfg(feature = "probes")]
pub use stages::LockOpening;
pub use stages::{
    CombatStageExt, Phase, SimPlugin, Stage, StageCoreSet, StageFlushSet, StagePluginSet, StageSet,
    combat_stages,
};
pub use stances::InstanceNames;
pub use step::{
    Absence, Absent, Avatar, Away, BODY, Benched, Clock, DespawnedIds, Heal, Heals, Helped, Id,
    NextId, Placed, RuleBookRes, SABER, ShotTraps, Silent, Spent, StepReason, Streams, TorsoSent,
    humanoid_space, humanoid_space_with_rules,
};
pub use universe_views::{
    ActiveEntityEntry, CampaignIntent, CampaignOverlay, PortalNeighbor, PortalNeighborView,
    SeamEntityPose, UniversePartyView,
};
pub use world::{
    BashableRegard, Casts, CombatAction, ConversationHold, DOOR_BODY, FactionReputation,
    LEADER_SEAT, PLACEABLE_BODY, PartyLeader, Reached, Regard, SHOT, SceneHeld, SceneStrike,
    SceneStrikes, SeatActions, SeatInputs, ShootableMines, Sides, SpellAt, SpellCast, SpellsAt,
    Targets, acting_body, attackable, bashable_objects, body, body_of, body_with, bulk_of,
    faction_of, in_party, keyed_by, object_bodies, object_bulk, object_middle, personal_space_of,
    placeable_bodies, played, round_of, seat_of, sheet_of, shootable_mine_bodies_with_rules,
    shot_targets, side_of, trap_shootable, trap_shot_box, trap_shot_box_with_rules,
};

pub(crate) fn write_fixed<T>(
    out: &mut sim_core::wire::Writer,
    value: Option<&T>,
    blank: &T,
    write: fn(&T, &mut sim_core::wire::Writer),
) {
    match value {
        Some(value) => {
            out.u8(1);
            write(value, out);
        }
        None => {
            out.u8(0);
            write(blank, out);
        }
    }
}

pub(crate) fn read_fixed<T: PartialEq>(
    input: &mut sim_core::wire::ByteReader<'_>,
    blank: &T,
    read: fn(&mut sim_core::wire::ByteReader<'_>) -> Result<T, sim_core::wire::DecodeError>,
    what: &'static str,
) -> Result<Option<T>, sim_core::wire::DecodeError> {
    let at = input.at();
    let flag = input.u8()?;
    let value = read(input)?;
    match flag {
        0 if value == *blank => Ok(None),
        1 => Ok(Some(value)),
        _ => Err(input.invalid(what, at)),
    }
}
