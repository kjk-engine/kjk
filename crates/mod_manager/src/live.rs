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
//!
//! Each connected client, such as an AI's `kjk mod mcp` or the launcher's
//! `kjk mod serve`, keeps an exclusive lock on a file in `<kjk>/mods/clients/`
//! in the same way ([`ClientFlag`]).

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use vfs::Game;

use crate::access::Access;
use crate::issues::Health;
use crate::store::{self, State};
use crate::{Error, Paths, Result, fsio, pending, scan, untrusted};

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
    /// The AI access mode and whether the player paused AI changes.
    pub access: Access,
    /// Whether the launcher is open, so that the player sees a waiting plan.
    pub launcher_open: bool,
    /// The plans, oldest first, with their status: `waiting`, `approved`,
    /// `rejected`, `stale` or `expired`.
    pub pending: Vec<Value>,
    /// The connected clients, such as an AI's MCP server.
    pub clients: Vec<Client>,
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
    /// Whether an AI made the change.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ai: bool,
    /// The AI session of the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The plan that the player approved for the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<String>,
    /// The slugs of the profiles that the change touched
    /// ([`store::Revision::touched`]).
    pub profiles: Vec<String>,
    /// The summary, which names archive files.
    pub untrusted_metadata: Value,
}

impl HistoryLine {
    pub fn of(revision: store::Revision) -> HistoryLine {
        HistoryLine {
            profiles: revision.touched(),
            rev: revision.rev,
            time: revision.time,
            actor: untrusted::clean(&revision.actor),
            ai: revision.ai,
            session: revision.session,
            plan: revision.plan,
            approved_by: revision.approved_by,
            untrusted_metadata: untrusted::metadata([("summary", revision.summary.into())]),
        }
    }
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
        let (_, health) = scan::check(paths, &slug, &profile);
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
                health,
            },
        );
    }
    let history = store::history_at(paths, state.rev, HISTORY_LINES)?
        .into_iter()
        .map(HistoryLine::of)
        .collect();
    let clients = clients(paths);
    Ok(Live {
        rev: state.rev,
        time: fsio::now(),
        active,
        profiles,
        history,
        running: running(paths),
        access: Access::of_settings(&settings),
        launcher_open: clients.iter().any(Client::is_launcher),
        pending: pending::live_list(paths, state.rev),
        clients,
    })
}

/// Rewrites `live.json` and answers what it wrote. It takes the mods
/// folder's lock, so that a program that commits a newer revision at the
/// same time cannot have its `live.json` replaced by an older one.
pub fn write(paths: &Paths) -> Result<Live> {
    let _lock = store::lock(paths)?;
    write_locked(paths)
}

/// Rewrites `live.json` for a caller that took the mods folder's lock
/// already. A second lock in the same process would wait for itself.
pub fn write_locked(paths: &Paths) -> Result<Live> {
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

/// One connected client, as `<kjk>/mods/clients/<id>.json` keeps it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Client {
    pub id: String,
    /// `launcher` for the launcher, `ai` for an AI's MCP server.
    pub kind: String,
    /// The name that the client sent, such as "Claude Code".
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// When the client connected, in seconds since the Unix epoch.
    pub since: u64,
}

/// The kind of the launcher's client.
pub const LAUNCHER: &str = "launcher";
/// The kind of an AI's client.
pub const AI: &str = "ai";

impl Client {
    fn is_launcher(&self) -> bool {
        self.kind == LAUNCHER
    }
}

/// A client's exclusive lock on `<kjk>/mods/clients/<id>.lock`. The client
/// keeps it for as long as it is connected. The operating system lets go of
/// the lock when the client ends or crashes, and the next [`clients`] call
/// then removes the client's files.
pub struct ClientFlag {
    file: Option<File>,
    id: String,
    paths: Paths,
}

impl ClientFlag {
    /// Marks a client of `kind` with the name `name` as connected.
    pub fn hold(
        paths: &Paths,
        kind: &str,
        name: &str,
        session: Option<String>,
    ) -> io::Result<ClientFlag> {
        let dir = paths.clients();
        std::fs::create_dir_all(&dir)?;
        let id = store::new_id("c");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(format!("{id}.lock")))?;
        file.lock()?;
        let client = Client {
            id: id.clone(),
            kind: kind.to_string(),
            name: untrusted::clean(name),
            session,
            since: fsio::now(),
        };
        fsio::write_json(&dir.join(format!("{id}.json")), &client)?;
        let _ = write(paths);
        Ok(ClientFlag {
            file: Some(file),
            id,
            paths: paths.clone(),
        })
    }
}

impl Drop for ClientFlag {
    fn drop(&mut self) {
        drop(self.file.take());
        remove_client(&self.paths, &self.id);
        let _ = write(&self.paths);
    }
}

fn remove_client(paths: &Paths, id: &str) {
    let dir = paths.clients();
    let _ = fsio::remove_file(&dir.join(format!("{id}.json")));
    let _ = fsio::remove_file(&dir.join(format!("{id}.lock")));
}

/// Whether a running client keeps the lock file of `id` locked.
fn connected(paths: &Paths, id: &str) -> bool {
    let Ok(file) = OpenOptions::new()
        .write(true)
        .open(paths.clients().join(format!("{id}.lock")))
    else {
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

/// The connected clients, oldest first. The files of a client that ended
/// without removing them are removed.
pub fn clients(paths: &Paths) -> Vec<Client> {
    let Ok(dir) = std::fs::read_dir(paths.clients()) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in dir.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let Some(id) = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
        else {
            continue;
        };
        match fsio::read_json::<Client>(&path) {
            Ok(Some(client)) if connected(paths, &id) => found.push(client),
            _ if !connected(paths, &id) => remove_client(paths, &id),
            _ => {}
        }
    }
    found.sort_by(|a, b| (a.since, &a.id).cmp(&(b.since, &b.id)));
    found
}

/// Whether the launcher is open on this kjk folder.
pub fn launcher_open(paths: &Paths) -> bool {
    clients(paths).iter().any(Client::is_launcher)
}
