//! The mods folders that the player sets on the Mods page of the launcher's
//! Settings (plan sections 5.4 and 6.7): where the library is, and whether
//! kjk keeps a copy of each archive that the player adds.
//!
//! The library starts in `<kjk>/mods/library`. The player can move it to
//! another folder, such as one on a larger disk ([`move_library`]). kjk
//! copies every file to the new folder and checks each copy. Then it points
//! every profile at the new folder, and only then does it delete the old
//! files. A move that fails at any step leaves the library where it was. kjk
//! deletes only files that it copied itself, and it compares folders by
//! their real places on the disk.
//!
//! The copies of the original archives go in `<kjk>/mods/downloads`, which
//! stays in the kjk folder ([`keep_download`]).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use vfs::profile::Profile;

use crate::access::{self, Caller};
use crate::import::Progress;
use crate::issues::stamps_of;
use crate::paths::clean;
use crate::store::State;
use crate::{Error, ErrorCode, Paths, Result, fsio, live, own, store};

/// The `settings.json` key of the library folder. kjk uses
/// `<kjk>/mods/library` when the key is missing.
pub const LIBRARY_KEY: &str = "mods.library";

/// The `settings.json` key of the switch that keeps a copy of each added
/// archive, `"true"` or `"false"`. The switch starts off.
pub const KEEP_DOWNLOADS_KEY: &str = "mods.keep_downloads";

/// The file that marks a folder as the copy of a move that has not ended
/// ([`Mark`]). A move that stopped half way can start again in the folder
/// that has its mark.
const MOVE_MARK: &str = ".kjk-move";

/// The message of the refusal to change the mods folders.
pub const ONLY_YOU_FOLDERS: &str = "Only you can change the mods folders, on the Mods page of the launcher's Settings or with kjk mod folders --actor You in a terminal.";

/// The mods folders, as the `folders` request answers them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Folders {
    /// The library folder.
    pub library: PathBuf,
    /// Whether the library folder is there. It is not there before the
    /// player adds the first mod, and while its disk is not connected.
    pub library_exists: bool,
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
        let library = paths.library();
        Folders {
            library_exists: library.is_dir(),
            library,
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
    /// Moves the library although kjk does not find the old folder and
    /// profiles use mods from it. Those mods are then paused until the
    /// player adds them again.
    pub without_old_files: bool,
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
        Some(to) => move_library(paths, to, change.without_old_files, progress)?,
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
    let io = |error| Error::io(library.display(), error);
    if !library.try_exists().map_err(io)? {
        return Ok(Vec::new());
    }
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

/// Refuses to move the library away from the folder `from`, in which kjk
/// found no file, when a profile uses mods from it. The disk of the folder is
/// probably not connected, and after the move every profile would name mods
/// that are not there.
fn check_old_files(paths: &Paths, from: &Path) -> Result<()> {
    let base = paths.profiles();
    let users: Vec<String> = (store::profile_slugs(paths).into_iter())
        .filter(|slug| {
            store::read_profile(paths, slug)
                .is_ok_and(|profile| crate::bus::uses_dir(&profile, &base, from))
        })
        .collect();
    if users.is_empty() {
        return Ok(());
    }
    let what = if from.is_dir() {
        own!("The library folder {} is empty", from.display())
    } else {
        own!("kjk cannot find the library folder {}", from.display())
    };
    let users = match users.as_slice() {
        [one] => own!(", and the profile {one} uses"),
        // The slugs of profiles are plain names.
        all => own!(", and the profiles {} use", all.join(", "); &all.join(", ")),
    };
    Err(Error::new(
        ErrorCode::LibraryMissing,
        what.then(users)
            .then(" mods from it. The library stays where it is."),
    )
    .hint("connect the disk of that folder and try again, or add --without-old-files to go on without those mods"))
}

/// The real place of the folder `path`, with its links followed and in the
/// letter case that the disk has. `path` need not exist.
fn real(path: &Path) -> Result<PathBuf> {
    agent_guard::resolved(path).map_err(|_| {
        Error::bad(own!(
            "kjk cannot read the folder {}, so the library stays where it is.",
            path.display()
        ))
    })
}

/// Whether the real places `a` and `b` are the same folder.
fn same_place(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |path: &Path| fs::metadata(path).map(|meta| (meta.dev(), meta.ino()));
        if let (Ok(a), Ok(b)) = (id(a), id(b)) {
            return a == b;
        }
    }
    a == b
}

