//! The mods folders that the player sets on the Mods page of the launcher's
//! Settings (plan sections 5.4 and 6.7): where the library is, and whether
//! kjk keeps a copy of each archive that the player adds.
//!
//! The library starts in `<kjk>/mods/library`. The player can move it to
//! another folder, such as one on a larger disk ([`move_library`]). kjk
//! copies every file to the new folder and checks each copy. Then it points
//! every profile at the new folder, and only then does it delete the old
//! files. A move that fails at any step leaves the library where it was.
//!
//! The copies of the original archives go in `<kjk>/mods/downloads`, which
//! stays in the kjk folder ([`keep_download`]).

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use vfs::profile::Profile;

use crate::access::{self, Caller};
use crate::import::Progress;
use crate::paths::clean;
use crate::{Error, Paths, Result, fsio, live, store};

/// The `settings.json` key of the library folder. kjk uses
/// `<kjk>/mods/library` when the key is missing.
pub const LIBRARY_KEY: &str = "mods.library";

/// The `settings.json` key of the switch that keeps a copy of each added
/// archive, `"true"` or `"false"`. The switch starts off.
pub const KEEP_DOWNLOADS_KEY: &str = "mods.keep_downloads";

/// The file that marks a folder as the copy of a move that has not ended.
/// kjk may empty a folder that has it, so that a move that stopped half way
/// can start again.
const MOVE_MARK: &str = ".kjk-move";

/// The message of the refusal to change the mods folders.
pub const ONLY_YOU_FOLDERS: &str = "Only you can change the mods folders, on the Mods page of the launcher's Settings or with kjk mod folders --actor You in a terminal.";

/// The mods folders, as the `folders` request answers them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Folders {
    /// The library folder.
    pub library: PathBuf,
    /// The library folder of a player who never moved it,
    /// `<kjk>/mods/library`.
    pub default_library: PathBuf,
    /// The folder of the kept archives, `<kjk>/mods/downloads`.
    pub downloads: PathBuf,
    /// Whether kjk keeps a copy of each archive that the player adds.
    pub keep_downloads: bool,
}

impl Folders {
    /// The folders that the settings name now.
    pub fn read(paths: &Paths) -> Folders {
        let keep = store::read_settings(paths)
            .ok()
            .and_then(|settings| settings.get(KEEP_DOWNLOADS_KEY).cloned());
        Folders {
            library: paths.library(),
            default_library: paths.default_library(),
            downloads: paths.downloads(),
            keep_downloads: keep.as_ref().and_then(Value::as_str) == Some("true"),
        }
    }
}

/// A change to the mods folders. Each part that is `None` stays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// The folder to move the library to.
    pub library: Option<PathBuf>,
    pub keep_downloads: Option<bool>,
}

/// The answer to a change of the mods folders.
#[derive(Clone, Debug, Serialize)]
pub struct Changed {
    #[serde(flatten)]
    pub folders: Folders,
    /// What the move of the library did, when the library moved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved: Option<Moved>,
}

/// What a move of the library did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Moved {
    pub from: PathBuf,
    pub to: PathBuf,
    /// How many files kjk copied, and how many bytes they have.
    pub files: u64,
    pub bytes: u64,
    /// The slugs of the profiles that kjk pointed at the new folder.
    pub profiles: Vec<String>,
    /// How many old files kjk could not delete after the move. The player
    /// can delete them, because no profile uses them.
    pub left_behind: u64,
}

/// Applies `change` for `caller` and answers the folders after it. Only the
/// player may change the mods folders, and anyone may read them with an
/// empty change. `progress` hears about the copy and the check of a move.
pub fn change(
    paths: &Paths,
    change: &Change,
    caller: Caller,
    progress: &mut dyn FnMut(Progress),
) -> Result<Changed> {
    if *change != Change::default() {
        access::only_person(caller, ONLY_YOU_FOLDERS)?;
    }
    let moved = match &change.library {
        Some(to) => move_library(paths, to, progress)?,
        None => None,
    };
    if let Some(on) = change.keep_downloads {
        let _lock = store::lock(paths)?;
        let mut settings = store::read_settings(paths)?;
        settings.insert(KEEP_DOWNLOADS_KEY.into(), Value::String(on.to_string()));
        store::write_settings(paths, &settings)?;
        live::write_locked(paths)?;
    }
    Ok(Changed {
        folders: Folders::read(paths),
        moved,
    })
}

/// One file of the library: its path inside the library with `/`, its
/// path on disk and its size.
type LibraryFile = (String, PathBuf, u64);

