//! The robe and cape solvers (`loose`) set up for a KOTOR body model and
//! stepped on its animated skeleton, for
//! https://github.com/kjk-engine/roadmap/issues/5. The game steps them in
//! play (`loose_parts`), and `loose-replay` steps them again on records of
//! play to count what goes wrong with the robe.
//!
//! This crate does not depend on the game, so a change to the solvers
//! rebuilds the replay in seconds.

pub mod dressed;
pub mod hair;
pub mod hilt;
pub mod load;
pub mod model;
pub mod pictures;
pub mod profiles;
pub mod record;
pub mod replay;
pub mod skin;
pub mod skull;
pub mod wearing;

pub use model::{Model, Skirt, fabric};
pub use wearing::{FULL_RATE, Wearing, at_rest};
