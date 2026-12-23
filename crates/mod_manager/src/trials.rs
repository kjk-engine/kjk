//! The folders in which kjk keeps the pictures of `kjk mod preview` and
//! `kjk mod try`, and in which the test games run. The player never has to
//! empty them, because kjk removes the oldest ones by itself.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{Error, Paths, Result, fsio};

/// How many folders of pictures kjk keeps.
pub const KEPT: usize = 20;

/// The name of the kjk folder of the test games in [`Paths::trials`].
const HOME: &str = "home";

/// The name of the folder of the small pictures in [`Paths::trials`].
const COVERS: &str = "covers";

/// The small picture of the last preview or trial of the mod `id` in My
/// mods. The launcher shows it beside the mod.
pub fn cover(paths: &Paths, id: &str) -> PathBuf {
    paths.trials().join(COVERS).join(format!("{id}.jpg"))
}

/// The kjk folder of the test games. A test game has its settings, saves and
/// logs there, so that it changes nothing of the player's.
pub fn home(paths: &Paths) -> PathBuf {
    paths.trials().join(HOME)
}

/// Makes an empty folder for the pictures of the mod `id`, and removes the
/// oldest folders until [`KEPT`] are left.
pub fn new_folder(paths: &Paths, id: &str) -> Result<PathBuf> {
    let trials = paths.trials();
    let folder = trials.join(format!("{}-{id}", fsio::now_micros()));
    let failed = |error| Error::io(folder.display(), error);
    fs::create_dir_all(&folder).map_err(failed)?;
    let folder = fs::canonicalize(&folder).map_err(failed)?;
    for old in older(&trials) {
        let _ = fs::remove_dir_all(old);
    }
    Ok(folder)
}

/// The folders in `trials` that are not among the newest [`KEPT`]. The names
/// start with the time, so that they sort by age.
fn older(trials: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = (fs::read_dir(trials).into_iter().flatten().flatten())
        .filter(|entry| {
            ![HOME, COVERS]
                .map(OsStr::new)
                .contains(&entry.file_name().as_os_str())
        })
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.path())
        .collect();
    folders.sort();
    folders.truncate(folders.len().saturating_sub(KEPT));
    folders
}