/// Every file of the library folder `library`, sorted. The folders and
/// files at its top whose names start with a dot are left out, such as
/// `.staging`, where kjk prepares a mod before it joins the library. A
/// library folder that does not exist has no files.
fn library_files(library: &Path) -> Result<Vec<LibraryFile>> {
    if !library.exists() {
        return Ok(Vec::new());
    }
    let io = |error| Error::io(library.display(), error);
    crate::import::walk(library)
        .map_err(io)?
        .into_iter()
        .filter(|(rel, _)| !rel.starts_with('.'))
        .map(|(rel, path)| {
            let size = fs::metadata(&path).map_err(io)?.len();
            Ok((rel, path, size))
        })
        .collect()
}

/// Refuses `to` as the new library folder, when it is not a full path, when
/// it is inside the old library `from` or holds it, when it is inside the
/// kjk folder but is not `<kjk>/mods/library`, or when it is a folder with
/// files in it.
fn check_target(paths: &Paths, from: &Path, to: &Path) -> Result<()> {
    let plain = to.is_absolute()
        && !(to.components()).any(|part| matches!(part, Component::ParentDir | Component::CurDir));
    if !plain {
        return Err(Error::bad(format!(
            "The library folder must be a full path without . or .., and {} is not.",
            to.display()
        )));
    }
    let (from, to) = (clean(from), clean(to));
    if to.starts_with(&from) || from.starts_with(&to) {
        return Err(Error::bad(format!(
            "The new library folder {} cannot be inside the old one or hold it.",
            to.display()
        )));
    }
    if to.starts_with(clean(&paths.root)) && to != clean(&paths.default_library()) {
        return Err(Error::bad(format!(
            "A library inside the kjk folder must be {}, so kjk refuses {}.",
            paths.default_library().display(),
            to.display()
        )));
    }
    let Ok(meta) = fs::metadata(&to) else {
        return Ok(());
    };
    let names: Vec<String> = match meta.is_dir().then(|| fs::read_dir(&to)) {
        Some(Ok(dir)) => (dir.flatten())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect(),
        _ => {
            return Err(Error::bad(format!(
                "{} is a file, and the library needs a folder.",
                to.display()
            )));
        }
    };
    if names.is_empty() || names.iter().any(|name| name == MOVE_MARK) {
        return Ok(());
    }
    Err(Error::bad(format!(
        "The folder {} has files in it, so kjk cannot move the library there.",
        to.display()
    ))
    .hint("choose an empty folder or a new one"))
}

/// Deletes what a move that failed copied into `to`. A folder that kjk made
/// is deleted. A folder that was there before is emptied.
fn discard(to: &Path, made: bool) {
    if made {
        let _ = fs::remove_dir_all(to);
        return;
    }
    if let Ok(dir) = fs::read_dir(to) {
        for entry in dir.flatten() {
            let path = entry.path();
            let _ = if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
        }
    }
}

/// Copies each file of `files` from `from` to `to`, then checks that each
/// copy has the size and the BLAKE3 digest of its original.
fn copy_and_check(
    files: &[LibraryFile],
    to: &Path,
    progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    let total = files.len() as u64;
    for (done, (rel, path, _)) in (1..).zip(files) {
        let copy = to.join(rel);
        let io = |error| Error::io(copy.display(), error);
        if let Some(parent) = copy.parent() {
            fs::create_dir_all(parent).map_err(io)?;
        }
        fs::copy(path, &copy).map_err(io)?;
        progress(Progress {
            stage: "copy",
            done,
            total,
        });
    }
    for (done, (rel, path, size)) in (1..).zip(files) {
        let copy = to.join(rel);
        let digest = |file: &Path| {
            vfs::profile::blake3_file(file).map_err(|error| Error::io(file.display(), error))
        };
        let same = fs::metadata(&copy).is_ok_and(|meta| meta.len() == *size)
            && digest(path)? == digest(&copy)?;
        if !same {
            return Err(Error::io(
                copy.display(),
                std::io::Error::other("the copy differs from the original"),
            ));
        }
        progress(Progress {
            stage: "check",
            done,
            total,
        });
    }
    Ok(())
}

