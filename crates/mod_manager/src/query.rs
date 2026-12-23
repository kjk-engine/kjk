//! The questions that change nothing: `status`, `list`, `issues`, `files`,
//! `library`, `profiles` and `history` (plan section 9.2).
//!
//! In JSON, the text that comes from mods' archives goes in
//! `untrusted_metadata` (plan section 9.5).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Serialize, Serializer};
use serde_json::json;
use vfs::Game;
use vfs::profile::{LayerKind, Profile, ProfileLayer};

use crate::bus::{Service, Target};
use crate::issues::{Health, Issue};
use crate::library::{self, Entry};
use crate::scan::{self, Checks};
use crate::setup::{self, Setup};
use crate::store::{self, Revision, State};
use crate::{Error, Paths, Result, fsio, live, untrusted};

/// The answer of `status`.
#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub rev: u64,
    pub running: bool,
    /// The games that the running kjk programs play, with their profiles.
    /// It is empty while kjk shows its main menu.
    pub playing: Vec<live::Playing>,
    pub games: Vec<GameStatus>,
}

/// One game in `status`.
#[derive(Clone, Debug, Serialize)]
pub struct GameStatus {
    pub game: &'static str,
    /// The slug of the active profile.
    pub active: Option<String>,
    /// The name of the active profile.
    pub name: Option<String>,
    pub health: Option<Health>,
}

pub fn status(paths: &Paths) -> Result<Status> {
    let settings = store::read_settings(paths)?;
    let games = [Game::Kotor1, Game::Kotor2]
        .into_iter()
        .map(|game| {
            let active = store::active_in(&settings, game);
            let profile = active
                .as_deref()
                .and_then(|slug| store::read_profile(paths, slug).ok());
            GameStatus {
                game: game.key(),
                name: profile.as_ref().map(|profile| profile.name.clone()),
                health: (profile.as_ref())
                    .zip(active.as_deref())
                    .map(|(profile, slug)| scan::check(paths, slug, profile).1),
                active,
            }
        })
        .collect();
    Ok(Status {
        rev: State::read(paths)?.rev,
        running: live::running(paths),
        playing: live::playing(paths),
        games,
    })
}

/// One mod in `list`. In JSON, the install option and the hidden files go
/// in `untrusted_metadata`, because their names come from the mod.
#[derive(Clone, Debug, Serialize)]
pub struct ModRow {
    #[serde(serialize_with = "untrusted::shown")]
    pub name: String,
    pub kind: &'static str,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The install option of a TSLPatcher mod.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
    pub pinned: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_files: Vec<String>,
    /// The library entry (`<id>@<version>`) that the mod's files come from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<String>,
    /// The code of the problem that pauses the mod.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused: Option<&'static str>,
    /// The mod's display title ([`title_of`]). In JSON it goes in
    /// `untrusted_metadata`, because the mod's author wrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Where the title comes from: [`MOD_TOML`] or [`FILE_NAME`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_from: Option<&'static str>,
}

/// A title from the mod's `mod.toml`, or from the manifest inside a
/// `.kjkmod` file.
pub const MOD_TOML: &str = "mod_toml";
/// A title from the name of the archive or the folder that the mod came
/// from, because the mod has no `mod.toml`.
pub const FILE_NAME: &str = "file_name";

/// The answer of `list`.
#[derive(Clone, Debug, Serialize)]
pub struct Listing {
    pub profile: String,
    pub name: String,
    pub game: &'static str,
    pub locked: bool,
    pub rev: u64,
    #[serde(serialize_with = "wrapped_rows")]
    pub mods: Vec<ModRow>,
    pub health: Health,
    pub issues: Vec<Issue>,
    /// The profile's groups of mods, in the order that the player made
    /// them. Each group lists its mods in load order. A mod is in at most
    /// one group.
    pub groups: Vec<Group>,
    /// The game, Jedi Academy, the Override folder and the Steam Workshop
    /// items in this profile.
    pub setup: Setup,
}

/// A group of mods in `list` (`[[manager.groups]]` in the profile).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Group {
    pub name: String,
    /// The layer names of the group's mods.
    #[serde(serialize_with = "untrusted::all_shown")]
    pub mods: Vec<String>,
}

