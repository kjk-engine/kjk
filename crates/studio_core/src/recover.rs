//! Recovery copies for unsaved Studio work, stored outside the mod folder
//! in `<kjk's folder>/studio/recovery/<mod-id>/` (plan section 5.2,
//! findings 44 and 45).
//!
//! A recovery copy is written into a sibling `<id>.new` folder first and
//! atomically swapped into `<id>`. `clear()` deletes the copy along with
//! any `.old` or `.new` siblings directly without resurrecting stale `.old`
//! copies (finding 44). `discard()` clears the caller's recovery slot only
//! after the folder removal succeeds (finding 44). `take()` restores
//! `kind_originals` from the caller's shipped-kind lookup for every
//! recovered light kind (finding 45).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use level_data::area::Fixture;
use level_data::kinds::{KindKey, LightKind};

use crate::keep::Known;
use crate::mod_files::write_atomic;
use crate::project::Project;

/// File inside a recovery copy recording the active module name.
pub const LEVEL_FILE: &str = "recovery-level.txt";
/// Subfolder inside a recovery copy holding unsaved script drafts.
pub const DRAFTS_DIR: &str = "recovery-drafts";

/// Recovered state returned by [`take`].
#[derive(Debug, Clone)]
pub struct Recovered {
    pub project: Project,
    /// Unsaved script drafts (lowercase script name -> `.nss` text).
    pub drafts: BTreeMap<String, String>,
    /// Shipped original light kind for every kind in `project.kinds`
    /// (finding 45).
    pub kind_originals: BTreeMap<KindKey, Option<LightKind>>,
}

/// The machine-local recovery folder for project `mod_id` under
/// `<kjk>/studio/recovery/<mod_id>`.
pub fn folder_of(mod_id: &str, var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    crate::studio_folder(var).map(|studio| studio.join("recovery").join(mod_id))
}

/// Sibling folder beside `folder` ending with `.end` (`new` or `old`).
pub fn beside(folder: &Path, end: &str) -> PathBuf {
    let mut name = folder
        .file_name()
        .map_or_else(std::ffi::OsString::new, |name| name.to_os_string());
    name.push(".");
    name.push(end);
    folder.with_file_name(name)
}

