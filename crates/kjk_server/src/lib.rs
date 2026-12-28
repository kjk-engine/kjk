//! A server of several universes without a window (docs/SERVER.md).
//!
//! Each process runs one universe ([`run::universe`]), and one more runs the directory that
//! tells them where the others are ([`run::directory`]). All of them read the same
//! [`Settings`]. What a universe looks like comes from a [`World`]. The program `kjk-server`
//! has the star systems and the vehicles that come with kjk and needs no files of a game
//! ([`Ports`]). A project with a program of its own can give it mods ([`Mods`]). The sample
//! `samples/projects/settlers` is such a program.

#[cfg(feature = "probes")]
pub mod game_probes;
mod ports;
#[cfg(feature = "probes")]
pub mod probes;
pub mod replay;
pub mod run;
mod settings;

pub use ports::{Mods, Ports};
pub use settings::{Settings, UniverseSettings};

use sim::{CellId, Level, Universe};
use universe_host::host::Cells;

/// What the universes of a server are made of.
pub trait World {
    /// The universe `nth` before anybody was in it, at the tick and the time `clock`.
    fn begin(&self, nth: u16, clock: (u64, u64)) -> Result<Universe, String>;

    /// The level of a cell of the universe `nth` that was saved. `module` is the name of its
    /// module, and it is empty when the cell has none.
    fn level_of(&self, nth: u16, cell: CellId, module: &str) -> Level;

    /// Which cells of the universe `nth` run, and where its new players begin.
    fn cells(&self, nth: u16) -> Box<dyn Cells>;

    /// Says what the save of a universe does not have, because it comes from the settings.
    fn settle(&self, _nth: u16, _universe: &mut Universe) {}
}
