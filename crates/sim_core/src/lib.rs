//! The engine's core types, which know nothing of KOTOR or Jedi Academy.
//!
//! `sim` builds the game's world on them, and the mod host will use the same
//! types without depending on `sim`. The crate depends only on `bevy_ecs`,
//! `blake3` and `mod_abi`. `docs/SIM.md` (section "The core crate") says what belongs
//! here.

mod hash;
pub mod hooks;
mod id;
pub mod math;
pub mod rng;
pub mod stages;
pub mod wire;

pub use hash::SnapshotHash;
pub use id::SimId;
pub use rng::SimRng;
pub use stages::{Phase, Stage};
pub use wire::DecodeError;
