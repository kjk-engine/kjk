//! The saves' safety net: autosaves in three slots, and the backup of the
//! whole saves' folder before a new release first touches it
//! (`docs/superpowers/specs/2026-10-28-safety-net-recorder-design.md`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Meta;

/// The formats a save was written in (`sim::save::FORMAT`,
/// `sim::snapshot::FORMAT`), and the schema of the story beside it (0 for
/// none, as in a meta from before it).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Formats {
    pub save: u32,
    pub snapshot: u32,
    #[serde(default)]
    pub story: u32,
}

/// KOTOR 1's autosave slots, the newest first.
pub const AUTOS: [&str; 3] = ["auto", "auto-2", "auto-3"];
/// KOTOR 2's autosave slots, the newest first. Each game has its own
/// slots, so that an autosave in one game never moves or removes the
/// other game's autosaves.
pub const TSL_AUTOS: [&str; 3] = ["tsl-auto", "tsl-auto-2", "tsl-auto-3"];

/// The autosave slots of the game called `game` (`k1`, `tsl`). A game
/// that is not KOTOR 2 uses KOTOR 1's slots.
pub fn autos(game: &str) -> [&'static str; 3] {
    if game == "tsl" { TSL_AUTOS } else { AUTOS }
}

/// Whether `id` is one of either game's autosave slots, and which one
/// (0 is the newest).
pub fn auto_slot(id: &str) -> Option<usize> {
    [AUTOS, TSL_AUTOS]
        .iter()
        .find_map(|slots| slots.iter().position(|slot| *slot == id))
}

/// The folder beside the saves' that the backups go in (the one the
/// save-compat skill keeps its own in).
pub const BACKUPS: &str = "save-backups";
/// A backup made for a new release is named from it (`update-v0.1.0-…`).
pub(crate) const UPDATE: &str = "update-";
/// How many of those are kept.
pub(crate) const KEPT_BACKUPS: usize = 5;
/// The release and commit that last wrote the saves' folder.
pub(crate) const STAMP: &str = ".build";

/// `world` written as the newest autosave of its game (`meta.game`, else
/// the story's), the earlier two moved down a slot (the oldest gone), with
/// its `story` if it has one; its id.
pub fn write_auto(
    root: &Path,
    world: &[u8],
    meta: &Meta,
    story: Option<&crate::Story>,
) -> Result<String, String> {
    let _io = crate::SAVE_IO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let game = meta
        .game
        .as_deref()
        .or(story.map(|story| story.game.as_str()))
        .unwrap_or("k1");
    let slots = autos(game);
    std::fs::create_dir_all(root).map_err(crate::failed(root))?;
    for pair in (0..slots.len() - 1).rev() {
        let (from, to) = (root.join(slots[pair]), root.join(slots[pair + 1]));
        if !from.exists() {
            continue;
        }
        if to.exists() {
            crate::fs_retry(|| std::fs::remove_dir_all(&to)).map_err(crate::failed(&to))?;
        }
        crate::fs_retry(|| std::fs::rename(&from, &to)).map_err(crate::failed(&from))?;
    }
    crate::write_files_unlocked(root, slots[0], world, meta, story, None)?;
    Ok(slots[0].to_string())
}

