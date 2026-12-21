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
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use vfs::Game;

use crate::access::Access;
use crate::folders::Folders;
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
    /// The games that the running kjk programs play ([`Playing`]). kjk can
    /// run without a game, for example in its main menu.
    pub playing: Vec<Playing>,
    /// The AI access mode and whether the player paused AI changes.
    pub access: Access,
    /// Whether the launcher is open, so that the player sees a waiting plan.
    pub launcher_open: bool,
    /// The plans, oldest first, with their status: `waiting`, `approved`,
    /// `rejected`, `stale` or `expired`.
    pub pending: Vec<Value>,
    /// The connected clients, such as an AI's MCP server.
    pub clients: Vec<Client>,
    /// The library folder and whether kjk keeps the original archives.
    pub folders: Folders,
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
    /// The slugs of the mods that the change touched
    /// ([`store::Revision::touched_mods`]).
    pub mods: Vec<String>,
    /// The revision that this one took back, for an undo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo_of: Option<u64>,
    /// The revision that this one applied again, for a redo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redo_of: Option<u64>,
    /// The summary, which names archive files.
    pub untrusted_metadata: Value,
}

impl HistoryLine {
    pub fn of(revision: store::Revision) -> HistoryLine {
        HistoryLine {
            profiles: revision.touched(),
            mods: revision.touched_mods(),
            undo_of: revision.undo_of,
            redo_of: revision.redo_of,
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
        playing: playing(paths),
        access: Access::of_settings(&settings),
        launcher_open: clients.iter().any(Client::is_launcher),
        pending: pending::live_list(paths, state.rev),
        clients,
        folders: Folders::read(paths),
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// A program's exclusive lock on `<dir>/<id>.lock`, next to the file
/// `<dir>/<id>.json` that says what the program is. The program keeps the
/// lock for as long as it runs. The operating system lets go of the lock
/// when the program ends or crashes, and the next [`marks`] call then
/// removes the program's files.
struct Mark {
    file: Option<File>,
    dir: PathBuf,
    id: String,
    paths: Paths,
}

impl Mark {
    /// Takes the lock of the new mark `id` in `dir` and writes `about` next
    /// to it. It rewrites `live.json`.
    fn hold(paths: &Paths, dir: PathBuf, id: String, about: &impl Serialize) -> io::Result<Mark> {
        std::fs::create_dir_all(&dir)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(format!("{id}.lock")))?;
        file.lock()?;
        fsio::write_json(&dir.join(format!("{id}.json")), about)?;
        let _ = write(paths);
        Ok(Mark {
            file: Some(file),
            dir,
            id,
            paths: paths.clone(),
        })
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        drop(self.file.take());
        remove_mark(&self.dir, &self.id);
        let _ = write(&self.paths);
    }
}

fn remove_mark(dir: &Path, id: &str) {
    let _ = fsio::remove_file(&dir.join(format!("{id}.json")));
    let _ = fsio::remove_file(&dir.join(format!("{id}.lock")));
}

/// Whether a running program keeps the lock file of the mark `id` in `dir`
/// locked.
fn held(dir: &Path, id: &str) -> bool {
    let Ok(file) = OpenOptions::new()
        .write(true)
        .open(dir.join(format!("{id}.lock")))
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

/// What each mark in `dir` says, for the marks whose programs still run.
/// The files of a mark whose program ended are removed.
fn marks<T: DeserializeOwned>(dir: &Path) -> Vec<T> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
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
        match fsio::read_json::<T>(&path) {
            Ok(Some(about)) if held(dir, &id) => found.push(about),
            _ if !held(dir, &id) => remove_mark(dir, &id),
            _ => {}
        }
    }
    found
}

/// A client's mark in `<kjk>/mods/clients/` ([`Mark`]). The client keeps it
/// for as long as it is connected.
pub struct ClientFlag {
    _mark: Mark,
}

impl ClientFlag {
    /// Marks a client of `kind` with the name `name` as connected.
    pub fn hold(
        paths: &Paths,
        kind: &str,
        name: &str,
        session: Option<String>,
    ) -> io::Result<ClientFlag> {
        let id = store::new_id("c");
        let client = Client {
            id: id.clone(),
            kind: kind.to_string(),
            name: untrusted::clean(name),
            session,
            since: fsio::now(),
        };
        Mark::hold(paths, paths.clients(), id, &client).map(|_mark| ClientFlag { _mark })
    }
}

/// The connected clients, oldest first. The files of a client that ended
/// without removing them are removed.
pub fn clients(paths: &Paths) -> Vec<Client> {
    let mut found: Vec<Client> = marks(&paths.clients());
    found.sort_by(|a, b| (a.since, &a.id).cmp(&(b.since, &b.id)));
    found
}

/// Whether the launcher is open on this kjk folder.
pub fn launcher_open(paths: &Paths) -> bool {
    clients(paths).iter().any(Client::is_launcher)
}

/// A game that a running kjk plays, as `<kjk>/mods/playing/<id>.json`
/// keeps it. kjk writes it when a game session starts, such as a new game
/// or a loaded save, and removes it when the player goes back to the main
/// menu or kjk ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playing {
    /// The game key, `k1` or `tsl`.
    pub game: String,
    /// The slug of the profile that the game plays. It is `None` when kjk
    /// plays a profile file outside the profiles folder.
    #[serde(default)]
    pub profile: Option<String>,
    /// The profile's name.
    #[serde(default)]
    pub name: Option<String>,
    /// When the game session started, in seconds since the Unix epoch.
    pub since: u64,
}

/// The mark of the game that a running kjk plays ([`Mark`]). kjk keeps it
/// while the game session runs.
pub struct PlayingFlag {
    _mark: Mark,
}

impl PlayingFlag {
    /// Marks `game` as played with the profile `profile`, whose name is
    /// `name`.
    pub fn hold(
        paths: &Paths,
        game: Game,
        profile: Option<String>,
        name: Option<String>,
    ) -> io::Result<PlayingFlag> {
        let playing = Playing {
            game: game.key().to_string(),
            profile,
            name,
            since: fsio::now(),
        };
        Mark::hold(paths, paths.playing(), store::new_id("g"), &playing)
            .map(|_mark| PlayingFlag { _mark })
    }
}

/// The games that running kjk programs play, oldest first. Two kjk
/// programs can run on one kjk folder at the same time.
pub fn playing(paths: &Paths) -> Vec<Playing> {
    let mut found: Vec<Playing> = marks(&paths.playing());
    found.sort_by(|a, b| (a.since, &a.game, &a.profile).cmp(&(b.since, &b.game, &b.profile)));
    found
}

/// What changes without a new revision: whether kjk runs and which game it
/// plays, the AI access, the plans that wait for the player, the connected
/// clients and the mods folders. `kjk mod serve` sends a `state` message
/// when any of it changes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LiveState {
    pub running: bool,
    pub playing: Vec<Playing>,
    pub access: Access,
    /// The IDs of the plans that wait for the player, oldest first.
    pub waiting: Vec<String>,
    pub clients: Vec<Client>,
    pub folders: Folders,
}

/// The [`LiveState`] now.
pub fn state(paths: &Paths) -> LiveState {
    LiveState {
        running: running(paths),
        playing: playing(paths),
        access: Access::read(paths).unwrap_or_else(|_| Access::default()),
        waiting: (pending::views(paths)
            .unwrap_or_else(|_| Vec::new())
            .into_iter())
        .filter(|view| view.status == pending::Status::Waiting)
        .map(|view| view.plan_id)
        .collect(),
        clients: clients(paths),
        folders: Folders::read(paths),
    }
}
