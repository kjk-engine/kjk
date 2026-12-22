//! The engine's core types, which know nothing of KOTOR or Jedi Academy.
//!
//! `sim` builds the game's world on them, and the mod host will use the same
//! types without depending on `sim`. The crate depends only on `mod_abi`.
//! `docs/SIM.md` (section "The core crate") says what belongs here.

pub mod cold_cx;
pub mod events;
mod hash;
pub mod hooks;
mod id;
mod id_counter;
mod limits;
pub mod math;
pub mod rng;
mod row;
pub mod sim_v7;
pub mod universe;
pub mod wire;

pub use hash::SnapshotHash;
pub use id::{CellId, LocalOwnerKey, SimId, id_space};
pub use id_counter::{
    CampaignIdAllocator, CellIds, EffectIds, EntityIds, ID_BLOCK, IdCounter, IdKind, IdSpan,
    IdsExhausted, IdsShared, ItemIds, UniverseId,
};
pub use limits::{OutOfLimits, within};
pub use rng::SimRng;
pub use row::ComponentRow;
pub use universe::{
    CellFrame, CellKind, CrossingEntry, DEFAULT_ACTIVE_CELLS, FRAME_STEP_MM, FrameMotion, FramePos,
    MAX_ACTIVE_CELLS, MAX_ORIGIN_MM, ModuleTransition, Portal, PortalSpec, Rebase, RigidXform,
    TimeRule, TransitionRule, UniverseMode, derive_cell_rng_streams, frame_and_parents,
    frame_xform, world_origin_mm,
};
pub use wire::DecodeError;
