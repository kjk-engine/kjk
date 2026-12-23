//! What a save leaves as it is.
//!
//! A mod can have files, comments and fields that Studio does not show, and a
//! person or an AI can change a file while Studio has the mod open. A save
//! therefore writes only the files whose content was changed in Studio, puts
//! only the change into a TOML file, and deletes only files that Studio read
//! or wrote itself. A file that a save cannot change without losing something
//! is not written, and the save says why.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use fmt_odyssey::gff::{Gff, GffStruct};
use level_data::area::AreaFile;
use level_data::cut::CutFile;
use level_data::kinds::KindsFile;
use level_data::map::MapFile;

use crate::journal;
use crate::project::{About, area_is_empty, write_atomic};
use crate::toml_merge::{comments, merged};

/// What Studio knows about a file of the mod.
#[derive(Debug, Clone)]
enum Seen {
    /// The content that Studio last read or wrote.
    Content(Vec<u8>),
    /// Studio does not show the file, for this reason.
    Skipped(String),
}

#[derive(Debug, Default)]
struct Files {
    /// By their path with the file name in lowercase.
    seen: BTreeMap<PathBuf, Seen>,
    /// Whether Studio looked at every file of the mod. A file that is not in
    /// `seen` is then a file that another program made later.
    all: bool,
    /// What Studio last read from `mod.toml` or wrote into it.
    about: Option<About>,
}

/// The files of a mod that Studio read or wrote. Copies of a project share it.
#[derive(Debug, Clone, Default)]
pub struct Known(Arc<Mutex<Files>>);

/// What Studio knows about the files on the disk is no part of the project's
/// content.
impl PartialEq for Known {
    fn eq(&self, _: &Known) -> bool {
        true
    }
}

impl Known {
    fn files(&self) -> MutexGuard<'_, Files> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn see(&self, path: &Path, seen: Seen) {
        self.files().seen.insert(key(path), seen);
    }

    fn seen(&self, path: &Path) -> Option<Seen> {
        self.files().seen.get(&key(path)).cloned()
    }

    /// Says that Studio has looked at every file of the mod, and what
    /// `mod.toml` says.
    pub(crate) fn opened(&self, about: About) {
        let mut files = self.files();
        files.all = true;
        files.about = Some(about);
    }

    pub(crate) fn about(&self) -> Option<About> {
        self.files().about.clone()
    }

    pub(crate) fn set_about(&self, about: About) {
        self.files().about = Some(about);
    }

    /// Reads the file `path` and remembers what it has.
    pub fn read(&self, path: &Path) -> Result<Vec<u8>, String> {
        let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        self.see(path, Seen::Content(bytes.clone()));
        Ok(bytes)
    }

    /// Reads the text file `path` and remembers what it has.
    pub fn read_text(&self, path: &Path) -> Result<String, String> {
        String::from_utf8(self.read(path)?)
            .map_err(|_| format!("{}: the file is not valid UTF-8", path.display()))
    }

    /// Remembers that Studio does not show the file `path`, so that no save
    /// changes it.
    pub fn skip(&self, path: &Path, why: &str) {
        self.see(path, Seen::Skipped(why.to_string()));
    }

    /// The files whose content Studio has now.
    pub(crate) fn contents(&self) -> BTreeSet<PathBuf> {
        (self.files().seen.iter())
            .filter(|(_, seen)| matches!(seen, Seen::Content(_)))
            .map(|(path, _)| path.clone())
            .collect()
    }

    /// Remembers that Studio does not show the files that it read and that are
    /// not in `before`. A save would otherwise delete them, because the project
    /// does not have their content.
    pub(crate) fn skip_after(&self, before: &BTreeSet<PathBuf>, why: &str) {
        for (path, seen) in &mut self.files().seen {
            if !before.contains(path) {
                *seen = Seen::Skipped(why.to_string());
            }
        }
    }
}

/// `path` with its file name in lowercase, because the game does not
/// distinguish between capital and small letters.
fn key(path: &Path) -> PathBuf {
    match path.file_name().and_then(|name| name.to_str()) {
        Some(name) => path.with_file_name(name.to_ascii_lowercase()),
        None => path.to_path_buf(),
    }
}

/// The file `path` as the disk names it, with any mix of capital and small
/// letters in its file name.
fn on_disk(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let wanted = key(path);
    let entries = std::fs::read_dir(path.parent()?).ok()?;
    (entries.flatten().map(|entry| entry.path())).find(|found| key(found) == wanted)
}

/// The folder `name` of the mod in `folder`, with any mix of capital and small
/// letters in its name.
pub(crate) fn subfolder(folder: &Path, name: &str) -> PathBuf {
    let plain = folder.join(name);
    if plain.is_dir() {
        return plain;
    }
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    (entries.map(|entry| entry.path()))
        .find(|found| {
            let found_name = found.file_name().and_then(|name| name.to_str());
            found_name.is_some_and(|found| found.eq_ignore_ascii_case(name)) && found.is_dir()
        })
        .unwrap_or(plain)
}