/// Whether the real place `inner` is the folder `outer` or is inside it.
fn is_in(inner: &Path, outer: &Path) -> bool {
    inner.ancestors().any(|folder| same_place(folder, outer))
}

/// Refuses `to` as the new library folder when it is not a full path.
fn check_plain(to: &Path) -> Result<()> {
    let plain = to.is_absolute()
        && !(to.components()).any(|part| matches!(part, Component::ParentDir | Component::CurDir));
    if plain {
        return Ok(());
    }
    Err(Error::bad(own!(
        "The library folder must be a full path without . or .., and {} is not.",
        to.display()
    )))
}

/// Refuses `to` as the new library folder when it is inside the old library
/// `from` or around it, or when it is inside the kjk folder but is not
/// `<kjk>/mods/library`.
fn check_place(paths: &Paths, from: &Path, to: &Path) -> Result<()> {
    let (real_from, real_to) = (real(from)?, real(to)?);
    if is_in(&real_to, &real_from) || is_in(&real_from, &real_to) {
        return Err(Error::bad(own!(
            "The new library folder {} cannot be inside the old library folder or contain it.",
            to.display()
        )));
    }
    let default = paths.default_library();
    if is_in(&real_to, &real(&paths.root)?) && !same_place(&real_to, &real(&default)?) {
        return Err(Error::bad(own!(
            "A library inside the kjk folder must be {}, so kjk refuses {}.",
            default.display(),
            to.display()
        )));
    }
    Ok(())
}

/// What the file [`MOVE_MARK`] contains.
#[derive(Serialize, Deserialize)]
struct Mark {
    /// The token of the move, which `state.json` has too
    /// ([`State::library_move`]).
    token: String,
}

/// The token of the mark in the folder `to`, when a move left one there.
fn read_mark(to: &Path) -> Option<String> {
    let file = to.join(MOVE_MARK);
    if !file.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mark: Mark = fsio::read_json(&file).ok()??;
    Some(mark.token)
}

/// Writes the token of the move that runs now to `state.json`, or takes it
/// out. The caller keeps the mods folder's lock.
fn write_token(paths: &Paths, token: Option<&str>) -> Result<()> {
    let mut state = State::read(paths)?;
    state.library_move = token.map(str::to_string);
    let file = paths.state();
    fsio::write_json(&file, &state).map_err(|error| Error::io(file.display(), error))
}

/// Whether the folder `to` has anything that is not a mark or a file with
/// the name of one of `files`. A link counts as something else.
fn has_other_files(to: &Path, files: &[LibraryFile]) -> std::io::Result<bool> {
    let known: BTreeSet<&str> = files.iter().map(|(rel, ..)| rel.as_str()).collect();
    let mut folders = vec![(String::new(), to.to_path_buf())];
    while let Some((prefix, folder)) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let rel = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if kind.is_dir() {
                folders.push((format!("{rel}/"), entry.path()));
            } else if !kind.is_file() || (rel != MOVE_MARK && !known.contains(rel.as_str())) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The new library folder while kjk copies the files into it.
struct Target<'a> {
    folder: &'a Path,
    /// The token of this move.
    token: String,
    /// Whether kjk made the folder.
    made: bool,
}