/// The fields of a mod row that come from the mod. The path names the mod's
/// folder or archive.
const ROW_TEXT: [&str; 4] = ["path", "option", "hidden_files", "title"];

fn wrapped_rows<S: Serializer>(rows: &[ModRow], out: S) -> std::result::Result<S::Ok, S::Error> {
    out.collect_seq(
        rows.iter()
            .map(|row| untrusted::moved(untrusted::json(row), &ROW_TEXT)),
    )
}

/// Whether the profile path `path` (relative to `base`) points into `dir`.
pub(crate) fn points_into(base: &Path, path: &Path, dir: &Path) -> bool {
    crate::paths::clean(&base.join(path)).starts_with(crate::paths::clean(dir))
}

pub fn list(service: &Service, target: &Target) -> Result<Listing> {
    let paths = &service.paths;
    let slug = service.resolve(target)?;
    let profile = store::read_profile(paths, &slug)?;
    let (found, health) = scan::check(paths, &slug, &profile);
    let entries = library::entries(paths)?;
    Ok(Listing {
        mods: rows(paths, &profile, &found, &entries),
        name: profile.name.clone(),
        game: profile.game.key(),
        locked: profile.manager.locked,
        rev: State::read(paths)?.rev,
        groups: (profile.manager.groups.iter())
            .map(|group| Group {
                name: group.name.clone(),
                mods: group.mods.clone(),
            })
            .collect(),
        health,
        issues: found,
        setup: setup::read(paths, &profile),
        profile: slug,
    })
}

/// The issues of the profile `target`: the quick ones, and those of the last
/// full check. With `checks`, the full check runs now, and the service keeps
/// what it found, so that every health line counts it.
pub fn issues(
    service: &Service,
    target: &Target,
    checks: Option<&dyn Checks>,
) -> Result<Vec<Issue>> {
    let paths = &service.paths;
    let slug = service.resolve(target)?;
    if let Some(checks) = checks {
        full_check(paths, &slug, checks)?;
    }
    let profile = store::read_profile(paths, &slug)?;
    Ok(scan::check(paths, &slug, &profile).0)
}

/// Runs the full check of the profile `slug` and keeps what it found.
/// Answers what the check depends on.
pub(crate) fn full_check(paths: &Paths, slug: &str, checks: &dyn Checks) -> Result<scan::Basis> {
    // The time, the revision and the profile are read together under the
    // lock, so that the stored check names the revision of the profile that
    // it checked, and a later time means a newer profile.
    let (checked, profile) = {
        let _lock = store::lock(paths)?;
        let checked = scan::Checked {
            rev: State::read(paths)?.rev,
            started: fsio::now_micros(),
        };
        (checked, store::read_profile(paths, slug)?)
    };
    let basis = scan::Basis::of(paths, &profile);
    let found = checks.install_issues(paths, slug, &profile)?;
    let _lock = store::lock(paths)?;
    // A check that started later and ended first is newer, so it stays.
    if !scan::load(paths, slug).is_some_and(|stored| checked.is_older_than(&stored)) {
        scan::save(paths, slug, &profile, &basis, checked, &found)?;
        let _ = live::write_locked(paths);
    }
    Ok(basis)
}

/// The answer of `check`: the health of a profile after its full check.
#[derive(Clone, Debug, Serialize)]
pub struct Checked {
    pub profile: String,
    pub health: Health,
}

/// The health of the profile `slug` with the issues of its last full check.
pub(crate) fn checked(paths: &Paths, slug: &str) -> Result<Checked> {
    let profile = store::read_profile(paths, slug)?;
    Ok(Checked {
        health: scan::check(paths, slug, &profile).1,
        profile: slug.to_string(),
    })
}

fn rows(paths: &Paths, profile: &Profile, found: &[Issue], entries: &[Entry]) -> Vec<ModRow> {
    let base = paths.profiles();
    let library = paths.library();
    profile
        .layers
        .iter()
        .map(|layer| {
            let entry = layer.path.as_ref().and_then(|path| {
                (entries.iter()).find(|entry| points_into(&base, path, &entry.dir_in(&library)))
            });
            let (title, title_from) = title_of(&base, &library, layer, entry).unzip();
            ModRow {
                name: layer.name.clone(),
                kind: layer.kind.as_str(),
                enabled: layer.enabled,
                path: layer.path.as_ref().map(|path| path.display().to_string()),
                option: layer.namespace.clone(),
                pinned: profile.manager.pins.contains(&layer.name),
                hidden_files: layer.hidden_files.clone(),
                library: entry.map(Entry::key),
                paused: found
                    .iter()
                    .find(|issue| issue.paused.as_deref() == Some(layer.name.as_str()))
                    .map(|issue| issue.code),
                title,
                title_from,
            }
        })
        .collect()
}