/// Before `version` (`build`) first touches the saves in `root`: when the
/// saves were last written by another release, `root` copied whole into
/// `backups` (`update-<old release>-<old commit>-<date>`), the newest
/// `KEPT_BACKUPS` of those kept; then `root` stamped as this release's.
/// The backup made, if any. With no saves there is nothing to keep.
pub fn backup_on_new_version(
    root: &Path,
    backups: &Path,
    version: &str,
    build: &str,
) -> Result<Option<PathBuf>, String> {
    let at = crate::failed;
    let stamp = root.join(STAMP);
    let last = std::fs::read_to_string(&stamp).ok();
    let last = last.as_deref().map(str::trim);
    let ours = format!("{version} {build}");
    if last.and_then(|last| last.split(' ').next()) == Some(version) {
        return Ok(None);
    }
    // Sandbox slots live below the game key and are absent from the Story list.
    let empty = |folder: &Path| {
        let saved = crate::list(folder);
        saved.saves.is_empty() && saved.unread.is_empty()
    };
    let made = if empty(root)
        && ["k1", "tsl"]
            .iter()
            .all(|key| empty(&root.join("sandbox").join(key)))
    {
        None
    } else {
        let (old, commit) = last
            .and_then(|last| last.split_once(' '))
            .unwrap_or(("unknown", "unknown"));
        let days = crate::now() / 86_400;
        let (year, month, day) = crate::civil_from_days(days as i64);
        let name = format!(
            "{UPDATE}{old}-{}-{year:04}{month:02}{day:02}",
            &commit[..8.min(commit.len())]
        );
        let mut to = backups.join(&name);
        for n in 2.. {
            if !to.exists() {
                break;
            }
            to = backups.join(format!("{name}-{n}"));
        }
        // Copied aside and renamed: a copy that fails (a full disk) leaves
        // no backup that looks whole.
        let partial = backups.join(format!("{name}.new"));
        let _ = std::fs::remove_dir_all(&partial);
        if let Err(error) = copy_tree(root, &partial) {
            let _ = std::fs::remove_dir_all(&partial);
            return Err(error);
        }
        std::fs::rename(&partial, &to).map_err(at(&to))?;
        prune(backups);
        Some(to)
    };
    std::fs::create_dir_all(root).map_err(at(root))?;
    store::write_atomically(&stamp, ours.as_bytes()).map_err(at(&stamp))?;
    Ok(made)
}

/// A backup made before stripping or migrating mod state is named from it
/// (`mod-strip-<save_id>-<YYYYMMDD>-<seq>`).
pub const MOD_STRIP_PREFIX: &str = "mod-strip-";

/// Atomically copies the save folder `root/<save_id>` into
/// `<backups>/mod-strip-<save_id>-<YYYYMMDD>-<seq>` before a `SaveLoadPolicy::Fit`
/// load strips removed mod sections or runs `on_save_upgrade` hooks (PR 4.3).
///
/// Copies into a `.new` staging directory and renames into place; if copying
/// or renaming fails (e.g., full disk or unwritable target), removes the
/// partial directory and returns `Err` so the caller MUST abort the load.
pub fn backup_before_mod_strip(
    root: &Path,
    backups: &Path,
    save_id: &str,
) -> Result<PathBuf, String> {
    let at = crate::failed;
    let source = crate::checked(root, save_id)?;
    if !source.is_dir() {
        return Err(format!(
            "save {save_id:?} not found at {}",
            source.display()
        ));
    }
    let _io = crate::SAVE_IO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::fs::create_dir_all(backups).map_err(at(backups))?;
    let days = crate::now() / 86_400;
    let (year, month, day) = crate::civil_from_days(days as i64);
    let stem = format!("{MOD_STRIP_PREFIX}{save_id}-{year:04}{month:02}{day:02}");
    let mut seq = 1u32;
    let to = loop {
        let candidate = backups.join(format!("{stem}-{seq}"));
        if !candidate.exists() {
            break candidate;
        }
        seq = seq
            .checked_add(1)
            .ok_or_else(|| "mod-strip backup sequence overflow".to_string())?;
    };
    let partial = backups.join(format!(".{stem}-{seq}.new"));
    let _ = std::fs::remove_dir_all(&partial);
    if let Err(error) = copy_tree(&source, &partial) {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(error);
    }
    if let Err(error) = crate::fs_retry(|| std::fs::rename(&partial, &to)) {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(at(&to)(error));
    }
    Ok(to)
}

/// `from` copied into `to`, folders and all.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    let at = crate::failed;
    std::fs::create_dir_all(to).map_err(at(to))?;
    for entry in std::fs::read_dir(from).map_err(at(from))?.flatten() {
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source.is_dir() {
            copy_tree(&source, &target)?;
        } else {
            std::fs::copy(&source, &target).map_err(at(&source))?;
        }
    }
    Ok(())
}

/// The newest `KEPT_BACKUPS` of the release backups in `backups` kept, by
/// when they were made; the save-compat skill's own are not touched.
fn prune(backups: &Path) {
    let Ok(entries) = std::fs::read_dir(backups) else {
        return;
    };
    let mut updates: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(UPDATE))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    updates.sort();
    let old = updates.len().saturating_sub(KEPT_BACKUPS);
    for (_, path) in &updates[..old] {
        let _ = std::fs::remove_dir_all(path);
    }
}

#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use probes::probes;
