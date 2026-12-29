//! A server of several universes without a window (docs/SERVER.md).
//!
//! Each process runs one universe ([`run::universe`]), and one more runs the directory that
//! tells them where the others are ([`run::directory`]). All of them read the same
//! [`Settings`]. What a universe looks like comes from a [`World`]. The program `kjk-server`
//! has the star systems and the vehicles that come with kjk ([`Ports`]). It needs no files of a
//! game. With the files of KOTOR it has the areas of KOTOR 1 as well. A project with a program
//! of its own can give it mods ([`Mods`]). The sample `samples/projects/settlers` is such a
//! program.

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

use std::cell::RefCell;

use sim::action::HostOrder;
use sim::{CellId, DeferredModEvent, Level, Universe, UniverseStep};
use universe_host::host::Cells;

/// Gives the saved cells of a universe their levels. A cell whose level the world cannot make
/// gets one with nothing in it, and [`Self::end`] says why. The universe must not go on then.
pub struct SavedLevels<'a> {
    world: &'a dyn World,
    nth: u16,
    wrong: RefCell<Option<String>>,
}

impl<'a> SavedLevels<'a> {
    pub fn new(world: &'a dyn World, nth: u16) -> Self {
        Self {
            world,
            nth,
            wrong: RefCell::new(None),
        }
    }

    /// The level of `cell`, which has the module `module` or none.
    pub fn of(&self, cell: CellId, module: &str) -> Level {
        let level = self.world.level_of(self.nth, cell, module);
        level.unwrap_or_else(|why| {
            self.wrong.borrow_mut().get_or_insert(why);
            Level::arena().as_open_space()
        })
    }

    /// The first reason why a level could not be made. When there is one, what was made with
    /// these levels is wrong, whether `made` is an error or not.
    pub fn end<T>(&self, made: Result<T, String>) -> Result<T, String> {
        self.wrong.take().map_or(made, Err)
    }
}

/// What the universes of a server are made of.
pub trait World {
    /// The universe `nth` before anybody was in it, at the tick and the time `clock`.
    fn begin(&self, nth: u16, clock: (u64, u64)) -> Result<Universe, String>;

    /// The level of a cell of the universe `nth` that was saved. `module` is the name of its
    /// module, and it is empty when the cell has none. The process ends when it cannot get a
    /// level.
    fn level_of(&self, nth: u16, cell: CellId, module: &str) -> Result<Level, String>;

    /// Which cells of the universe `nth` run, and where its new players begin.
    fn cells(&self, nth: u16) -> Box<dyn Cells>;

    /// Says what the save of a universe does not have, because it comes from the settings.
    fn settle(&self, _nth: u16, _universe: &mut Universe) {}
}

/// The part that a server program of a project has in its running universe, for example a log or
/// the connection to a database ([`run::universe_with`]).
pub trait Program {
    /// The universe has finished a tick. `step` has the state of every cell that ran, and
    /// `events` has everything that happened, before any limit of the mods. A number in an event
    /// can belong to somebody else later, so a log should have
    /// [`DeferredModEvent::permanent_ids`].
    ///
    /// The program hears of every tick once, in their order. After a crash the universe goes on
    /// from its last save, so the ticks since then come again.
    ///
    /// The answer is what the program changes in the universe
    /// ([`UniverseHost::order`](universe_host::UniverseHost::order)). A server that stops does
    /// not carry out the orders after its last tick. The event `vehicle.created` or
    /// `change.refused` says what became of an order for a ship.
    ///
    /// The server waits for this function, so it must not wait for a disk or for another
    /// computer. A thread of its own can do that.
    fn after(
        &mut self,
        step: &UniverseStep,
        events: &[DeferredModEvent],
    ) -> Vec<(Option<CellId>, HostOrder)>;
}

/// A program that only runs the server.
impl Program for () {
    fn after(
        &mut self,
        _: &UniverseStep,
        _: &[DeferredModEvent],
    ) -> Vec<(Option<CellId>, HostOrder)> {
        Vec::new()
    }
}