impl<'a> Target<'a> {
    /// Marks the folder `to` for the copies of `files`. The folder must be
    /// new or empty. It may also have the mark of a move that stopped, when
    /// `state.json` has the same token and the folder has nothing but copies
    /// of `files`. kjk deletes nothing here.
    fn claim(paths: &Paths, to: &'a Path, files: &[LibraryFile]) -> Result<Target<'a>> {
        let io = |error| Error::io(to.display(), error);
        let made = match fs::metadata(to) {
            Ok(meta) if !meta.is_dir() => {
                return Err(Error::bad(own!(
                    "{} is a file, and the library needs a folder.",
                    to.display()
                )));
            }
            Ok(_) => false,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            Err(error) => return Err(io(error)),
        };
        if !made && fs::read_dir(to).map_err(io)?.next().is_some() {
            let token = State::read(paths)?.library_move;
            return match token.filter(|token| read_mark(to).as_ref() == Some(token)) {
                Some(token) if !has_other_files(to, files).map_err(io)? => Ok(Target {
                    folder: to,
                    token,
                    made: false,
                }),
                _ => Err(Error::bad(own!(
                    "The folder {} has files in it, so kjk cannot move the library there.",
                    to.display()
                ))
                .hint("choose an empty folder or a new one")),
            };
        }
        let token = store::new_id("move-");
        {
            let _lock = store::lock(paths)?;
            write_token(paths, Some(&token))?;
        }
        fs::create_dir_all(to).map_err(io)?;
        let target = Target {
            folder: to,
            token,
            made,
        };
        let mark = serde_json::json!({ "token": target.token }).to_string();
        if let Err(error) = fsio::write_new(&to.join(MOVE_MARK), mark.as_bytes()) {
            target.remove_folder();
            return Err(io(error));
        }
        Ok(target)
    }

    /// Whether the folder still has this move's mark.
    fn is_marked(&self) -> bool {
        read_mark(self.folder).as_ref() == Some(&self.token)
    }

    /// Deletes the folder when kjk made it and it is empty.
    fn remove_folder(&self) {
        if self.made {
            let _ = fs::remove_dir(self.folder);
        }
    }

    /// Takes back a move that failed: deletes the copies of `files`, the
    /// mark and the folders that are empty then. Any other file stays.
    fn discard(&self, files: &[LibraryFile]) {
        let copies: Vec<PathBuf> = (files.iter())
            .map(|(rel, ..)| self.folder.join(rel))
            .collect();
        delete_files(self.folder, &copies);
        let _ = fsio::remove_file(&self.folder.join(MOVE_MARK));
        self.remove_folder();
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
        // A stopped move can leave a copy that is read-only.
        fsio::remove_file(&copy).map_err(io)?;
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
/// runs, because the game reads the library's files. It also refuses a
/// second move while one runs: this move keeps the lock file
/// [`Paths::move_lock`] from its first check until its last delete. When the
/// old library has no files and a profile uses mods from it, kjk refuses the
/// move with [`ErrorCode::LibraryMissing`] unless `without_old_files` is
/// true.
///
/// 1. kjk copies every file of the library into `to`, without the lock of
///    the mods folder, and checks each copy.
/// 2. Under that lock, kjk refuses the move when the library changed during
///    the copy. Otherwise it points every profile at `to` and writes the
///    new folder to `settings.json`. The move is no revision, because the
///    game loads the same files from the new folder.
/// 3. kjk deletes each old file that it copied, and then each old folder
///    that is empty. It never deletes a file that it did not copy.
pub fn move_library(
    paths: &Paths,
    to: &Path,
    without_old_files: bool,
    progress: &mut dyn FnMut(Progress),
) -> Result<Option<Moved>> {
    let lock = paths.move_lock();
    let moving = fsio::Lock::acquire_within(&lock, Duration::ZERO)
        .map_err(|error| Error::io(lock.display(), error))?;
    let Some(_moving) = moving else {
        return Err(Error::bad(
            "kjk is moving the library already, so a second move cannot start.",
        )
        .hint("wait until that move ends"));
    };
    let from = paths.library();
    check_plain(to)?;
    if same_place(&real(&from)?, &real(to)?) {
        return Ok(None);
    }
    let running = || {
        Error::bad("kjk is running, so the library cannot move.")
            .hint("close kjk, then move the library again")
    };
    if live::running(paths) {
        return Err(running());
    }
    check_place(paths, &from, to)?;
    let files = library_files(&from)?;
    if files.is_empty() && !without_old_files {
        check_old_files(paths, &from)?;
    }
    let target = Target::claim(paths, to, &files)?;
    let moved = copy_and_check(&files, to, progress).and_then(|()| {
        let _lock = store::lock(paths)?;
        if live::running(paths) {
            return Err(running());
        }
        let unchanged = |now: &[LibraryFile]| {
            now.len() == files.len()
                && (now.iter().zip(&files)).all(|(a, b)| (&a.0, a.2) == (&b.0, b.2))
        };
        if paths.library() != from || !target.is_marked() || !unchanged(&library_files(&from)?) {
            return Err(Error::bad(
                "Another program changed the library while kjk copied it, so the library stays where it was.",
            )
            .hint("move the library again"));
        }
        // The mark goes before any file names the new folder, so the folder
        // that the settings name never has one.
        let mark = to.join(MOVE_MARK);
        fsio::remove_file(&mark).map_err(|error| Error::io(mark.display(), error))?;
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
        let _ = write_token(paths, None);
        let _ = live::write_locked(paths);
        Ok(profiles)
    });
    let profiles = match moved {
        Ok(profiles) => profiles,
        Err(error) => {
            target.discard(&files);
            return Err(error);
        }
    };
    let old: Vec<PathBuf> = files.iter().map(|(_, path, _)| path.clone()).collect();
    let left_behind = delete_files(&from, &old);
    let _ = fs::remove_dir(&from);
    Ok(Some(Moved {
        files: files.len() as u64,
        bytes: files.iter().map(|(_, _, size)| size).sum(),
        left_behind,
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

/// Deletes each file of `files`, and then each folder inside `root` that is
/// empty because of it, deepest first. It answers how many files stayed.
fn delete_files(root: &Path, files: &[PathBuf]) -> u64 {
    let mut left = 0;
    let mut folders = BTreeSet::new();
    for path in files {
        if fsio::remove_file(path).is_err() {
            left += 1;
        }
        folders.extend((path.ancestors().skip(1)).take_while(|folder| *folder != root));
    }
    for folder in folders.iter().rev() {
        let _ = fs::remove_dir(folder);
    }
    left
}

/// `text` with each layer path that points into one of the folders `old`
/// pointed at the same place in `to`. A profile that names none of them
/// comes back unchanged.
/// The stamp of a warning that the player ignored depends on the mods'
/// paths. The mods themselves did not change, so an entry that matched them
/// before matches them after. An entry that was out of date stays so.
fn relocate_text(paths: &Paths, text: &str, old: &[PathBuf], to: &Path) -> String {
    let Ok(mut profile) = Profile::from_toml(text) else {
        return text.to_string();
    };
    let base = paths.profiles();
    let old: Vec<PathBuf> = old.iter().map(|folder| clean(folder)).collect();
    let active: Vec<bool> = (profile.manager.ignored.iter())
        .map(|entry| stamps_of(&profile, &entry.mods).as_ref() == Some(&entry.stamps))
        .collect();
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
    if !changed {
        return text.to_string();
    }
    let mut ignored = std::mem::take(&mut profile.manager.ignored);
    for entry in ignored
        .iter_mut()
        .zip(active)
        .filter_map(|(entry, active)| active.then_some(entry))
    {
        if let Some(stamps) = stamps_of(&profile, &entry.mods) {
            entry.stamps = stamps;
        }
    }
    profile.manager.ignored = ignored;
    profile.to_toml()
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