/// The display title of the mod `layer`, and where the title comes from. A
/// mod in the library has the name that kjk read when the player added it:
/// the name in its `mod.toml`, or else the name of its archive or folder. A
/// mod outside the library, such as one in My mods, has the name in its
/// `mod.toml`. A part of the game has no title. The kjk mod index (plan
/// section 13.1) does not exist yet, so no title comes from it.
fn title_of(
    base: &Path,
    library: &Path,
    layer: &ProfileLayer,
    entry: Option<&Entry>,
) -> Option<(String, &'static str)> {
    if layer.kind.is_foundation() {
        return None;
    }
    if let Some(entry) = entry {
        let manifest = entry.layer_kind == "kjkmod"
            || entry
                .dir_in(library)
                .join("files")
                .join("mod.toml")
                .is_file();
        let from = if manifest { MOD_TOML } else { FILE_NAME };
        return Some((entry.name.clone(), from));
    }
    let path = base.join(layer.path.as_ref()?);
    let manifest = match layer.kind {
        LayerKind::ModFolder => record::ModManifest::from_file(&path.join("mod.toml")).ok(),
        LayerKind::KjkMod => {
            (record::ModSource::open(&path).ok()).and_then(|source| source.manifest().ok())
        }
        _ => None,
    }?;
    Some((manifest.name, MOD_TOML))
}

/// How many matched file names `files` sends per mod in JSON, at most. The
/// match's `file_count` says how many files matched in all.
pub const FILE_SEARCH_LIMIT: usize = 20;

/// The answer of `files`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileSearch {
    pub profile: String,
    pub query: String,
    pub matches: Vec<FileSearchMatch>,
}

/// One mod whose shipped files match `files`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSearchMatch {
    /// The layer name of the mod.
    pub layer: String,
    /// How many unique file names matched in this mod.
    pub file_count: usize,
    /// The first [`FILE_SEARCH_LIMIT`] matched file names, sorted.
    pub files: Vec<String>,
}

impl Serialize for FileSearchMatch {
    fn serialize<S: Serializer>(&self, out: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = out.serialize_map(Some(3))?;
        map.serialize_entry("mod", &untrusted::clean(&self.layer))?;
        map.serialize_entry("file_count", &self.file_count)?;
        map.serialize_entry(
            untrusted::KEY,
            &untrusted::metadata([("files", json!(self.files))]),
        )?;
        map.end()
    }
}

/// Searches the file names shipped by the mods of the profile `target`.
/// Case does not matter. Parts of the game are skipped.
pub fn files(service: &Service, target: &Target, raw_query: &str) -> Result<FileSearch> {
    let query = raw_query.trim().to_string();
    let needle = query.to_ascii_lowercase();
    if needle.is_empty() {
        return Err(Error::bad("files needs text to search for"));
    }
    let paths = &service.paths;
    let slug = service.resolve(target)?;
    let profile = store::read_profile(paths, &slug)?;
    let base = paths.profiles();
    let mut matches = Vec::new();
    for layer in (profile.layers.iter()).filter(|layer| !layer.kind.is_foundation()) {
        let Some(raw) = layer.path.as_ref() else {
            continue;
        };
        let full = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            base.join(raw)
        };
        let found: BTreeSet<String> = layer_files(layer.kind, &full)
            .into_iter()
            .filter(|rel| rel.to_ascii_lowercase().contains(&needle))
            .collect();
        if !found.is_empty() {
            let file_count = found.len();
            let files = found.into_iter().take(FILE_SEARCH_LIMIT).collect();
            matches.push(FileSearchMatch {
                layer: layer.name.clone(),
                file_count,
                files,
            });
        }
    }
    Ok(FileSearch {
        profile: slug,
        query,
        matches,
    })
}

