//! The engine's core types, which know nothing of KOTOR or Jedi Academy.
//!
//! `sim` builds the game's world on them, and the mod host will use the same
//! types without depending on `sim`. The crate depends only on `mod_abi`.
//! `docs/SIM.md` (section "The core crate") says what belongs here.

pub mod campaign;
pub mod cold_cx;
pub mod costs;
pub mod craft;
mod craft_pos;
pub mod events;
pub mod faction;
mod hash;
pub mod hooks;
mod id;
mod id_counter;
pub mod interact;
mod intern;
mod limits;
pub mod math;
pub mod prices;
pub mod quat;
pub mod rng;
mod row;
pub mod screens;
pub mod services;
pub mod sim_v7;
pub mod systems;
pub mod tables;
pub mod universe;
pub mod wire;

pub use craft_pos::{CRAFT_STEPS_PER_M, CraftPos};
pub use hash::SnapshotHash;
pub use id::{CellId, LocalOwnerKey, SimId, id_space};
pub use id_counter::{
    CampaignIdAllocator, CellIds, EffectIds, EntityIds, ID_BLOCK, IdCounter, IdKind, IdMarks,
    IdShare, IdSpan, IdsExhausted, IdsShared, ItemIds, MAX_SHARES, UniverseId,
};
pub use intern::{InternId, PartInstanceId};
pub use limits::{OutOfLimits, within};
pub use quat::DetQuat;
pub use rng::SimRng;
pub use row::ComponentRow;
pub use universe::{
    CELLS_OF_A_PLAYER, CellFrame, CellKind, CrossingEntry, DEFAULT_ACTIVE_CELLS, FRAME_STEP_MM,
    FrameForces, FrameMotion, FramePos, GravityField, Joint, MAX_ACTIVE_CELLS, MAX_ORIGIN_MM,
    MOST_FRAMES_ABOVE, Medium, ModuleTransition, Portal, PortalSpec, Rebase, RigidXform, Tier,
    TimeRule, TransitionRule, UniverseMode, cells_for, derive_cell_rng_streams, frame_and_parents,
    frame_xform, world_origin_mm,
};
pub use wire::DecodeError;
