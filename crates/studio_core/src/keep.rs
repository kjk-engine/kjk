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
use crate::project::{ComputedCapabilities, area_is_empty, write_atomic};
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
    /// The files that have another name than Studio would choose, by the path
    /// that Studio would choose.
    named: BTreeMap<PathBuf, PathBuf>,
    /// The files that another program deleted, and that the player knows of.
    told: BTreeSet<PathBuf>,
    /// What the player should know about the last saves, as sentences.
    notes: Vec<String>,
    /// What the files of the mod needed when Studio last looked at them.
    needs: ComputedCapabilities,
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

    /// What the file `path` had when Studio last read or wrote it.
    pub fn content(&self, path: &Path) -> Option<Vec<u8>> {
        match self.seen(path)? {
            Seen::Content(had) => Some(had),
            Seen::Skipped(_) => None,
        }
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

    /// Reads the text file `path`, if the mod has it.
    pub(crate) fn read_if_any(&self, path: &Path) -> Result<Option<String>, String> {
        match path.exists() {
            true => self.read_text(path).map(Some),
            false => Ok(None),
        }
    }

    /// Remembers that Studio does not show the file `path`, so that no save
    /// changes it.
    pub fn skip(&self, path: &Path, why: &str) {
        self.see(path, Seen::Skipped(why.to_string()));
    }

    /// Remembers that the mod has the file `named` in the place of the file
    /// `path`, which is the name that Studio would choose.
    pub(crate) fn name(&self, path: &Path, named: &Path) {
        (self.files().named).insert(path.to_path_buf(), named.to_path_buf());
    }

    /// The file that the mod has in the place of `path`.
    pub(crate) fn named(&self, path: &Path) -> PathBuf {
        let files = self.files();
        files.named.get(path).map_or(path, PathBuf::as_path).into()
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

    pub(crate) fn needs(&self) -> ComputedCapabilities {
        self.files().needs.clone()
    }

    pub(crate) fn set_needs(&self, needs: ComputedCapabilities) {
        self.files().needs = needs;
    }

    /// Remembers whether `path` is missing on the disk. Returns whether the
    /// player does not know yet that another program deleted it.
    fn newly_missing(&self, path: &Path, missing: bool) -> bool {
        let told = &mut self.files().told;
        match missing {
            true => told.insert(key(path)),
            false => {
                told.remove(&key(path));
                false
            }
        }
    }

    /// What the player should know about the last saves, as sentences. Each is
    /// returned once.
    pub fn take_notes(&self) -> Vec<String> {
        std::mem::take(&mut self.files().notes)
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

/// Everything directly in `folder` as the disk names it, by its [`key`].
fn listing(folder: &Path) -> BTreeMap<PathBuf, Vec<PathBuf>> {
    let mut found: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        found.entry(key(&path)).or_default().push(path);
    }
    found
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

/// The file `file` of the mod in `folder` as the disk names it.
pub(crate) fn on_disk(folder: &Path, file: &Path) -> Option<PathBuf> {
    let place = (file.parent()?.iter()).fold(folder.to_path_buf(), |place, name| {
        subfolder(&place, &name.to_string_lossy())
    });
    let found = listing(&place).remove(&key(&place.join(file.file_name()?)))?;
    found.into_iter().find(|path| path.is_file())
}

/// The path of `path` inside `folder`, with `/` between folders.
fn inside(folder: &Path, path: &Path) -> String {
    let name = path.strip_prefix(folder).unwrap_or(path);
    name.display().to_string().replace('\\', "/")
}

/// An error when `path`, a file or a folder of the mod in `folder`, is a link
/// or is in a folder that is a link. The mod's own folder can be a link.
pub fn check_link(folder: &Path, path: &Path) -> Result<(), String> {
    let mut place = folder.to_path_buf();
    for part in path
        .strip_prefix(folder)
        .into_iter()
        .flat_map(Path::components)
    {
        place.push(part);
        if place.is_symlink() {
            return Err(format!(
                "{} is a link. Studio never replaces a link and never writes through one",
                inside(folder, &place)
            ));
        }
    }
    Ok(())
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

/// What the disk has in the place of a file.
enum Now {
    Missing,
    /// The file as the disk names it, and what it has.
    File(PathBuf, Vec<u8>),
    /// Studio cannot change what is there, for this reason.
    Blocked(String),
}

/// One save of a project. It never changes, renames or deletes a file that
/// another program made or changed, or a file that has nothing new in Studio.
pub(crate) struct Save<'a> {
    pub folder: &'a Path,
    pub known: &'a Known,
    /// What each folder has ([`listing`]).
    listed: BTreeMap<PathBuf, BTreeMap<PathBuf, Vec<PathBuf>>>,
    writes: Vec<(PathBuf, Vec<u8>)>,
    /// The files that this save wrote, as the disk names them.
    wrote: BTreeSet<PathBuf>,
    /// The files that the project has or that the save leaves alone.
    stay: BTreeSet<PathBuf>,
    left: Vec<String>,
}

impl<'a> Save<'a> {
    pub fn new(folder: &'a Path, known: &'a Known) -> Save<'a> {
        Save {
            folder,
            known,
            listed: BTreeMap::new(),
            writes: Vec::new(),
            wrote: BTreeSet::new(),
            stay: BTreeSet::new(),
            left: Vec::new(),
        }
    }

    /// Everything on the disk that has the name of `path`, with any mix of
    /// capital and small letters.
    fn found(&mut self, path: &Path) -> Vec<PathBuf> {
        let Some(folder) = path.parent() else {
            return Vec::new();
        };
        (self.listed.entry(folder.to_path_buf()))
            .or_insert_with(|| listing(folder))
            .get(&key(path))
            .cloned()
            .unwrap_or_else(Vec::new)
    }

    fn now(&mut self, path: &Path) -> Now {
        let found = self.found(path);
        let place = found.first().map_or(path, PathBuf::as_path);
        if let Err(why) = check_link(self.folder, place) {
            return Now::Blocked(why);
        }
        match &found[..] {
            [] => Now::Missing,
            [one] => match std::fs::read(one) {
                Ok(bytes) => Now::File(one.clone(), bytes),
                Err(error) => Now::Blocked(format!("Studio cannot read the file: {error}")),
            },
            more => {
                let names: Vec<String> = (more.iter())
                    .map(|path| inside(self.folder, path))
                    .collect();
                Now::Blocked(format!(
                    "The names of {} differ only in capital and small letters, and the game reads only one of them",
                    names.join(" and ")
                ))
            }
        }
    }

    /// Says that the save leaves `path` alone, and why.
    fn leave(&mut self, path: &Path, why: &str) {
        let name = match &self.found(path)[..] {
            [one] => inside(self.folder, one),
            _ => inside(self.folder, path),
        };
        let why = why.trim_end_matches('.');
        self.stay.insert(key(path));
        self.left
            .push(format!("Studio did not change {name}. {why}."));
    }

    fn note(&self, note: String) {
        self.known.files().notes.push(note);
    }

    /// Says that the project has the file `path`, which the save plans later.
    pub fn keep(&mut self, path: &Path) {
        self.stay.insert(key(path));
    }

    /// Plans the file `path` with the resource `value`.
    pub fn gff(&mut self, path: &Path, value: &Gff) {
        self.file(
            path,
            |had| Gff::parse(had).is_ok_and(|had| had == *value),
            |_| Ok(value.write()),
        );
    }

    /// Plans the file `path` with `bytes`.
    pub fn bytes(&mut self, path: &Path, bytes: &[u8]) {
        self.file(path, |had| had == bytes, |_| Ok(bytes.to_vec()));
    }

    /// Plans the file `path` with `bytes`, if the mod does not have the file. A
    /// file that another program made stays as it is. Studio does not count it
    /// as a file of its own, so that no later save deletes it.
    pub fn new_bytes(&mut self, path: &Path, bytes: &[u8]) {
        let of_another = self.known.seen(path).is_none() && matches!(self.now(path), Now::File(..));
        match of_another {
            true => self.keep(path),
            false => self.bytes(path, bytes),
        }
    }

    /// Plans the TOML file `path` with the content `value`.
    pub fn toml<T: Text>(&mut self, path: &Path, value: &T) {
        let text = value.text();
        let read = |had: &[u8]| value.read(std::str::from_utf8(had).ok()?).ok();
        let same = |had: &[u8]| read(had).is_some_and(|had| had.text() == text);
        if value.is_empty() {
            let Some(had) = self.known.content(path) else {
                return;
            };
            // The file goes when it had nothing but what Studio removed. A
            // comment is something else, and so is a field that Studio does
            // not read.
            let alone = |old: T| {
                let had = std::str::from_utf8(&had).unwrap_or("");
                comments(had).is_empty()
                    && merged(had, &old.text(), "", value.record().as_deref())
                        .is_ok_and(|rest| rest.trim().is_empty())
            };
            if !same(&had) && read(&had).is_some_and(alone) {
                return;
            }
        }
        self.file(path, same, |had| {
            let Some(had) = had else {
                return Ok(text.clone().into_bytes());
            };
            let old = read(had).ok_or("Studio cannot read the file")?;
            let had = std::str::from_utf8(had).unwrap_or("");
            let new = merged(had, &old.text(), &text, value.record().as_deref())?;
            match value.read(&new) {
                Ok(read) if read.text() == text => Ok(new.into_bytes()),
                _ => Err("The change does not fit into the file as it is written".into()),
            }
        });
    }

    /// Plans the file `path`. `same` says whether content of the file is still
    /// what Studio has, and `make` makes the new content from what the file
    /// had. Returns whether the file will have what Studio has.
    pub fn file(
        &mut self,
        path: &Path,
        same: impl Fn(&[u8]) -> bool,
        make: impl FnOnce(Option<&[u8]>) -> Result<Vec<u8>, String>,
    ) -> bool {
        self.stay.insert(key(path));
        let seen = self.known.seen(path);
        let now = self.now(path);
        let missing = matches!(now, Now::Missing);
        let place = match &now {
            Now::File(found, _) => found.clone(),
            _ => path.to_path_buf(),
        };
        let name = inside(self.folder, &place);
        if let Some(Seen::Content(had)) = &seen
            && same(had)
        {
            if self.known.newly_missing(path, missing) {
                self.note(format!(
                    "Another program deleted {name}. Studio did not write the file again, because nothing in it was changed in Studio."
                ));
            }
            return true;
        }
        let other = |what: &str| {
            Err(format!(
                "Another program {what} the file while Studio had the project open. Open the project again to see what the file has now"
            ))
        };
        let new = match (now, seen) {
            (Now::Missing, Some(Seen::Content(had))) => make(Some(&had)).inspect(|_| {
                self.note(format!(
                    "Another program deleted {name}. Studio wrote the file again, because it was changed in Studio."
                ));
            }),
            (Now::Missing, _) => make(None),
            (_, Some(Seen::Skipped(why))) => Err(why),
            (Now::Blocked(why), _) => Err(why),
            (Now::File(_, disk), _) if same(&disk) => {
                self.known.see(path, Seen::Content(disk));
                return true;
            }
            (Now::File(..), None) => other("made"),
            (Now::File(_, disk), Some(Seen::Content(had))) if disk != had => other("changed"),
            (Now::File(_, disk), _) => make(Some(&disk)),
        };
        match new {
            Ok(bytes) => {
                self.writes.push((place, bytes));
                true
            }
            Err(why) => {
                self.leave(path, &why);
                false
            }
        }
    }

    /// Writes the planned files.
    pub fn write(&mut self) -> Result<(), String> {
        for (path, bytes) in std::mem::take(&mut self.writes) {
            write_atomic(&path, &bytes)?;
            self.known.see(&path, Seen::Content(bytes));
            self.wrote.insert(path);
        }
        self.listed.clear();
        Ok(())
    }

    /// Whether this save wrote a file directly in `folder`.
    pub fn wrote_into(&self, folder: &Path) -> bool {
        (self.wrote.iter()).any(|path| path.parent() == Some(folder))
    }

    /// Deletes the files that Studio read or wrote and that the project no
    /// longer has. A script stays, because the project does not know which
    /// scripts it has.
    pub fn remove(&mut self) -> Result<(), String> {
        let gone: Vec<(PathBuf, Vec<u8>)> = (self.known.files().seen.iter())
            .filter(|(path, _)| path.starts_with(self.folder) && !self.stay.contains(*path))
            .filter(|(path, _)| path.extension().is_none_or(|ending| ending != "nss"))
            .filter_map(|(path, seen)| match seen {
                Seen::Content(had) => Some((path.clone(), had.clone())),
                Seen::Skipped(_) => None,
            })
            .collect();
        for (path, had) in gone {
            let why = match self.now(&path) {
                Now::File(found, now) if now == had => {
                    std::fs::remove_file(&found)
                        .map_err(|error| format!("{}: {error}", found.display()))?;
                    None
                }
                Now::Missing => None,
                Now::File(..) => Some("Another program changed the file".to_string()),
                Now::Blocked(why) => Some(why),
            };
            match why {
                None => _ = self.known.files().seen.remove(&path),
                Some(why) => {
                    self.leave(
                        &path,
                        &format!("The project does not need it any more. {why}"),
                    );
                }
            }
        }
        self.listed.clear();
        Ok(())
    }

    /// Gives the files that this save wrote names in lowercase. Returns what
    /// the save left alone.
    pub fn finish(self) -> Result<Vec<String>, String> {
        let own_names: Vec<PathBuf> = self.known.files().named.values().cloned().collect();
        for path in self.wrote.iter().filter(|path| !own_names.contains(path)) {
            small_letters(path)?;
        }
        Ok(self.left)
    }
}

/// Gives the file `path` its name in lowercase. A disk that does not
/// distinguish between capital and small letters needs a second name in
/// between. The file keeps its name when another file has the new one.
fn small_letters(path: &Path) -> Result<(), String> {
    let small = key(path);
    let mut between = small.clone().into_os_string();
    between.push(".casefix");
    let between = PathBuf::from(between);
    let taken = |path: &Path| path.symlink_metadata().is_ok();
    if small == *path || taken(&between) {
        return Ok(());
    }
    let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    std::fs::rename(path, &between).map_err(|error| failed(path, error))?;
    let back = || std::fs::rename(&between, path).map_err(|error| failed(path, error));
    if taken(&small) {
        return back();
    }
    std::fs::rename(&between, &small).map_err(|error| {
        let _ = back();
        failed(&small, error)
    })
}
