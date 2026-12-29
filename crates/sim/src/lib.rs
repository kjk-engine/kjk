//! The sim funnel: every change to the game world goes through one function,
//!
//! ```text
//! step(world, tick, input, msec, reason) -> Snapshot
//! ```
//!
//! and one more for a module change, `SimWorld::install` (the commit of an
//! install transaction), and nothing else reads or writes the world. Time
//! is an argument (whole milliseconds), inputs arrive in a canonical order,
//! randomness comes from seeded streams saved in the state, and the result
//! is a plain-value snapshot. The same inputs therefore give the same
//! snapshot, bit for bit, which is what saves, replay, client prediction
//! and the network stand on.
//!
//! Players move as JA's players do (`move_body`, I13) against the level's
//! collision; a KOTOR module's objects (`module`, I14) are entities, whose
//! doors and triggers players open and walk through. Wanderers are the
//! placeholder world's. See `docs/SIM.md`, `docs/MOVEMENT.md` and
//! `docs/LIFECYCLE.md`.

pub mod action;
#[cfg(feature = "probes")]
pub mod airlock_probes;
mod anchor;
pub mod brought;
pub mod campaign;
mod campaign_merge;
mod cell_index;
mod cell_pool;
pub mod cell_world;
pub mod combat;
pub mod components;
pub mod creation;
pub mod determinism;
pub mod events;
pub mod fight_groups;
pub mod fight_trial;
pub mod fixtures;
pub mod fog;
pub mod handoff;
pub mod hooks;
mod input;
mod install;
pub mod instance;
#[cfg(feature = "probes")]
pub mod instance_probes;
pub mod interest;
pub mod inventory;
pub mod kv;
pub mod levels;
pub mod math;
#[cfg(feature = "probes")]
pub mod measure;
mod migrate;
pub mod minigame;
pub mod module;
pub mod moves;
pub mod notice;
pub mod pack;
pub mod pazaak;
/// The bumps pending on the branch, per format (`build.rs`).
pub mod pending {
    include!(concat!(env!("OUT_DIR"), "/pending.rs"));
}
pub mod flight;
pub mod motion;
pub mod persona;
#[cfg(feature = "probes")]
pub mod probe;
mod rate;
mod rebase;
pub mod reconcile;
#[cfg(feature = "probes")]
pub mod reconcile_probes;
pub mod remote;
mod replay;
pub mod rng;
mod save;
#[cfg(feature = "probes")]
pub mod scaling;
pub mod script;
pub mod since;
pub mod skeleton;
mod snapshot;
pub mod spawner;
pub mod stealth;
pub mod target;
#[cfg(feature = "probes")]
pub mod timing;
#[cfg(feature = "probes")]
#[allow(
    clippy::disallowed_methods,
    reason = "checks and traces set up their own cases on one machine"
)]
pub mod trace;
mod trade_desk;
pub mod transition;
pub mod traps;
pub mod universe;
mod universe_aboard;
mod universe_alone;
mod universe_band;
mod universe_boarding;
mod universe_charts;
pub mod universe_checkpoint;
mod universe_crossing;
mod universe_docks;
mod universe_encounters;
mod universe_handoff;
mod universe_insides;
pub mod universe_io;
mod universe_landing;
mod universe_modules;
mod universe_near;
mod universe_newcomer;
mod universe_news;
mod universe_ports;
mod universe_ramps;
mod universe_riders;
mod universe_space;
pub mod universe_stash;
mod universe_story_ships;
mod universe_traffic;
mod universe_travel;
mod universe_traveller;
mod universe_waits;
pub mod visitors;
pub mod visuals;
pub mod walk;
mod wire;
mod world;

