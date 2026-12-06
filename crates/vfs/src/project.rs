//! A level editor project's folder read over an install (`level_edit`,
//! `docs/LEVEL-EDIT.md`).
//!
//! A run that plays or edits a project activates it once, before it opens
//! any install. Every resolver of the project's game opened after that
//! (`Resolver::base`) has the folder as its highest file layer: over
//! `override/` and over every Steam Workshop item's. So the area's changed
//! GIT and any template the project brings win, as a mod's file in
//! `override/` would. Only the folder's top level is read, and only files
//! named as a resource type other than TXT. The project's own
//! `project.toml` and `kjk-area.toml` are not resources and are not read.
//!
//! A project that makes a new map keeps the map's module in its folder, as
//! `modules/<name>.mod`. The install's index holds it while the project is
//! active (`DirIndex`), so the module is opened and listed as the install's
//! own are.
//!
//! The folder is never written by a resolver. The install's fingerprint
//! does not cover it. Two machines that play together compare the project
//! by its own digest instead (`level_edit::active::world_digest`, the world
//! data's group `fingerprint::KJK_GROUP`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use fmt_odyssey::ResType;

use crate::Game;
use crate::resolver::{Layer, Location, Rank, ResKey};

/// The layer's name in `kjk ls --shadowed`.
pub const LAYER: &str = "project";

static ACTIVE: OnceLock<(Game, PathBuf)> = OnceLock::new();

/// Makes `folder` the project of every `game` resolver opened from now on.
/// Refused when a project is already active.
pub fn activate(game: Game, folder: &Path) -> Result<(), String> {
    ACTIVE
        .set((game, folder.to_path_buf()))
        .map_err(|_| "a project is already active".to_string())
}

/// The active project's game and folder.
pub fn active() -> Option<(Game, &'static Path)> {
    ACTIVE.get().map(|(game, folder)| (*game, folder.as_path()))
}

/// The modules a project's folder makes: each `modules/<name>.mod` in it,
/// by its path in an install (`modules/<name>.mod`, lowercase).
pub(crate) fn modules(folder: &Path) -> BTreeMap<String, PathBuf> {
    std::fs::read_dir(folder.join("modules"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.ends_with(".mod")
                .then(|| (format!("modules/{name}"), entry.path()))
        })
        .collect()
}

/// The resources a project's `folder` holds now: each file at its top
/// level that is named as a resource type other than TXT, by its name and
/// type, with its path.
///
/// A resolver lists the folder once, when it is opened (`layer`), and keeps
/// each file's size from then. The level editor saves into the folder while
/// it runs. What it reads of its own project after a save, it reads through
/// this, so a file that changed size or is new since the editor started is
/// read whole.
pub fn files(folder: &Path) -> BTreeMap<ResKey, PathBuf> {
    let mut found = BTreeMap::new();
    let mut names: Vec<(String, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().to_ascii_lowercase(),
                entry.path(),
            )
        })
        .collect();
    names.sort();
    for (name, path) in names {
        let Some((resref, extension)) = name.rsplit_once('.') else {
            continue;
        };
        let Some(restype) = ResType::from_extension(extension) else {
            continue;
        };
        if restype == ResType::TXT || crate::system_file(&name) {
            continue;
        }
        found.insert((resref.to_string(), restype), path);
    }
    found
}

/// The active project's folder as a layer, when the project is `game`'s and
/// its folder holds any resource.
pub(crate) fn layer(game: Game) -> Option<Layer> {
    let (active, folder) = active()?;
    if active != game {
        return None;
    }
    let mut resources = BTreeMap::new();
    for (key, path) in files(folder) {
        let size = std::fs::metadata(&path).map_or(0, |meta| meta.len());
        resources.insert(key, Location::on_disk(path, 0, size));
    }
    (!resources.is_empty()).then(|| Layer {
        name: LAYER.into(),
        rank: Rank::Directory,
        resources,
        hidden: Default::default(),
    })
}
