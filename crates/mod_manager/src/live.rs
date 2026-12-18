//! `live.json` (plan section 5.5) and whether kjk is running.
//!
//! The service rewrites `<kjk>/mods/live.json` after every change. The
//! launcher, the game and an AI read it to learn the current state without
//! starting a process.
//!
//! A running game keeps a shared lock on `<kjk>/mods/running.lock`
//! ([`Running`]). The service tries an exclusive lock on the same file. When
//! that fails, kjk is running. The operating system lets go of the lock when
//! the game ends or crashes, so a crash never leaves kjk marked as running.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;

use serde::Serialize;
use vfs::Game;

use crate::issues::{self, Health};
use crate::store::{self, State};
use crate::{Error, Paths, Result, fsio};

/// How many revisions `live.json` lists.
pub const HISTORY_LINES: usize = 50;

/// The content of `live.json`.
#[derive(Clone, Debug, Serialize)]
pub struct Live {
    pub rev: u64,
    /// When the file was written, in seconds since the Unix epoch.
    pub time: u64,
    /// The slug of each game's active profile, by game key.
    pub active: BTreeMap<String, String>,
    pub profiles: BTreeMap<String, LiveProfile>,
    /// The newest revisions, newest first.
    pub history: Vec<HistoryLine>,
    /// Whether kjk is running.
    pub running: bool,
    /// The plans that wait for approval. Milestone M2 fills the list.
    pub pending: Vec<serde_json::Value>,
    /// The connected AI clients. Milestone M3 fills the list.
    pub clients: Vec<String>,
}

/// One profile in `live.json`.
#[derive(Clone, Debug, Serialize)]
pub struct LiveProfile {
    pub name: String,
    pub game: &'static str,
    pub locked: bool,
    /// How many mods the profile lists, on or off.
    pub mods: usize,
    pub health: Health,
}

/// One revision in `live.json`.
#[derive(Clone, Debug, Serialize)]
pub struct HistoryLine {
    pub rev: u64,
    pub time: u64,
    pub actor: String,
    pub summary: String,
}

/// The current state, as `live.json` records it.
pub fn build(paths: &Paths) -> Result<Live> {
    let state = State::read(paths)?;
    let settings = store::read_settings(paths)?;
    let active = Game::ALL
        .iter()
        .filter_map(|game| {
            store::active_in(&settings, *game).map(|slug| (game.key().to_string(), slug))
        })
        .collect();
    let mut profiles = BTreeMap::new();
    for slug in store::profile_slugs(paths) {
        let Ok(profile) = store::read_profile(paths, &slug) else {
            continue;
        };
        let found = issues::offline(&profile, &paths.profiles());
        profiles.insert(
            slug,
            LiveProfile {
                name: profile.name.clone(),
                game: profile.game.key(),
                locked: profile.manager.locked,
                mods: profile
                    .layers
                    .iter()
                    .filter(|layer| !layer.kind.is_foundation())
                    .count(),
                health: Health::of(&found, false),
            },
        );
    }
    let history = store::history(paths, HISTORY_LINES)?
        .into_iter()
        .map(|revision| HistoryLine {
            rev: revision.rev,
            time: revision.time,
            actor: revision.actor,
            summary: revision.summary,
        })
        .collect();
    Ok(Live {
        rev: state.rev,
        time: fsio::now(),
        active,
        profiles,
        history,
        running: running(paths),
        pending: Vec::new(),
        clients: Vec::new(),
    })
}

/// Rewrites `live.json` and answers what it wrote.
pub fn write(paths: &Paths) -> Result<Live> {
    let live = build(paths)?;
    fsio::write_json(&paths.live(), &live)
        .map_err(|error| Error::io(paths.live().display(), error))?;
    Ok(live)
}

fn open_running(paths: &Paths) -> io::Result<File> {
    let path = paths.running();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

/// Whether a kjk game is running on this kjk folder.
pub fn running(paths: &Paths) -> bool {
    if !paths.running().exists() {
        return false;
    }
    let Ok(file) = open_running(paths) else {
        return false;
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(_)) => false,
    }
}

/// The running game's shared lock on `running.lock`. The game keeps it for
/// as long as it runs. Taking the lock and letting it go both rewrite
/// `live.json`, so that the launcher sees at once whether kjk runs.
pub struct Running {
    file: Option<File>,
    paths: Paths,
}

impl Running {
    /// Takes the shared lock. Two games on one kjk folder can both take it.
    pub fn hold(paths: &Paths) -> io::Result<Running> {
        let file = open_running(paths)?;
        file.lock_shared()?;
        let _ = write(paths);
        Ok(Running {
            file: Some(file),
            paths: paths.clone(),
        })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = write(&self.paths);
    }
}
