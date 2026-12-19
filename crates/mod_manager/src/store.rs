//! The service's state on disk: the revision counter with the undo and redo
//! stacks (`state.json`), one history file per revision, the profiles and
//! the active profiles in `settings.json`.

use std::collections::BTreeMap;
use std::fs;

use serde::{Deserialize, Serialize};
use vfs::Game;
use vfs::profile::Profile;

use crate::{Error, ErrorCode, Paths, Result, fsio};

/// `<kjk>/mods/state.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The newest revision. It starts at 0, before any change.
    pub rev: u64,
    /// The revisions that `undo` takes back, newest last.
    pub undo: Vec<u64>,
    /// The revisions that `redo` applies again, newest last.
    pub redo: Vec<u64>,
}

impl State {
    pub fn read(paths: &Paths) -> Result<State> {
        let file = paths.state();
        Ok(fsio::read_json(&file)
            .map_err(|error| Error::io(file.display(), error))?
            .unwrap_or_else(State::default))
    }
}

/// A value before and after a revision. `None` means that the file or the
/// key did not exist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub before: Option<String>,
    pub after: Option<String>,
}

/// One revision (`<kjk>/mods/history/<rev>.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    pub rev: u64,
    /// Seconds since the Unix epoch.
    pub time: u64,
    /// Who made the change, such as `You`, `Command line` or `Claude Code`.
    pub actor: String,
    pub summary: String,
    /// The commands as they were given.
    pub commands: Vec<serde_json::Value>,
    /// Each changed profile's file text, by slug.
    pub profiles: BTreeMap<String, Change>,
    /// Each changed `settings.json` key.
    pub settings: BTreeMap<String, Change>,
    /// The revision that this one took back, for an undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_of: Option<u64>,
    /// The revision that this one applied again, for a redo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redo_of: Option<u64>,
    /// Whether an AI made the change ([`crate::Caller::Ai`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ai: bool,
    /// The AI's session (plan section 9.4). One MCP connection is one
    /// session. At the command line, a session ends after ten minutes
    /// without a change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The plan that the player approved, for a change that waited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// Who approved the plan, for a change that waited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<String>,
}

impl Revision {
    pub fn read(paths: &Paths, rev: u64) -> Result<Revision> {
        let file = paths.revision(rev);
        fsio::read_json(&file)
            .map_err(|error| Error::io(file.display(), error))?
            .ok_or_else(|| {
                Error::bad(format!("revision {rev} does not exist")).hint("kjk mod history")
            })
    }