/// Atomically swaps `fresh` into `folder`, moving any existing `folder` to
/// `.old` first and removing `.old` after the swap.
fn swap(fresh: &Path, folder: &Path) -> Result<(), String> {
    let old = beside(folder, "old");
    let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    if old.exists() {
        let _ = std::fs::remove_dir_all(&old);
    }
    let had = folder.exists();
    if had {
        std::fs::rename(folder, &old).map_err(|error| failed(folder, error))?;
    }
    if let Err(error) = std::fs::rename(fresh, folder) {
        if had {
            let _ = std::fs::rename(&old, folder);
        }
        return Err(failed(fresh, error));
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// Repairs an interrupted swap when checking whether a recovery copy exists.
fn mend(folder: &Path) {
    let old = beside(folder, "old");
    if !folder.exists() && old.exists() {
        let _ = std::fs::rename(&old, folder);
    }
    let _ = std::fs::remove_dir_all(&old);
    let _ = std::fs::remove_dir_all(beside(folder, "new"));
}

/// Returns `Some(folder)` when a valid recovery copy exists in `folder`.
pub fn found_in(folder: &Path) -> Option<PathBuf> {
    mend(folder);
    folder
        .join(LEVEL_FILE)
        .is_file()
        .then(|| folder.to_path_buf())
}

/// Writes a recovery snapshot of `project` and unsaved `drafts` into
/// `folder` atomically via `beside(folder, "new")`.
pub fn write(
    folder: &Path,
    project: &Project,
    drafts: &BTreeMap<String, String>,
) -> Result<(), String> {
    let fresh = beside(folder, "new");
    if fresh.exists() {
        std::fs::remove_dir_all(&fresh).map_err(|err| format!("{}: {err}", fresh.display()))?;
    }
    std::fs::create_dir_all(&fresh).map_err(|err| format!("{}: {err}", fresh.display()))?;

    let mut copy = project.clone();
    copy.folder = fresh.clone();
    // What the open project knows about its files is not about the copy.
    copy.known = Known::of(&fresh);
    // The copy has every level's objects, because it is read without the game.
    copy.stock.clear();
    if let Err(err) = copy.save() {
        let _ = std::fs::remove_dir_all(&fresh);
        return Err(err);
    }
    if let Err(err) = write_atomic(&fresh.join(LEVEL_FILE), project.module.as_bytes()) {
        let _ = std::fs::remove_dir_all(&fresh);
        return Err(err);
    }
    let drafts_dir = fresh.join(DRAFTS_DIR);
    for (name, source) in drafts {
        let lower = name.to_ascii_lowercase();
        if !crate::one_file(&lower) || !crate::resource_name(&lower) {
            let _ = std::fs::remove_dir_all(&fresh);
            return Err(format!("Invalid script draft name {name:?}."));
        }
        if let Err(err) = write_atomic(&drafts_dir.join(format!("{lower}.nss")), source.as_bytes())
        {
            let _ = std::fs::remove_dir_all(&fresh);
            return Err(err);
        }
    }
    swap(&fresh, folder)
}

/// Removes `folder` along with any `.old` and `.new` sibling directories
/// directly without calling `mend` (finding 44: never resurrect a stale
/// `.old` copy).
pub fn clear(folder: &Path) -> Result<(), String> {
    for target in [
        folder.to_path_buf(),
        beside(folder, "old"),
        beside(folder, "new"),
    ] {
        if target.exists() {
            std::fs::remove_dir_all(&target)
                .map_err(|err| format!("{}: {err}", target.display()))?;
        }
    }
    Ok(())
}

/// Discards the recovery copy referenced by `slot`, clearing `*slot = None`
/// only after the filesystem deletion succeeds (finding 44).
pub fn discard(slot: &mut Option<PathBuf>) -> Result<(), String> {
    let Some(folder) = slot.as_ref() else {
        return Ok(());
    };
    clear(folder)?;
    *slot = None;
    Ok(())
}

/// What `read` reads from each file of `folder` with the extension
/// `extension`, by the file's name in lowercase. A folder that does not exist
/// has no files.
fn files_of<T>(
    folder: &Path,
    extension: &str,
    read: impl Fn(&Path) -> std::io::Result<T>,
) -> Result<BTreeMap<String, T>, String> {
    let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    let mut found = BTreeMap::new();
    if !folder.is_dir() {
        return Ok(found);
    }
    let entries = std::fs::read_dir(folder).map_err(|error| failed(folder, error))?;
    for path in entries.flatten().map(|entry| entry.path()) {
        let is_one = path.is_file()
            && (path.extension()).is_some_and(|had| had.eq_ignore_ascii_case(extension));
        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
            && is_one
        {
            let content = read(&path).map_err(|error| failed(&path, error))?;
            found.insert(stem.to_ascii_lowercase(), content);
        }
    }
    Ok(found)
}

/// Loads a recovery copy from `recovery_folder` for `expected_module`,
/// restores `project.folder` to `project_folder`, loads unsaved script
/// drafts, and populates `kind_originals` from `shipped_kind` for every
/// recovered light kind (finding 45).
pub fn take(
    recovery_folder: &Path,
    project_folder: &Path,
    expected_module: &str,
    shipped_kind: impl Fn(&str, Fixture) -> Option<LightKind>,
) -> Result<Recovered, String> {
    let level_path = recovery_folder.join(LEVEL_FILE);
    let recorded_level = std::fs::read_to_string(&level_path)
        .map_err(|err| format!("{}: {err}", level_path.display()))?
        .trim()
        .to_ascii_lowercase();
    let expected = expected_module.to_ascii_lowercase();
    if recorded_level != expected {
        return Err(format!(
            "Recovery copy is for level {recorded_level:?}, not {expected:?}."
        ));
    }
    let mut project = Project::open_on(recovery_folder, Some(&recorded_level))?;
    // The copy has no other compiled scripts than those that wait for a save.
    let brought = files_of(&project.override_dir(), "ncs", |path| std::fs::read(path))?;
    project.brought = Arc::new(brought);
    project.folder = project_folder.to_path_buf();

    let drafts_dir = recovery_folder.join(DRAFTS_DIR);
    let drafts = files_of(&drafts_dir, "nss", |path| std::fs::read_to_string(path))?;

    // Finding 45: always populate kind_originals from shipped_kind(), never
    // from the recovered project.kinds values.
    let mut kind_originals = BTreeMap::new();
    for kind in &project.kinds {
        keep_kind_original(&mut kind_originals, &kind.texture, kind.on, &shipped_kind);
    }

    Ok(Recovered {
        project,
        drafts,
        kind_originals,
    })
}

/// Records the shipped original light kind for `(texture, on)` in
/// `kind_originals` if not yet present, always reading from `shipped_kind`
/// directly (finding 45).
pub fn keep_kind_original(
    kind_originals: &mut BTreeMap<KindKey, Option<LightKind>>,
    texture: &str,
    on: Fixture,
    shipped_kind: impl Fn(&str, Fixture) -> Option<LightKind>,
) {
    let key = (texture.to_ascii_lowercase(), on);
    kind_originals
        .entry(key.clone())
        .or_insert_with(|| shipped_kind(&key.0, key.1));
}