/// A TOML file of a mod that Studio changes.
pub(crate) trait Text: Sized {
    /// The same kind of content as `self` from the text of a file.
    fn read(&self, text: &str) -> Result<Self, String>;
    fn text(&self) -> String;
    /// Whether the file has nothing to say, so that the mod does not need it.
    fn is_empty(&self) -> bool {
        false
    }
    /// The record that the content belongs to, in a file of records.
    fn record(&self) -> Option<String> {
        None
    }
}

macro_rules! level_file {
    ($kind:ty $(, $empty:expr)?) => {
        impl Text for $kind {
            fn read(&self, text: &str) -> Result<$kind, String> {
                <$kind>::parse(text)
            }

            fn text(&self) -> String {
                self.write()
            }

            $(fn is_empty(&self) -> bool {
                $empty(self)
            })?
        }
    };
}
level_file!(AreaFile, area_is_empty);
level_file!(KindsFile, |file: &KindsFile| file.kinds.is_empty());
level_file!(MapFile);
level_file!(CutFile);

/// The quests of the mod (`records/quests.rec.toml`).
pub(crate) struct Quests {
    pub game: String,
    pub categories: Vec<GffStruct>,
}

impl Text for Quests {
    fn read(&self, text: &str) -> Result<Quests, String> {
        Ok(Quests {
            game: self.game.clone(),
            categories: journal::read_quests_rec(text, crate::project::QUESTS_REC_REL)?,
        })
    }

    fn text(&self) -> String {
        journal::write_quests_rec(&self.game, &self.categories)
    }

    fn is_empty(&self) -> bool {
        self.categories.is_empty()
    }

    fn record(&self) -> Option<String> {
        Some(journal::record_of(&self.game))
    }
}

/// One save of a project: the files to write, the files that stay, and the
/// files that the save leaves alone.
pub(crate) struct Save<'a> {
    folder: &'a Path,
    known: &'a Known,
    writes: Vec<(PathBuf, Vec<u8>)>,
    stay: BTreeSet<PathBuf>,
    left: Vec<String>,
}