/// Moves the library to the folder `to` and answers what the move did, or
/// `None` when the library is there already. kjk refuses the move while kjk
/// runs, because the game reads the library's files.
///
/// 1. kjk copies every file of the library into `to`, without the lock, and
///    checks each copy.
/// 2. Under the lock, kjk refuses the move when the library changed during
///    the copy. Otherwise it points every profile at `to` and writes the
///    new folder to `settings.json`. The move is no revision, because the
///    game loads the same files from the new folder.
/// 3. kjk deletes each old file that it copied, and then each old folder
///    that is empty. It never deletes a file that it did not copy.
pub fn move_library(
    paths: &Paths,
    to: &Path,
    progress: &mut dyn FnMut(Progress),
) -> Result<Option<Moved>> {
    let from = paths.library();
    if clean(&from) == clean(to) {
        return Ok(None);
    }
    let running = || {
        Error::bad("kjk is running, so the library cannot move.")
            .hint("close kjk, then move the library again")
    };
    if live::running(paths) {
        return Err(running());
    }
    check_target(paths, &from, to)?;
    let made = !to.exists();
    let io = |error| Error::io(to.display(), error);
    discard(to, false);
    fs::create_dir_all(to).map_err(io)?;
    let copied = (|| -> Result<Vec<LibraryFile>> {
        fsio::write_json(&to.join(MOVE_MARK), &serde_json::json!({ "from": from })).map_err(io)?;
        let files = library_files(&from)?;
        copy_and_check(&files, to, progress)?;
        Ok(files)
    })();
    let files = match copied {
        Ok(files) => files,
        Err(error) => {
            discard(to, made);
            return Err(error);
        }
    };
    let switched = (|| -> Result<Vec<(String, String)>> {
        let _lock = store::lock(paths)?;
        if live::running(paths) {
            return Err(running());
        }
        let unchanged = |now: &[LibraryFile]| {
            now.len() == files.len()
                && (now.iter().zip(&files)).all(|(a, b)| (&a.0, a.2) == (&b.0, b.2))
        };
        if !unchanged(&library_files(&from)?) {
            return Err(Error::bad(
                "Another program changed the library while kjk copied it, so the library stays where it was.",
            )
            .hint("move the library again"));
        }
        let profiles = point_profiles(paths, &from, to)?;
        let settings = (|| -> Result<()> {
            remember_old_library(paths, &from)?;
            let mut settings = store::read_settings(paths)?;
            if clean(to) == clean(&paths.default_library()) {
                settings.remove(LIBRARY_KEY);
            } else {
                settings.insert(LIBRARY_KEY.into(), Value::String(to.display().to_string()));
            }
            store::write_settings(paths, &settings)
        })();
        if let Err(error) = settings {
            put_back(paths, &profiles);
            return Err(error);
        }
        let _ = fsio::remove_file(&to.join(MOVE_MARK));
        let _ = live::write_locked(paths);
        Ok(profiles)
    })();
    let profiles = match switched {
        Ok(profiles) => profiles,
        Err(error) => {
            discard(to, made);
            return Err(error);
        }
    };
    Ok(Some(Moved {
        files: files.len() as u64,
        bytes: files.iter().map(|(_, _, size)| size).sum(),
        left_behind: delete_old(&from, &files),
        profiles: profiles.into_iter().map(|(slug, _)| slug).collect(),
        from,
        to: to.to_path_buf(),
    }))
}

/// Points every profile that names a folder in the library `from` at the
/// same folder in `to`, and answers each changed profile's slug with its
/// old text. When a write fails, the profiles that changed already are put
/// back.
fn point_profiles(paths: &Paths, from: &Path, to: &Path) -> Result<Vec<(String, String)>> {
    let mut changed = Vec::new();
    for slug in store::profile_slugs(paths) {
        let Some(text) = store::read_profile_text(paths, &slug)? else {
            continue;
        };
        let moved = relocate_text(paths, &text, &[from.to_path_buf()], to);
        if moved == text {
            continue;
        }
        let file = paths.profile(&slug);
        if let Err(error) = fsio::write_atomic(&file, moved.as_bytes()) {
            put_back(paths, &changed);
            return Err(Error::io(file.display(), error));
        }
        changed.push((slug, text));
    }
    Ok(changed)
}

/// Writes each profile of `changed` back with its old text.
fn put_back(paths: &Paths, changed: &[(String, String)]) {
    for (slug, text) in changed {
        let _ = fsio::write_atomic(&paths.profile(slug), text.as_bytes());
    }
}

/// Adds `old` to the folders that the library used before
/// (`<kjk>/mods/old-libraries.json`).
fn remember_old_library(paths: &Paths, old: &Path) -> Result<()> {
    let file = paths.old_libraries();
    let mut old_libraries = old_libraries(paths);
    if !old_libraries.iter().any(|known| clean(known) == clean(old)) {
        old_libraries.push(old.to_path_buf());
    }
    fsio::write_json(&file, &old_libraries).map_err(|error| Error::io(file.display(), error))
}