pub use campaign::CampaignState;
pub use cell_world::{CellSources, CellState, CellWorld};
pub use combat_api::CombatModeRegistry;
pub use input::{Command, Seat, TickInput, VehicleAxes, buttons, holds};
pub use install::{
    AnimMismatch, Announcement, InstallError, Mismatch, Restamp, WALKER_HALF_WIDTH_M, counts,
    format_mismatches,
};
#[cfg(feature = "probes")]
pub use install::{origin_at, probe_party_place};
pub use instance::Instances;
pub use pack::{OLDEST as PACK_OLDEST, VERSION as PACK_FORMAT};
pub use rate::{Accumulator, MAX_CATCH_UP, TICK_HZ, TickRate};
pub use replay::{CheckpointPoint, Divergence, RecordedTick, Recorder, Recording};
pub use rules::RuleBook;
pub use save::{
    FORMAT as SAVE_FORMAT, OLDEST as SAVE_OLDEST, Save, SaveLoadError, SaveLoadPolicy, SaveModDiff,
    SaveModUpgrade, ScriptVmState, StoredVersions,
};
#[cfg(feature = "probes")]
pub use script::flee_probes;
pub use sim_core::campaign::{GuestPlays, PauseRule, SessionRules};
pub use sim_core::cold_cx::{
    ColdCx, ColdCxBackend, DeferredModEvent, KvError, KvNamespaceSpec, KvSync, KvValue,
    LEGACY_SCHEMA_VERSION, SaveUpgradeHook, SavedModRecord, canon_f32,
};
pub use sim_core::events::{EventHook, EventSubscription, topic_matches};
pub use sim_core::{
    CampaignIdAllocator, CellFrame, CellId, CellIds, CellKind, CraftPos, CrossingEntry,
    DEFAULT_ACTIVE_CELLS, DecodeError, DetQuat, EffectIds, EntityIds, FRAME_STEP_MM, FrameMotion,
    FramePos, GravityField, ID_BLOCK, IdKind, IdShare, IdSpan, IdsExhausted, InternId, ItemIds,
    LocalOwnerKey, MAX_ACTIVE_CELLS, MAX_ORIGIN_MM, Medium, ModuleTransition, OutOfLimits,
    PartInstanceId, Portal, PortalSpec, Rebase, RigidXform, SimId, SimRng, SnapshotHash, Tier,
    TimeRule, TransitionRule, UniverseId, UniverseMode, derive_cell_rng_streams, frame_and_parents,
    frame_xform, id_space, within, world_origin_mm,
};
pub use sim_world::contacts;
pub use sim_world::craft;
pub use sim_world::travel;
pub use sim_world::{
    ActiveEntityEntry, CampaignIntent, CampaignOverlay, History, PortalNeighbor,
    PortalNeighborView, RehomedHistory, SeamEntityPose, UniversePartyView,
};
pub use sim_world::{Engine, EngineBuilder, EngineError, NativePlugin};
pub use snapshot::{
    AreaSound, Awaited, Busy, Census, Departing, Departure, EntityPart, EntityState, Fade,
    Feedback, Going, Kill, Kind, ModPause, ObjectState, Parts, Place, Presented, PresentedEntity,
    Progress, ReadyCheck, Redacted, RequestWait, RoomAnim, Screens, Snapshot, Spawned, Stash,
    Stashed, Status, StatusKind, Track, Transit, Transition, WorldFadeIn, cannot_equip, lock, look,
    pin, places, room_key, sound, trap,
};
pub use snapshot::{FORMAT as SNAPSHOT_FORMAT, OLDEST as SNAPSHOT_OLDEST};
pub use trade_desk::{TradeDesk, set_trade_approver};
pub use universe::{StashedCell, Universe, UniverseStep};
pub use universe_alone::CellAlone;
#[cfg(feature = "probes")]
pub use universe_band::probes as band_probes;
pub use universe_checkpoint::{Checkpoint, RowChange, RowKey, Rows, Written};
pub use universe_handoff::{Beginning, upright};
pub use universe_io::{
    CELL_PARTS_FORMAT, CellParts, CellStep3Delta, RecordedCellLifecycle, UNIVERSE_HEAD_FORMAT,
    UNIVERSE_REC_FORMAT, UniverseHead, UniverseLoadError, UniverseLoadOutcome, UniverseLoadPolicy,
    UniverseRecordedTick, UniverseRecording, cell_frame_bytes, portals_bytes, read_cell_frame,
    read_portals,
};
pub use universe_newcomer::NewCharacter;
pub use universe_ports::port_inside;
pub use universe_space::{FIRST_OWN_CELL, SpaceLife, THROUGH_SPACE};
pub use universe_stash::{IncrementalStash, StashedCellEntry};
pub use universe_traffic::fight_rules;
pub use universe_travel::{Origin, TravelEvent, TravelStep};
pub use universe_waits::PortalWaits;
pub use visitors::{Visitor, Visitors};
pub use wire::{Since, Stored};
pub use world::LevelCraft;
pub use world::MOST_SKIP_S;
#[cfg(feature = "probes")]
pub use world::academy_surrender_probes;
#[cfg(feature = "probes")]
pub use world::aim_probes;
pub use world::arena;
#[cfg(feature = "probes")]
pub use world::arena_probes;
#[cfg(feature = "probes")]
pub use world::armour_force_probes;
#[cfg(feature = "probes")]
pub use world::arrival_probes;
#[cfg(feature = "probes")]
pub use world::bloom_shot_probes;
#[cfg(feature = "probes")]
pub use world::bulk_probes;
#[cfg(feature = "probes")]
pub use world::cantina_probes;
pub use world::charting;
pub use world::cheats;
#[cfg(feature = "probes")]
pub use world::cheats_probes;
#[cfg(feature = "probes")]
pub use world::choice_probes;
#[cfg(feature = "probes")]
pub use world::companion_talent_probes;
pub use world::containers;
#[cfg(feature = "probes")]
pub use world::coop_items;
pub use world::coop_talk;
pub use world::craft_facts::{InGalaxy, ShipAt};
#[cfg(feature = "probes")]
pub use world::craft_fittings::probes as craft_fitting_probes;
#[cfg(feature = "probes")]
pub use world::craft_hulls::probes as craft_hull_probes;
#[cfg(feature = "probes")]
pub use world::craft_range::probes as craft_range_probes;
pub use world::craft_seats::standing_room;
#[cfg(feature = "probes")]
pub use world::craft_seats::way_between;
pub use world::craft_sky::side_attacks;
#[cfg(feature = "probes")]
pub use world::craft_spawn::{LandingRoom, landing_room};
pub use world::craft_systems::part_rules;
#[cfg(feature = "probes")]
pub use world::destroy_probes as destroys;
#[cfg(feature = "probes")]
pub use world::doorway_probes;
pub use world::drivers;
#[cfg(feature = "probes")]
pub use world::effects_probes;
#[cfg(feature = "probes")]
pub use world::enemy_choice_probes;
pub use world::event_log;
#[cfg(feature = "probes")]
pub use world::facing_probes;
pub use world::falls;
#[cfg(feature = "probes")]
pub use world::feat_choice_probes;
#[cfg(feature = "probes")]
pub use world::feats;
#[cfg(feature = "probes")]
pub use world::floor_probes;
#[cfg(feature = "probes")]
pub use world::force_points_probes;
#[cfg(feature = "probes")]
pub use world::force_probes;
#[cfg(feature = "probes")]
pub use world::galaxy;
pub use world::ground_nav;
#[cfg(feature = "probes")]
pub use world::held_probes;
#[cfg(feature = "probes")]
pub use world::hold_probes;
pub use world::item_uses;
#[cfg(feature = "probes")]
pub use world::jam_probes;
pub use world::locks;
#[cfg(feature = "probes")]
pub use world::made_waypoint_probes;
#[cfg(feature = "probes")]
pub use world::medpac_hit_probes;
pub use world::objects;
#[cfg(feature = "probes")]
pub use world::own_item_probes;
#[cfg(feature = "probes")]
pub use world::pace_probes;
#[cfg(feature = "probes")]
pub use world::pair_probes;
pub use world::party;
#[cfg(feature = "probes")]
pub use world::party_fights_probes;
#[cfg(feature = "probes")]
pub use world::persuade_roll_probes;
#[cfg(feature = "probes")]
pub use world::picks_probes;
#[cfg(feature = "probes")]
pub use world::player_probes;
#[cfg(feature = "probes")]
pub use world::power_cycle_probes;
#[cfg(feature = "probes")]
pub use world::power_rows_probes;
#[cfg(feature = "probes")]
pub use world::presentation_probes;
#[cfg(feature = "probes")]
pub use world::push_probes;
#[cfg(feature = "probes")]
pub use world::regen_probes;
pub use world::remains;
#[cfg(feature = "probes")]
pub use world::remote::probes as remote_probes;
#[cfg(feature = "probes")]
pub use world::reputation_probes;
#[cfg(feature = "probes")]
pub use world::routine_probes;
#[cfg(feature = "probes")]
pub use world::rows_by_label_probes;
#[cfg(feature = "probes")]
pub use world::scene_probes;
#[cfg(feature = "probes")]
pub use world::scream_probes;
#[cfg(feature = "probes")]
pub use world::spawner_probes;
#[cfg(feature = "probes")]
pub use world::speaker_probes;
#[cfg(feature = "probes")]
pub use world::special_choice_probes;
pub use world::stances::{played_ids, row_set};
#[cfg(feature = "probes")]
pub use world::step_down_probes;
pub use world::strikes;
pub use world::strikes::{player_punch_apart_m, player_punch_reach_m};
pub use world::switch;
#[cfg(feature = "probes")]
pub use world::talk_end_probes;
pub use world::traps::carried_kits as carried_mine_kits;
pub use world::traps::next_kit as next_mine_kit;
#[cfg(feature = "probes")]
pub use world::tsl_probes;
#[cfg(feature = "probes")]
pub use world::tucked_probes;
pub use world::uses;
#[cfg(feature = "probes")]
pub use world::weapon_set_probes;
#[cfg(feature = "probes")]
pub use world::workshop_probes;
pub use world::{
    ActiveSimModes, CombatExchange, CombatExchangeKind, LocomotionMode, ModSettings,
    PendingModeSwitch, Phase, SimPlugin, Stage, WeaponGripStyle, default_stage_plugins,
    set_default_stage_plugins,
};
pub use world::{
    BODY, Digests, Guests, HEARTBEAT_MS, KeyUse, Level, LevelId, MAX_SEATS, REWIND_MS, RewindPoint,
    SHOT, SimWorld, StepReason, UseCame, UseHeard, WorkedOut, WorldConfig, bodies_pass, body,
    bulk_of, hand_muzzle, is_inside, lent, muzzle, party_member, personal_space_of, seen_cuts,
    shot_muzzle, step,
};
#[cfg(feature = "probes")]
pub use world::{
    ScheduledSystem, scheduled_systems, scheduled_systems_with, stage_order, stage_order_with,
};
#[cfg(feature = "probes")]
pub use world::{battle_ring_probes, minds_probes, tactic_probes};
#[cfg(feature = "probes")]
pub use world::{guest_probes, interact_probes, mod_probes, screen_probes};