    /// The slugs of the profiles that the revision touched, sorted. These
    /// are the profiles whose files it changed, and the profiles that it
    /// made active or that stopped being active.
    pub fn touched(&self) -> Vec<String> {
        let switched = (self.settings.iter())
            .filter(|(key, _)| key.starts_with(crate::paths::ACTIVE_KEY_PREFIX))
            .flat_map(|(_, change)| [&change.before, &change.after])
            .flatten()
            .filter(|slug| crate::slug::is_slug(slug));
        (self.profiles.keys().chain(switched))
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

/// Takes the mods folder's lock (`<kjk>/mods/.lock`). Every program that
/// writes the mods' state takes it first and keeps it until the write ends.
pub fn lock(paths: &Paths) -> Result<fsio::Lock> {
    fsio::Lock::acquire(&paths.lock()).map_err(|error| Error::io(paths.lock().display(), error))
}

/// The newest revisions, newest first, at most `count` of them.
pub fn history(paths: &Paths, count: usize) -> Result<Vec<Revision>> {
    history_at(paths, State::read(paths)?.rev, count)
}

/// The revisions up to `rev`, newest first, at most `count` of them.
pub fn history_at(paths: &Paths, rev: u64, count: usize) -> Result<Vec<Revision>> {
    (1..=rev)
        .rev()
        .take(count)
        .filter(|rev| paths.revision(*rev).is_file())
        .map(|rev| Revision::read(paths, rev))
        .collect()
}

/// How long a command-line AI session lasts after its last change, in
/// seconds (plan section 9.4).
pub const CLI_SESSION_IDLE: u64 = 10 * 60;

/// The start of the session IDs that the command line makes. An MCP session
/// starts with `mcp-`, and a `kjk mod serve` connection with `serve-`.
pub const CLI_SESSION_PREFIX: &str = "cli-";

/// The command-line session of `actor` at `now`: the session of the
/// actor's newest command-line change, when that change is less than ten
/// minutes old, or else a new session. Plans that wait count as changes.
pub fn cli_session(paths: &Paths, actor: &str, now: u64) -> String {
    let fresh = |time: u64, session: &Option<String>| {
        now.saturating_sub(time) < CLI_SESSION_IDLE
            && session
                .as_deref()
                .is_some_and(|session| session.starts_with(CLI_SESSION_PREFIX))
    };
    let from_history = history(paths, crate::live::HISTORY_LINES)
        .unwrap_or_else(|_| Vec::new())
        .into_iter()
        .take_while(|revision| now.saturating_sub(revision.time) < CLI_SESSION_IDLE)
        .find(|revision| revision.actor == actor && fresh(revision.time, &revision.session))
        .map(|revision| (revision.time, revision.session));
    let from_plans = crate::pending::list(paths)
        .into_iter()
        .filter(|plan| plan.actor == actor && fresh(plan.created, &plan.session))
        .map(|plan| (plan.created, plan.session))
        .max_by_key(|(time, _)| *time);
    [from_history, from_plans]
        .into_iter()
        .flatten()
        .max_by_key(|(time, _)| *time)
        .and_then(|(_, session)| session)
        .unwrap_or_else(|| new_id(CLI_SESSION_PREFIX))
}

/// A new ID that starts with `prefix`, such as `cli-3f9a2c81d0e4`. It is
/// made from the time, the process and a counter, so two programs never
/// make the same one.
pub fn new_id(prefix: &str) -> String {
    let seed = fsio::unique_name(prefix);
    format!("{prefix}{}", &blake3::hash(seed.as_bytes()).to_hex()[..12])
}

/// `settings.json` as a map of keys to values, as the game keeps it.
pub fn read_settings(paths: &Paths) -> Result<serde_json::Map<String, serde_json::Value>> {
    match fs::read(&paths.settings) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| {
            Error::new(
                ErrorCode::Io,
                format!("{}: {error}", paths.settings.display()),
            )
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(error) => Err(Error::io(paths.settings.display(), error)),
    }
}

/// The slug of `game`'s active profile in `settings`.
pub fn active_in(
    settings: &serde_json::Map<String, serde_json::Value>,
    game: Game,
) -> Option<String> {
    settings
        .get(&Paths::active_key(game))
        .and_then(|value| value.as_str())
        .filter(|slug| crate::slug::is_slug(slug))
        .map(str::to_string)
}

/// The slugs of every profile, sorted.
pub fn profile_slugs(paths: &Paths) -> Vec<String> {
    let mut slugs: Vec<String> = fs::read_dir(paths.profiles())
        .map(|dir| {
            dir.flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let slug = name.strip_suffix(".toml")?;
                    crate::slug::is_slug(slug).then(|| slug.to_string())
                })
                .collect()
        })
        .unwrap_or_else(|_| Vec::new());
    slugs.sort();
    slugs
}

/// The text of the profile `slug`, or `None` when it does not exist.
pub fn read_profile_text(paths: &Paths, slug: &str) -> Result<Option<String>> {
    match fs::read_to_string(paths.profile(slug)) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::io(paths.profile(slug).display(), error)),
    }
}

/// The profile `slug`.
pub fn read_profile(paths: &Paths, slug: &str) -> Result<Profile> {
    let text = read_profile_text(paths, slug)?.ok_or_else(|| {
        Error::new(
            ErrorCode::ProfileNotFound,
            format!("there is no profile {slug:?}"),
        )
        .hint("kjk profile list")
    })?;
    Profile::from_toml(&text).map_err(|error| Error::bad(format!("profile {slug:?}: {error}")))
}