/// The relative file paths shipped by one mod layer, with forward slashes.
fn layer_files(kind: LayerKind, full: &Path) -> Vec<String> {
    match kind {
        LayerKind::ModFolder | LayerKind::TslPatch if full.is_dir() => crate::import::walk(full)
            .map(|entries| {
                entries
                    .into_iter()
                    .map(|(rel, _)| rel.replace('\\', "/"))
                    .collect()
            })
            .unwrap_or_else(|_| Vec::new()),
        LayerKind::KjkMod if full.is_file() => vfs::kjkm::KjkmArchive::open(full)
            .map(|archive| {
                archive
                    .entries()
                    .iter()
                    .map(|entry| entry.path.replace('\\', "/"))
                    .collect()
            })
            .unwrap_or_else(|_| Vec::new()),
        _ => Vec::new(),
    }
}

/// The result of `files` as plain text, with file names cleaned.
pub fn files_text(found: &FileSearch) -> String {
    if found.matches.is_empty() {
        return untrusted::clean(&format!(
            "No mod in {} has a file matching {}.",
            found.profile, found.query
        ));
    }
    let mut lines = Vec::new();
    for entry in &found.matches {
        let mut names = entry.files.join(", ");
        if entry.file_count > entry.files.len() {
            names.push_str(&format!(
                " and {} more",
                entry.file_count - entry.files.len()
            ));
        }
        lines.push(untrusted::clean(&format!(
            "{} ({}): {names}",
            entry.layer,
            crate::issues::count(entry.file_count, "file")
        )));
    }
    lines.join("\n")
}

/// One entry in `library`. In JSON, the mod's name, the name of its archive
/// and its install options go in `untrusted_metadata`.
#[derive(Clone, Debug)]
pub struct LibraryRow {
    pub entry: Entry,
    /// The profiles that use the entry.
    pub used_by: Vec<String>,
}

/// The fields of a library entry that come from the mod.
const ENTRY_TEXT: [&str; 3] = ["name", "source", "options"];

impl Serialize for LibraryRow {
    fn serialize<S: Serializer>(&self, out: S) -> std::result::Result<S::Ok, S::Error> {
        let mut value = untrusted::json(&self.entry);
        if let Some(fields) = value.as_object_mut() {
            fields.insert("used_by".into(), json!(self.used_by));
        }
        untrusted::moved(value, &ENTRY_TEXT).serialize(out)
    }
}

/// Every profile that kjk can read, with its slug.
pub(crate) struct Profiles {
    base: PathBuf,
    all: Vec<(String, Profile)>,
}

impl Profiles {
    pub(crate) fn read(paths: &Paths) -> Profiles {
        let slugs = store::profile_slugs(paths).into_iter();
        Profiles {
            base: paths.profiles(),
            all: slugs
                .filter_map(|slug| {
                    let profile = store::read_profile(paths, &slug).ok()?;
                    Some((slug, profile))
                })
                .collect(),
        }
    }

    /// The slugs of the profiles with a mod in the folder `dir`.
    pub(crate) fn using(&self, dir: &Path) -> Vec<String> {
        (self.all.iter())
            .filter(|(_, profile)| crate::bus::uses_dir(profile, &self.base, dir))
            .map(|(slug, _)| slug.clone())
            .collect()
    }
}

/// The library. With `unused`, only the entries that no profile uses.
pub fn library(paths: &Paths, unused: bool) -> Result<Vec<LibraryRow>> {
    let profiles = Profiles::read(paths);
    Ok(library::entries(paths)?
        .into_iter()
        .map(|entry| LibraryRow {
            used_by: profiles.using(&entry.dir(paths)),
            entry,
        })
        .filter(|row| !unused || row.used_by.is_empty())
        .collect())
}

/// One profile in `profiles`.
#[derive(Clone, Debug, Serialize)]
pub struct ProfileRow {
    pub slug: String,
    pub name: String,
    pub game: &'static str,
    pub active: bool,
    pub locked: bool,
    pub mods: usize,
}

pub fn profiles(paths: &Paths) -> Result<Vec<ProfileRow>> {
    let settings = store::read_settings(paths)?;
    Ok(store::profile_slugs(paths)
        .into_iter()
        .filter_map(|slug| {
            let profile = store::read_profile(paths, &slug).ok()?;
            Some(ProfileRow {
                active: store::active_in(&settings, profile.game).as_deref() == Some(slug.as_str()),
                name: profile.name.clone(),
                game: profile.game.key(),
                locked: profile.manager.locked,
                mods: profile
                    .layers
                    .iter()
                    .filter(|layer| !layer.kind.is_foundation())
                    .count(),
                slug,
            })
        })
        .collect())
}