/// The folders that the library used before: `<kjk>/mods/library`, and each
/// folder that the player moved the library away from.
fn old_libraries(paths: &Paths) -> Vec<PathBuf> {
    let file = paths.old_libraries();
    let mut found: Vec<PathBuf> = fsio::read_json(&file)
        .ok()
        .flatten()
        .unwrap_or_else(Vec::new);
    found.insert(0, paths.default_library());
    found
}

/// Deletes each old file of `files` and then each old folder that is empty,
/// deepest first. It answers how many files stayed.
fn delete_old(from: &Path, files: &[LibraryFile]) -> u64 {
    let mut left = 0;
    let mut folders = std::collections::BTreeSet::new();
    for (_, path, _) in files {
        if fsio::remove_file(path).is_err() {
            left += 1;
        }
        let mut folder = path.parent();
        while let Some(dir) = folder.filter(|dir| dir.starts_with(from)) {
            folders.insert(dir.to_path_buf());
            folder = dir.parent();
        }
    }
    for folder in folders.iter().rev() {
        let _ = fs::remove_dir(folder);
    }
    left
}

/// `text` with each layer path that points into one of the folders `old`
/// pointed at the same place in `to`. A profile that names none of them
/// comes back unchanged.
fn relocate_text(paths: &Paths, text: &str, old: &[PathBuf], to: &Path) -> String {
    let Ok(mut profile) = Profile::from_toml(text) else {
        return text.to_string();
    };
    let base = paths.profiles();
    let old: Vec<PathBuf> = old.iter().map(|folder| clean(folder)).collect();
    let mut changed = false;
    for layer in &mut profile.layers {
        let Some(path) = &layer.path else {
            continue;
        };
        let full = clean(&base.join(path));
        let Some(rest) = old.iter().find_map(|folder| full.strip_prefix(folder).ok()) else {
            continue;
        };
        layer.path = Some(paths.relative_to_profiles(&to.join(rest)));
        changed = true;
    }
    if changed {
        profile.to_toml()
    } else {
        text.to_string()
    }
}

/// A profile's text from the history, pointed at the library's current
/// folder. The history keeps each profile as it was, so a profile from
/// before a move names the old folder. Undo, redo and restore put the
/// profile back through this function.
pub fn relocate(paths: &Paths, text: &str) -> String {
    let library = paths.library();
    let old: Vec<PathBuf> = (old_libraries(paths).into_iter())
        .filter(|folder| clean(folder) != clean(&library))
        .collect();
    if old.is_empty() {
        return text.to_string();
    }
    relocate_text(paths, text, &old, &library)
}

/// Keeps a copy of the archive `archive` in `<kjk>/mods/downloads`, when the
/// player turned that on, and answers where the copy is. A file there with
/// the same name and the same content counts as the copy. When a file with
/// the same name has other content, it stays, and the copy's name gets the
/// first 8 characters of its digest, such as `mod-3f9a2c81.zip`.
pub fn keep_download(paths: &Paths, archive: &Path) -> Result<Option<PathBuf>> {
    if !Folders::read(paths).keep_downloads {
        return Ok(None);
    }
    let dir = paths.downloads();
    let digest = |file: &Path| {
        vfs::profile::blake3_file(file).map_err(|error| Error::io(file.display(), error))
    };
    let name = archive
        .file_name()
        .ok_or_else(|| Error::bad("the archive has no file name"))?;
    fs::create_dir_all(&dir).map_err(|error| Error::io(dir.display(), error))?;
    let wanted = digest(archive)?;
    let mut target = dir.join(name);
    if target.exists() {
        if digest(&target)? == wanted {
            return Ok(Some(target));
        }
        let hex = blake3::Hash::from(wanted).to_hex();
        let stem = Path::new(name)
            .file_stem()
            .unwrap_or(name)
            .to_string_lossy();
        let ext = (Path::new(name).extension())
            .map(|ext| format!(".{}", ext.to_string_lossy()))
            .unwrap_or_else(String::new);
        target = dir.join(format!("{stem}-{}{ext}", &hex[..8]));
        if target.exists() && digest(&target)? == wanted {
            return Ok(Some(target));
        }
    }
    let temp = dir.join(fsio::unique_name(".keep-"));
    let copied = fs::copy(archive, &temp).and_then(|_| fsio::rename(&temp, &target));
    if let Err(error) = copied {
        let _ = fs::remove_file(&temp);
        return Err(Error::io(target.display(), error));
    }
    Ok(Some(target))
}
