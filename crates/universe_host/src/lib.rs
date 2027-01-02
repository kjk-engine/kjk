//! The host's side of a universe with several cells.
//!
//! [`stepper`] steps the universe on a thread of its own, and [`host`] is the
//! loop that connects it with the players' [`net::session::Server`]. [`handoff`] keeps
//! what goes from one universe of a server to another, and [`ferry`] does this on a thread.
//! [`directory`] tells the processes of a server where the others are. [`keeper`] saves a universe into a
//! database ([`storage`]) while the game goes on, and [`recorder`] records it. The crate
//! has no window, no picture and no sound, so a server without them uses the
//! same code as the game.

pub mod directory;
pub mod ferry;
pub mod handoff;
pub mod host;
pub mod keeper;
#[cfg(feature = "probes")]
pub mod probes;
pub mod recorder;
pub mod stepper;
pub mod storage;
pub mod view;

pub use ferry::Ferry;
pub use host::{
    CellChange, Cells, HostEvent, InsideLevel, Landed, NewCell, Passage, UniverseHost, Used,
};
pub use keeper::{Keeper, Kept, Pace, Writer};
pub use recorder::Recorder;
pub use stepper::{UniverseSlot, UniverseStepped, UniverseStepper};
