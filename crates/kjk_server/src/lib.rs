//! A server of several universes without a window (docs/SERVER.md).
//!
//! Each process runs one universe ([`run::universe`]), and one more runs the directory that
//! tells them where the others are ([`run::directory`]). A small server runs all of this in one
//! process ([`run::all`]). All of them read the same [`Settings`]. What a universe looks like comes from a [`World`]. The program `kjk-server`
//! has the star systems and the vehicles that come with kjk ([`Ports`]), and the mods that the
//! settings name ([`ModList`]). It needs no files of a game. With the files of KOTOR it has the
//! areas of the game as well. A project with crates of its own needs a program of its own
//! ([`Mods`]). The sample `samples/projects/settlers` is such a program.

#[cfg(feature = "probes")]
pub mod game_probes;
mod mods;
mod ports;
#[cfg(feature = "probes")]
pub mod probes;
mod program;
pub mod replay;
pub mod run;
mod settings;

pub use mods::{ModList, Profiled};
pub use ports::{Mods, Ports, engine};
pub use program::{Program, Running};
pub use settings::{Settings, UniverseSettings};
pub use universe_host::Landed;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use net::wire::GameFingerprint;
use rules::RuleBook;
use sim::{
    CellFrame, CellId, Level, RecordedCellLifecycle, Universe, UniverseHead, UniverseRecording,
};
use universe_host::host::Cells;

/// Gives the saved cells of a universe their levels. A cell whose level the world cannot make
/// gets one with nothing in it, and [`Self::end`] says why. The universe must not go on then.
pub struct SavedLevels<'a> {
    world: &'a dyn World,
    nth: u16,
    /// Where the cells are.
    frames: BTreeMap<CellId, CellFrame>,
    wrong: RefCell<Option<String>>,
}

impl<'a> SavedLevels<'a> {
    /// The levels for the save `head` of the universe `nth`.
    pub fn new(world: &'a dyn World, nth: u16, head: &UniverseHead) -> Self {
        let stored = head
            .stashed
            .iter()
            .map(|(cell, entry)| (*cell, entry.frame));
        let frames = head.frames.iter().map(|(cell, frame)| (*cell, *frame));
        Self {
            world,
            nth,
            frames: frames.chain(stored).collect(),
            wrong: RefCell::new(None),
        }
    }

    /// The levels for a recording of the universe `nth`. Cells can begin while it runs.
    pub fn of_recording(world: &'a dyn World, nth: u16, recording: &UniverseRecording) -> Self {
        let mut levels = Self::new(world, nth, &recording.initial_head);
        for change in recording.ticks.iter().flat_map(|tick| &tick.lifecycle) {
            if let RecordedCellLifecycle::ActivateCell { cell, frame, .. } = change {
                levels.frames.insert(*cell, *frame);
            }
        }
        levels
    }

    /// The level of `cell`, which has the module `module` or none.
    pub fn of(&self, cell: CellId, module: &str) -> Level {
        let place = self.frames.get(&cell);
        let level = self.world.level_of(self.nth, cell, place, module);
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

    /// The level of a cell of the universe `nth` that was saved. `place` is where the cell is in
    /// the universe. `module` is the name of its module, and it is empty when the cell has none.
    /// The process ends when it cannot get a level.
    fn level_of(
        &self,
        nth: u16,
        cell: CellId,
        place: Option<&CellFrame>,
        module: &str,
    ) -> Result<Level, String>;

    /// Which cells of the universe `nth` run, and where its new players begin.
    fn cells(&self, nth: u16) -> Box<dyn Cells>;

    /// Says what the save of a universe does not have, because it comes from the settings.
    fn settle(&self, _nth: u16, _universe: &mut Universe) {}

    /// The rules of all universes. The games of the players need the same ones.
    fn rules(&self) -> Arc<RuleBook> {
        Arc::new(RuleBook::defaults())
    }

    /// The mods that the games of the players need as well (`net::wire::SERVER_MODS`). Without an
    /// answer nobody compares them.
    fn mods(&self) -> Option<GameFingerprint> {
        None
    }

    /// What looks at the universe `nth` after each tick and changes something in it. The world
    /// of kjk has nothing like that. The process makes it before it has the universe, and it can
    /// wait a long time for the universe. With an error the process does not start.
    fn program(&self, _nth: u16) -> Result<Option<Box<dyn Program>>, String> {
        Ok(None)
    }
}
