//! The host's side of a universe with several cells.
//!
//! [`stepper`] steps the universe on a thread of its own. The crate has no
//! window, no picture and no sound, so a server without them uses the same code
//! as the game.

pub mod stepper;

pub use stepper::{UniverseSlot, UniverseStepped, UniverseStepper};
