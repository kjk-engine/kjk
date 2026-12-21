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
pub mod math;
pub mod rng;
mod row;
pub mod sim_v7;
pub mod wire;

pub use hash::SnapshotHash;
pub use id::{CellId, LocalOwnerKey, SimId, id_space};
pub use rng::SimRng;
pub use row::ComponentRow;
pub use wire::DecodeError;