/// The slug of `game`'s Default profile.
pub fn default_slug(game: Game) -> String {
    format!("default-{}", game.key())
}

/// Sets an active profile for each game in `games` that has none, or
/// whose active profile's file is gone. That game then uses its Default
/// profile, which kjk makes when it is missing. The Default profile loads
/// what no profile loads ([`Profile::stock`]). A game whose active profile
/// exists is left alone, so a Default profile that the player deleted stays
/// deleted. These writes are no revision, because they change nothing that
/// the game loads.
pub fn ensure_defaults(paths: &Paths, games: &[Game]) -> Result<()> {
    let has_active = |settings: &serde_json::Map<String, serde_json::Value>, game: Game| {
        active_in(settings, game).is_some_and(|active| paths.profile(&active).is_file())
    };
    let needed = |settings: &serde_json::Map<String, serde_json::Value>| -> Vec<Game> {
        games
            .iter()
            .copied()
            .filter(|game| matches!(game, Game::Kotor1 | Game::Kotor2))
            .filter(|game| !has_active(settings, *game))
            .collect()
    };
    // Most starts find both games with an active profile and take no lock.
    if needed(&read_settings(paths)?).is_empty() {
        return Ok(());
    }
    let _lock = lock(paths)?;
    let mut settings = read_settings(paths)?;
    let games = needed(&settings);
    for &game in &games {
        let slug = default_slug(game);
        let file = paths.profile(&slug);
        if !file.exists() {
            let text = Profile::stock("Default", game).to_toml();
            fsio::write_atomic(&file, text.as_bytes())
                .map_err(|error| Error::io(file.display(), error))?;
        }
        settings.insert(Paths::active_key(game), slug.into());
    }
    if !games.is_empty() {
        write_settings(paths, &settings)?;
    }
    Ok(())
}

/// The start of every `settings.json` key that the mod service writes, such
/// as `mods.profile.tsl`. The game writes every other key.
pub const SERVICE_KEY_PREFIX: &str = "mods.";

/// How long the game waits for the mod service's lock before it writes its
/// settings without it. The service never keeps the lock for long, because
/// it copies a mod's files before it takes the lock.
pub const GAME_SETTINGS_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// Writes the game's own settings `values` to the settings file `file`.
///
/// The mod service changes the keys that start with `mods.` while the game
/// runs, such as when the player runs `kjk profile use`. The game read its
/// copy of those keys when it started, so its copy can be old. This function
/// therefore reads the file again and keeps the `mods.` keys that the file
/// has now, and it writes the game's other keys from `values`. When `file`
/// is the settings file of the kjk folder `paths`, it first waits up to
/// [`GAME_SETTINGS_WAIT`] for the mod service's lock.
pub fn write_game_settings(
    paths: Option<&Paths>,
    file: &std::path::Path,
    values: &BTreeMap<String, String>,
) -> std::io::Result<()> {
    let _lock = match paths.filter(|paths| paths.settings == file) {
        Some(paths) => fsio::Lock::acquire_within(&paths.lock(), GAME_SETTINGS_WAIT)?,
        None => None,
    };
    let on_disk: serde_json::Map<String, serde_json::Value> = match fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| serde_json::Map::new()),
        Err(_) => serde_json::Map::new(),
    };
    let service = |key: &str| key.starts_with(SERVICE_KEY_PREFIX);
    let mut merged: BTreeMap<String, String> = values
        .iter()
        .filter(|(key, _)| !service(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    for (key, value) in on_disk.into_iter().filter(|(key, _)| service(key)) {
        let text = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_string);
        merged.insert(key, text);
    }
    let text = serde_json::to_string_pretty(&merged).map_err(std::io::Error::other)?;
    fsio::write_atomic(file, text.as_bytes())
}

/// Writes `settings` back to `settings.json`.
pub fn write_settings(
    paths: &Paths,
    settings: &serde_json::Map<String, serde_json::Value>,
) -> Result<()> {
    fsio::write_json(&paths.settings, settings)
        .map_err(|error| Error::io(paths.settings.display(), error))
}