/// The newest `count` revisions, newest first.
pub fn history(paths: &Paths, count: usize) -> Result<Vec<Revision>> {
    store::history(paths, count)
}

/// The newest `count` revisions as `live.json` shows them: the actor, the
/// AI session and the approval, with the summary in `untrusted_metadata`.
pub fn history_lines(paths: &Paths, count: usize) -> Result<Vec<live::HistoryLine>> {
    Ok(history(paths, count)?
        .into_iter()
        .map(live::HistoryLine::of)
        .collect())
}

/// One issue as one line of text, such as `M202 warning: ...`. The title is
/// cleaned, because it can quote a mod's text.
pub fn issue_line(issue: &Issue) -> String {
    let severity = match issue.severity {
        crate::Severity::Problem => "problem",
        crate::Severity::Warning => "warning",
    };
    format!(
        "{} {severity}: {}",
        issue.code,
        untrusted::clean(&issue.title)
    )
}

/// The issues as text. Each issue has its title, its body, its files, its
/// path, its error and the commands that it suggests.
pub fn issues_text(found: &[Issue]) -> String {
    if found.is_empty() {
        return "No issues.".to_string();
    }
    let mut lines = Vec::new();
    for issue in found {
        lines.push(issue_line(issue));
        let mut more = Vec::new();
        match (issue.body.as_str(), &issue.paused) {
            ("", Some(paused)) => {
                more.push(format!(
                    "kjk pauses {paused}, and the game starts without it."
                ));
            }
            (body, _) => more.push(body.to_string()),
        }
        if !issue.files.is_empty() {
            more.push(files_line(&issue.files));
        }
        if let Some(path) = &issue.path {
            more.push(format!("The path is {path}"));
        }
        if let Some(error) = &issue.error {
            more.push(format!("The error is: {error}"));
        }
        for line in more.iter().filter(|line| !line.is_empty()) {
            lines.push(untrusted::clean(&format!("  {line}")));
        }
        for fix in &issue.fixes {
            lines.push(untrusted::clean(&format!(
                "  {}: kjk mod {}",
                fix.label,
                fix.commands.join(" ; kjk mod ")
            )));
        }
    }
    lines.join("\n")
}

/// The sentence that names the files of an issue, at most five of them.
fn files_line(files: &[String]) -> String {
    const NAMED: usize = 5;
    let named = files
        .iter()
        .take(NAMED)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    match files.len() {
        1 => format!("The file is {named}."),
        n if n <= NAMED => format!("The files are {named}."),
        n => format!("The files are {named} and {} more.", n - NAMED),
    }
}

/// The Markdown report of the profile `target`, for pasting into a chat.
pub fn report(service: &Service, target: &Target) -> Result<String> {
    let listing = list(service, target)?;
    let history = history(&service.paths, 10)?;
    let mut out = format!(
        "# kjk mods report\n\nProfile: {} ({}), {}. Revision {}. {}.\n",
        listing.name, listing.profile, listing.game, listing.rev, listing.health.line
    );
    if let Some(note) = listing.health.check_note() {
        out.push_str(&format!("{note}\n"));
    }
    out.push_str("\n## Mods\n\n");
    for (n, row) in listing.mods.iter().enumerate() {
        out.push_str(&format!(
            "{}. {} ({}){}{}\n",
            n + 1,
            untrusted::clean(&row.name),
            row.kind,
            if row.enabled { "" } else { ", off" },
            row.library
                .as_deref()
                .map(|key| format!(", {key}"))
                .unwrap_or_else(String::new)
        ));
    }
    out.push_str("\n## Issues\n\n");
    out.push_str(&issues_text(&listing.issues));
    out.push_str("\n\n## Newest changes\n\n");
    for revision in history {
        out.push_str(&format!(
            "- Revision {} by {}: {}\n",
            revision.rev,
            untrusted::clean(&revision.actor),
            untrusted::clean(&revision.summary)
        ));
    }
    Ok(out)
}
