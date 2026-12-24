//! The host's side of a universe with several cells.
//!
//! [`stepper`] steps the universe on a thread of its own, and [`host`] is the
//! loop that connects it with the players' [`net::session::Server`]. [`handoff`] keeps
//! what goes from one universe of a server to another. The crate
//! has no window, no picture and no sound, so a server without them uses the
//! same code as the game.

pub mod handoff;
pub mod host;
#[cfg(feature = "probes")]
pub mod probes;
pub mod stepper;
pub mod view;

pub use host::{CellChange, Cells, HostEvent, Landed, NewCell, UniverseHost, Used};
pub use stepper::{UniverseSlot, UniverseStepped, UniverseStepper};
