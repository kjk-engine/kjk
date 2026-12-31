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
pub mod input;
pub mod install;
pub mod instance;
pub mod interest;
pub mod inventory;
mod kept;
pub mod kv;
pub mod levels;
pub mod math;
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
pub mod rate;
mod rebase;
pub mod reconcile;
pub mod remote;
pub mod replay;
pub mod rng;
pub mod save;
pub mod script;
mod seen_cells;
pub mod shared;
pub mod since;
pub mod skeleton;
pub mod snapshot;
pub mod spawner;
pub mod stealth;
pub mod target;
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
pub mod universe_band;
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
mod universe_openings;
mod universe_ports;
mod universe_ramps;
mod universe_riders;
mod universe_shut_ports;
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
pub mod wire;
pub mod world;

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
pub use seen_cells::{SeenCell, SeenPeople};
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
    Joint, LocalOwnerKey, MAX_ACTIVE_CELLS, MAX_ORIGIN_MM, Medium, ModuleTransition, OutOfLimits,
    PartInstanceId, Portal, PortalSpec, Rebase, RigidXform, SimId, SimRng, SnapshotHash, Tier,
    TimeRule, TransitionRule, UniverseId, UniverseMode, cells_for, derive_cell_rng_streams,
    frame_and_parents, frame_xform, id_space, within, world_origin_mm,
};
pub use sim_world::contacts;
pub use sim_world::craft;
pub use sim_world::travel;
pub use sim_world::{
    ActiveEntityEntry, CampaignIntent, CampaignOverlay, History, PortalNeighbor,
    PortalNeighborView, RehomedHistory, SeamEntityPose, UniversePartyView,
};
pub use sim_world::{Engine, EngineBuilder, EngineError, NativePlugin, Register};
pub use snapshot::{
    AreaSound, Awaited, Busy, Census, Departing, Departure, EntityPart, EntityState, Fade,
    Feedback, Going, Kill, Kind, ModPause, NOBODY, ObjectState, Parts, Place, Presented,
    PresentedEntity, Progress, ReadyCheck, Redacted, RequestWait, RoomAnim, Screens, Snapshot,
    Spawned, Stash, Stashed, Status, StatusKind, Track, Transit, Transition, Unknown, WorldFadeIn,
    cannot_equip, lock, look, pin, places, room_key, sound, trap,
};
pub use snapshot::{FORMAT as SNAPSHOT_FORMAT, OLDEST as SNAPSHOT_OLDEST};
pub use trade_desk::{TradeDesk, set_trade_approver};
pub use universe::{StashedCell, Universe, UniverseStep};
pub use universe_alone::CellAlone;
pub use universe_checkpoint::{Checkpoint, RowChange, RowKey, Rows, Written};
pub use universe_handoff::{Beginning, BoundAreas, upright};
pub use universe_io::{
    CELL_PARTS_FORMAT, CellParts, CellStep3Delta, RecordedCellLifecycle, UNIVERSE_HEAD_FORMAT,
    UNIVERSE_REC_FORMAT, UniverseHead, UniverseLoadError, UniverseLoadOutcome, UniverseLoadPolicy,
    UniverseRecordedTick, UniverseRecording, cell_frame_bytes, portals_bytes, read_cell_frame,
    read_portals,
};
pub use universe_newcomer::NewCharacter;
pub use universe_openings::{Opening, opening, shut_opening};
pub use universe_ports::{CraftAtPort, PortEntry, port_in_area, port_inside};
pub use universe_space::{FIRST_OWN_CELL, SpaceLife, THROUGH_SPACE};
pub use universe_stash::{IncrementalStash, StashedCellEntry};
pub use universe_traffic::fight_rules;
pub use universe_travel::{Origin, TravelEvent, TravelStep};
pub use universe_waits::{PortalWaits, SeatWish};
pub use visitors::{Visitor, Visitors};
pub use wire::{Since, Stored};
pub use world::LevelCraft;
pub use world::MOST_SKIP_S;
pub use world::arena;
pub use world::charting;
pub use world::cheats;
pub use world::containers;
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
pub(crate) use world::craft_systems::sensor_numbers;
pub use world::drivers;
pub use world::event_log;
pub use world::falls;
pub use world::ground_nav;
pub use world::item_uses;
pub use world::locks;
pub use world::objects;
pub use world::party;
pub use world::remains;
pub use world::stances::{played_ids, row_set};
pub use world::strikes;
pub use world::strikes::{player_punch_apart_m, player_punch_reach_m};
pub use world::switch;
pub use world::traps::carried_kits as carried_mine_kits;
pub use world::traps::next_kit as next_mine_kit;
pub use world::uses;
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
