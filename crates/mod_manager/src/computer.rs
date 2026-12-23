//! The games that kjk finds on this computer. The mod service needs them for
//! two things: whether Jedi Academy is installed, because a mod that needs it
//! pauses without it, and the list of the player's own files
//! ([`crate::setup`]).
//!
//! The kjk program knows more places to look than this crate does, such as
//! the folders that the player chose in the launcher's Settings → Games. It
//! passes its own function in [`crate::Paths::games`].

use vfs::profile::JediAcademy;
use vfs::{Game, Install};

/// The games of this computer at one moment.
#[derive(Clone, Debug)]
pub struct Computer {
    pub installs: Vec<Install>,
    /// Whether Jedi Academy is installed. `--no-ja` turns it off.
    pub jedi_academy: JediAcademy,
}

/// A computer without a game.
impl Default for Computer {
    fn default() -> Computer {
        Computer::with(Vec::new())
    }
}

impl Computer {
    /// A computer with the games `installs`.
    pub fn with(installs: Vec<Install>) -> Computer {
        let found = installs
            .iter()
            .any(|install| install.game == Game::JediAcademy);
        Computer {
            installs,
            jedi_academy: JediAcademy::installed(found),
        }
    }

    /// The install of `game`, when kjk found one.
    pub fn get(&self, game: Game) -> Option<&Install> {
        self.installs.iter().find(|install| install.game == game)
    }

    /// The games that the environment and the stores' folders show.
    fn found() -> Computer {
        Computer::with(vfs::discover(|name| std::env::var(name).ok()).installs)
    }
}

/// How the mod service learns which games this computer has.
#[derive(Clone, Debug)]
pub enum Games {
    /// The function that looks for them. The service asks it each time, so
    /// that it sees a game that the player installs while the launcher runs.
    Ask(fn() -> Computer),
    /// These games, for a caller that knows them already.
    Fixed(Computer),
}

impl Default for Games {
    fn default() -> Games {
        Games::Ask(Computer::found)
    }
}

impl Games {
    pub fn now(&self) -> Computer {
        match self {
            Games::Ask(find) => find(),
            Games::Fixed(computer) => computer.clone(),
        }
    }
}