impl<'a> Save<'a> {
    pub fn new(folder: &'a Path, known: &'a Known) -> Save<'a> {
        Save {
            folder,
            known,
            writes: Vec::new(),
            stay: BTreeSet::new(),
            left: Vec::new(),
        }
    }

    /// Says that the save leaves `path` alone, and why.
    pub fn leave(&mut self, path: &Path, why: &str) {
        let name = path.strip_prefix(self.folder).unwrap_or(path);
        let name = name.display().to_string().replace('\\', "/");
        let why = why.trim_end_matches('.');
        self.stay.insert(key(path));
        self.left
            .push(format!("Studio did not change {name}. {why}."));
    }

    /// Plans the file `path` with the resource `value`.
    pub fn gff(&mut self, path: &Path, value: &Gff) {
        self.file(
            path,
            |had| Gff::parse(had).is_ok_and(|had| had == *value),
            |_| Ok(value.write()),
        );
    }

    /// Plans the TOML file `path` with the content `value`.
    pub fn toml<T: Text>(&mut self, path: &Path, value: &T) {
        let text = value.text();
        let read = |had: &[u8]| value.read(std::str::from_utf8(had).ok()?).ok();
        if value.is_empty() {
            // The file goes when it has nothing else, and a comment is
            // something else.
            let Some(Seen::Content(had)) = self.known.seen(path) else {
                return;
            };
            let alone = |old: T| {
                let had = std::str::from_utf8(&had).unwrap_or("");
                comments(had).is_empty()
                    && merged(had, &old.text(), "", value.record().as_deref())
                        .is_ok_and(|rest| rest.trim().is_empty())
            };
            if read(&had).is_none_or(alone) {
                return;
            }
        }
        let all = self.known.files().all;
        self.file(
            path,
            |had| read(had).is_some_and(|had| had.text() == text),
            |had| {
                let Some((had, old)) = had.and_then(|had| Some((had, read(had)?))) else {
                    return match had {
                        Some(_) if all => Err("Studio cannot read the file".into()),
                        _ => Ok(text.clone().into_bytes()),
                    };
                };
                let had = std::str::from_utf8(had).unwrap_or("");
                let new = merged(had, &old.text(), &text, value.record().as_deref())?;
                match value.read(&new) {
                    Ok(read) if read.text() == text => Ok(new.into_bytes()),
                    _ => Err("The change does not fit into the file as it is written".into()),
                }
            },
        );
    }

    /// Plans the file `path`. `same` says whether content that Studio read
    /// before is still what Studio has, and `make` makes the new content from
    /// what the file has now.
    fn file(
        &mut self,
        path: &Path,
        same: impl Fn(&[u8]) -> bool,
        make: impl FnOnce(Option<&[u8]>) -> Result<Vec<u8>, String>,
    ) {
        self.stay.insert(key(path));
        let disk = on_disk(path).and_then(|path| std::fs::read(path).ok());
        let changed = |what: &str| {
            Err(format!(
                "Another program {what} the file while Studio had the project open. Open the project again to see what the file has now"
            ))
        };
        let new = match (&disk, self.known.seen(path)) {
            (Some(_), Some(Seen::Skipped(why))) => Err(why),
            (Some(_), Some(Seen::Content(had))) if same(&had) => return,
            (Some(disk), Some(Seen::Content(had))) if *disk != had => changed("changed"),
            (Some(disk), None) if same(disk) => {
                self.known.see(path, Seen::Content(disk.clone()));
                return;
            }
            (Some(_), None) if self.known.files().all => changed("made"),
            _ => make(disk.as_deref()),
        };
        match new {
            Ok(bytes) => self.writes.push((path.to_path_buf(), bytes)),
            Err(why) => self.leave(path, &why),
        }
    }

    /// Plans the file `path` with `bytes`, whatever it has now.
    pub fn whole(&mut self, path: &Path, bytes: Vec<u8>) {
        self.stay.insert(key(path));
        if std::fs::read(path).ok().as_ref() != Some(&bytes) {
            self.writes.push((path.to_path_buf(), bytes));
        }
    }

    /// Writes the planned files.
    pub fn write(&mut self) -> Result<(), String> {
        for (path, bytes) in std::mem::take(&mut self.writes) {
            write_atomic(&path, &bytes)?;
            self.known.see(&path, Seen::Content(bytes));
        }
        Ok(())
    }

    /// The files that Studio read or wrote and that the project no longer has,
    /// with what they had.
    fn gone(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        (self.known.files().seen.iter())
            .filter(|(path, _)| path.starts_with(self.folder) && !self.stay.contains(*path))
            .filter_map(|(path, seen)| match seen {
                Seen::Content(had) => Some((path.clone(), had.clone())),
                Seen::Skipped(_) => None,
            })
            .collect()
    }

    /// Whether the project has a file directly in the folder `name` of the mod.
    pub fn writes_into(&self, name: &str) -> bool {
        let folder = subfolder(self.folder, name);
        (self.stay.iter()).any(|path| path.parent() == Some(folder.as_path()))
    }

    /// Whether the folder `name` of the mod still has a file after the save.
    pub fn has_files(&self, name: &str) -> bool {
        let gone = self.gone();
        let mut folders = vec![subfolder(self.folder, name)];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if !gone.contains_key(&key(&path)) {
                    return true;
                }
            }
        }
        false
    }

    /// Deletes the files that Studio read or wrote and that the project no
    /// longer has, and gives the others names in lowercase. Returns what the
    /// save left alone.
    pub fn finish(mut self) -> Result<Vec<String>, String> {
        for (path, had) in self.gone() {
            let found = on_disk(&path);
            let now = found.as_ref().and_then(|found| std::fs::read(found).ok());
            if now.as_ref().is_none_or(|now| *now == had) {
                if let Some(found) = found {
                    std::fs::remove_file(&found)
                        .map_err(|error| format!("{}: {error}", found.display()))?;
                }
                self.known.files().seen.remove(&path);
            } else {
                self.leave(
                    &path,
                    "The project does not need the file any more, but another program changed it",
                );
            }
        }
        let folders: BTreeSet<&Path> = self.stay.iter().filter_map(|path| path.parent()).collect();
        for folder in folders {
            small_letters(folder, &self.stay)?;
        }
        Ok(self.left)
    }
}

/// Gives each file of `folder` that is in `stay` its name in lowercase.
///
/// A system that distinguishes between capital and small letters can have the
/// new file beside the old one, and the old one goes. On other systems a
/// rename that changes only the letters needs a second name in between.
fn small_letters(folder: &Path, stay: &BTreeSet<PathBuf>) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    let files: BTreeSet<PathBuf> = (entries.flatten().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .collect();
    let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    for path in &files {
        let small = key(path);
        if small == *path || !stay.contains(&small) {
            continue;
        }
        if files.contains(&small) {
            std::fs::remove_file(path).map_err(|error| failed(path, error))?;
            continue;
        }
        let mut between = small.clone().into_os_string();
        between.push(".casefix");
        let between = PathBuf::from(between);
        std::fs::rename(path, &between).map_err(|error| failed(path, error))?;
        if let Err(error) = std::fs::rename(&between, &small) {
            let _ = std::fs::rename(&between, path);
            return Err(failed(&small, error));
        }
    }
    Ok(())
}
