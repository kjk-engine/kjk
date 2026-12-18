//! The questions that change nothing: `status`, `list`, `library`,
//! `profiles` and `history` (plan section 9.2).

use std::path::Path;

use serde::Serialize;
use vfs::Game;
use vfs::profile::Profile;

use crate::bus::{Service, Target};
use crate::issues::{self, Health, Issue};
use crate::library::{self, Entry};
use crate::store::{self, Revision, State};
use crate::{Paths, Result, live};

/// The answer of `status`.
#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub rev: u64,
    pub running: bool,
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
                health: profile
                    .as_ref()
                    .map(|profile| Health::of(&issues::offline(profile, &paths.profiles()), false)),
                active,
            }
        })
        .collect();
    Ok(Status {
        rev: State::read(paths)?.rev,
        running: live::running(paths),
        games,
    })
}

/// One mod in `list`.
#[derive(Clone, Debug, Serialize)]
pub struct ModRow {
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
}

/// The answer of `list`.
#[derive(Clone, Debug, Serialize)]
pub struct Listing {
    pub profile: String,
    pub name: String,
    pub game: &'static str,
    pub locked: bool,
    pub rev: u64,
    pub mods: Vec<ModRow>,
    pub health: Health,
    pub issues: Vec<Issue>,
}

/// Whether the profile path `path` (relative to `base`) points into `dir`.
pub(crate) fn points_into(base: &Path, path: &Path, dir: &Path) -> bool {
    let full = base.join(path);
    let clean = |path: &Path| {
        let mut out = std::path::PathBuf::new();
        for part in path.components() {
            match part {
                std::path::Component::ParentDir => {
                    out.pop();
                }
                std::path::Component::CurDir => {}
                other => out.push(other),
            }
        }
        out
    };
    clean(&full).starts_with(clean(dir))
}

pub fn list(service: &Service, target: &Target) -> Result<Listing> {
    let paths = &service.paths;
    let slug = service.resolve(target)?;
    let profile = store::read_profile(paths, &slug)?;
    let found = issues::offline(&profile, &paths.profiles());
    let entries = library::entries(paths)?;
    Ok(Listing {
        mods: rows(paths, &profile, &found, &entries),
        name: profile.name.clone(),
        game: profile.game.key(),
        locked: profile.manager.locked,
        rev: State::read(paths)?.rev,
        health: Health::of(&found, false),
        issues: found,
        profile: slug,
    })
}

fn rows(paths: &Paths, profile: &Profile, found: &[Issue], entries: &[Entry]) -> Vec<ModRow> {
    let base = paths.profiles();
    profile
        .layers
        .iter()
        .map(|layer| ModRow {
            name: layer.name.clone(),
            kind: layer.kind.as_str(),
            enabled: layer.enabled,
            path: layer.path.as_ref().map(|path| path.display().to_string()),
            option: layer.namespace.clone(),
            pinned: profile.manager.pins.contains(&layer.name),
            hidden_files: layer.hidden_files.clone(),
            library: layer.path.as_ref().and_then(|path| {
                entries
                    .iter()
                    .find(|entry| points_into(&base, path, &entry.dir(paths)))
                    .map(Entry::key)
            }),
            paused: found
                .iter()
                .find(|issue| issue.paused.as_deref() == Some(layer.name.as_str()))
                .map(|issue| issue.code),
        })
        .collect()
}

/// One entry in `library`.
#[derive(Clone, Debug, Serialize)]
pub struct LibraryRow {
    #[serde(flatten)]
    pub entry: Entry,
    /// The profiles that use the entry.
    pub used_by: Vec<String>,
}

/// The library. With `unused`, only the entries that no profile uses.
pub fn library(paths: &Paths, unused: bool) -> Result<Vec<LibraryRow>> {
    let base = paths.profiles();
    let profiles: Vec<(String, Profile)> = store::profile_slugs(paths)
        .into_iter()
        .filter_map(|slug| {
            store::read_profile(paths, &slug)
                .ok()
                .map(|profile| (slug, profile))
        })
        .collect();
    Ok(library::entries(paths)?
        .into_iter()
        .map(|entry| {
            let dir = entry.dir(paths);
            let used_by = profiles
                .iter()
                .filter(|(_, profile)| crate::bus::uses_dir(profile, &base, &dir))
                .map(|(slug, _)| slug.clone())
                .collect();
            LibraryRow { entry, used_by }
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
