use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io;
use std::path::{Path, PathBuf};

use crate::profile::Profile;
use crate::{Install, WorkshopItem};

/// Every file under a root, keyed by its lowercased `/`-separated relative
/// path. Linux and macOS installs mix `Override/` and `override/`; lookups
/// through the index behave the same on every OS.
///
/// An install's index (`of_install`) also holds the Steam Workshop items
/// the game loads, each indexed the same way (`workshop`); the lookups here
/// are the game folder's alone, and the resolver ranks the items' files.
/// A Jedi Academy install's names its mod folder (`ja_mod`), whose files
/// are in the index under its name.
#[derive(Debug, Default)]
pub struct DirIndex {
    files: BTreeMap<String, IndexedFile>,
    collisions: Vec<CaseCollision>,
    workshop: Vec<WorkshopFolder>,
    ja_mod: Option<String>,
}

#[derive(Debug, Clone)]
struct IndexedFile {
    path: PathBuf,
    size: u64,
    /// Modification time as nanoseconds since `UNIX_EPOCH`, captured during
    /// `DirIndex::build` from the same `DirEntry::metadata` / symlink target
    /// metadata read used for `size`. A file of the store has
    /// `store::content_number` in its place.
    modified: Option<u128>,
}

fn modified_nanos(meta: &std::fs::Metadata) -> Option<u128> {
    Some(
        meta.modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos()),
    )
}

/// A Steam Workshop item's folder, indexed.
#[derive(Debug)]
pub struct WorkshopFolder {
    pub id: u64,
    pub files: DirIndex,
}

/// One copy of a file (`DirIndex::copies`): its name (after the item's
/// label, for a Workshop item's), where it is, and whose it is.
#[derive(Debug, Clone)]
pub struct FileCopy<'a> {
    pub name: String,
    pub path: &'a Path,
    /// The Workshop item's id; `None` for the game folder's.
    pub item: Option<u64>,
}

impl WorkshopFolder {
    /// What the item's files are named by, before their path in it
    /// (`workshop/485537937`): its layers' names, its fingerprint group's.
    pub fn label(&self) -> String {
        format!("workshop/{}", self.id)
    }
}

/// Two files whose paths differ only in case. The first one found is kept;
/// which one that is depends on the filesystem, so a collision is reported
/// rather than resolved silently.
#[derive(Debug, Clone)]
pub struct CaseCollision {
    pub key: String,
    pub kept: PathBuf,
    pub ignored: PathBuf,
}

impl DirIndex {
    /// The install's data folder and the Workshop items its game loads
    /// (`Install::workshop_items`), in their load order; Jedi Academy's
    /// mod folder when one is named and found (`Install::ja_mod_folder`).
    pub fn of_install(install: &Install) -> io::Result<DirIndex> {
        DirIndex::with_items(install, install.workshop_items().items)
    }

    /// Like [`DirIndex::of_install`], with only the files of the player that
    /// `profile` loads. Without the profile's Override layer, no file of the
    /// `override/` folder is in the index. Only the Workshop items that the
    /// profile has on are in it, in the profile's order
    /// ([`Install::workshop_items_for`]).
    pub fn of_install_for(install: &Install, profile: &Profile) -> io::Result<DirIndex> {
        let mut index = DirIndex::with_items(install, install.workshop_items_for(profile).items)?;
        if !profile.uses_override() {
            let kept = |key: &str| !key.starts_with("override/");
            index.files.retain(|key, _| kept(key));
            index.collisions.retain(|collision| kept(&collision.key));
        }
        Ok(index)
    }

    fn with_items(install: &Install, items: Vec<WorkshopItem>) -> io::Result<DirIndex> {
        let mut index = DirIndex::build(&install.data_root)?;
        for item in items {
            let files = DirIndex::build(&item.folder)?;
            index.workshop.push(WorkshopFolder { id: item.id, files });
        }
        if let Ok(Some((folder, path))) = install.ja_mod_folder() {
            if install.outside_data_root(&path) {
                index.graft(&folder, DirIndex::build(&path)?);
            }
            index.ja_mod = Some(folder);
        }
        Ok(index)
    }

    /// `other`'s files put in this index under `folder/`, as if the folder
    /// lay at its root: a mod folder kept elsewhere (`Install::ja_mod_folder`).
    /// A file the index already holds at that path is kept.
    fn graft(&mut self, folder: &str, other: DirIndex) {
        let folder = normalize(folder);
        for (key, file) in other.files {
            let key = format!("{folder}/{key}");
            match self.files.get(&key) {
                Some(kept) => self.collisions.push(CaseCollision {
                    key,
                    kept: kept.path.clone(),
                    ignored: file.path,
                }),
                None => {
                    self.files.insert(key, file);
                }
            }
        }
        self.collisions.extend(other.collisions);
    }

    /// This index with `folder` (a folder at its root, any case) as Jedi
    /// Academy's mod folder.
    pub fn with_ja_mod(mut self, folder: &str) -> DirIndex {
        self.ja_mod = Some(normalize(folder));
        self
    }

    /// This index with no mod folder: Jedi Academy's `base/` alone.
    pub fn without_ja_mod(mut self) -> DirIndex {
        self.ja_mod = None;
        self
    }

    /// Jedi Academy's mod folder, lowercased (`md`): its archives and files
    /// load after `base/`'s (`ja::JaStack`).
    pub fn ja_mod(&self) -> Option<&str> {
        self.ja_mod.as_deref()
    }

    /// This index with `items` as its Workshop items, in load order.
    pub fn with_workshop(mut self, items: Vec<WorkshopFolder>) -> DirIndex {
        self.workshop = items;
        self
    }

    /// A copy of this index without its Steam Workshop items, for reading
    /// the stock install alone (`Resolver::stock`).
    pub fn without_workshop(&self) -> DirIndex {
        DirIndex {
            files: self.files.clone(),
            collisions: self.collisions.clone(),
            workshop: Vec::new(),
            ja_mod: self.ja_mod.clone(),
        }
    }

    /// This index without the files in `hidden`, which are relative paths
    /// in any case and with either kind of slash. A profile layer's
    /// `hidden_files` list names the files that staging leaves out.
    pub fn without_files<'a>(mut self, hidden: impl IntoIterator<Item = &'a str>) -> DirIndex {
        for relative in hidden {
            self.files.remove(&normalize(relative));
        }
        self
    }

    /// This index with `files` too, each a relative path and the real file
    /// that has its bytes. A file the index already has at a path is kept.
    pub fn with_files<'a>(
        mut self,
        files: impl IntoIterator<Item = (&'a str, &'a Path)>,
    ) -> io::Result<DirIndex> {
        for (relative, path) in files {
            if let Entry::Vacant(free) = self.files.entry(normalize(relative)) {
                let meta = std::fs::metadata(path)?;
                free.insert(IndexedFile {
                    path: path.to_path_buf(),
                    size: meta.len(),
                    modified: store::content_number(path).or_else(|| modified_nanos(&meta)),
                });
            }
        }
        Ok(self)
    }

    /// The Workshop items, lowest first: of two holding a file, the last
    /// one's wins (`LoadSteamMods`, journal 2026-11-05-override-precedence).
    pub fn workshop(&self) -> &[WorkshopFolder] {
        &self.workshop
    }

    /// The game folder's file at `relative` (lowercase) and each Workshop
    /// item's, the game folder's first, then the items' in load order.
    pub fn copies(&self, relative: &str) -> Vec<FileCopy<'_>> {
        let game = self.get(relative).map(|path| FileCopy {
            name: relative.to_string(),
            path,
            item: None,
        });
        let items = self.workshop.iter().filter_map(|item| {
            Some(FileCopy {
                name: format!("{}/{relative}", item.label()),
                path: item.files.get(relative)?,
                item: Some(item.id),
            })
        });
        game.into_iter().chain(items).collect()
    }

    /// Every file under `root`. A symbolic link or a Windows junction is
    /// followed to its folder or file, as the games open files through
    /// it. A linked folder that the path to it already passed through is
    /// not walked again, so a link back up the tree does not loop. A link
    /// to nothing is skipped.
    pub fn build(root: &Path) -> io::Result<DirIndex> {
        DirIndex::build_skipping(root, |_| false)
    }

    /// Every file of the mod folder `root`, as [`DirIndex::build`] walks
    /// it, without the paths that are not part of the mod
    /// ([`crate::not_part_of_mod`]).
    pub fn of_mod_folder(root: &Path) -> io::Result<DirIndex> {
        DirIndex::build_skipping(root, crate::not_part_of_mod)
    }

    /// The walk of [`DirIndex::build`]. It leaves out each file and folder
    /// whose relative path `skip` refuses. A folder's path ends with `/`.
    fn build_skipping(root: &Path, skip: fn(&str) -> bool) -> io::Result<DirIndex> {
        let mut index = DirIndex::default();
        // Each folder still to walk, with the root and the linked folders
        // (canonical) on the way to it.
        let mut pending = vec![(root.to_path_buf(), vec![std::fs::canonicalize(root)?])];
        while let Some((dir, through)) = pending.pop() {
            let mut entries = std::fs::read_dir(&dir)?.collect::<io::Result<Vec<_>>>()?;
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                let path = entry.path();
                let relative = path
                    .strip_prefix(root)
                    .expect("walked paths stay under the root");
                let key = normalize(&relative.to_string_lossy());
                let kind = entry.file_type()?;
                let is_dir = match kind.is_symlink() {
                    true => std::fs::metadata(&path).is_ok_and(|target| target.is_dir()),
                    false => kind.is_dir(),
                };
                let skipped = match is_dir {
                    true => skip(&format!("{key}/")),
                    false => skip(&key),
                };
                if skipped {
                    continue;
                }
                let (size, modified) = if kind.is_symlink() {
                    let Ok(target) = std::fs::metadata(&path) else {
                        continue;
                    };
                    if target.is_dir() {
                        let canonical = std::fs::canonicalize(&path)?;
                        if !through.contains(&canonical) {
                            let mut through = through.clone();
                            through.push(canonical);
                            pending.push((path, through));
                        }
                        continue;
                    }
                    (target.len(), modified_nanos(&target))
                } else if kind.is_dir() {
                    pending.push((path, through.clone()));
                    continue;
                } else {
                    // On Windows, `DirEntry::metadata` reads size and mtime
                    // from `FindNextFile` without an extra filesystem syscall.
                    match entry.metadata() {
                        Ok(meta) => (meta.len(), modified_nanos(&meta)),
                        Err(_) => (0, None),
                    }
                };
                match index.files.get(&key) {
                    Some(kept) => index.collisions.push(CaseCollision {
                        key,
                        kept: kept.path.clone(),
                        ignored: path,
                    }),
                    None => {
                        index.files.insert(
                            key,
                            IndexedFile {
                                path,
                                size,
                                modified,
                            },
                        );
                    }
                }
            }
        }
        Ok(index)
    }

    /// Looks up a relative path in any case, with `/` or `\` separators.
    pub fn get(&self, relative: &str) -> Option<&Path> {
        self.files
            .get(&normalize(relative))
            .map(|file| file.path.as_path())
    }

    /// Byte size of the file at `relative` (captured during `build`), if present.
    pub fn size(&self, relative: &str) -> Option<u64> {
        self.files.get(&normalize(relative)).map(|file| file.size)
    }

    /// Files directly inside `dir` (a relative path in any case), as
    /// (lowercased file name, real path), sorted by name.
    pub fn files_in(&self, dir: &str) -> Vec<(&str, &Path)> {
        let prefix = match normalize(dir) {
            dir if dir.is_empty() => String::new(),
            dir => format!("{dir}/"),
        };
        self.files
            .range(prefix.clone()..)
            .take_while(|(key, _)| key.starts_with(&prefix))
            .filter_map(|(key, file)| {
                let name = &key[prefix.len()..];
                (!name.contains('/')).then_some((name, file.path.as_path()))
            })
            .collect()
    }

    /// Every file as (lowercased relative path, real path), sorted.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Path)> {
        self.files
            .iter()
            .map(|(key, file)| (key.as_str(), file.path.as_path()))
    }

    /// Every file as (lowercased relative path, real path, byte size), sorted.
    pub fn iter_with_size(&self) -> impl Iterator<Item = (&str, &Path, u64)> {
        self.files
            .iter()
            .map(|(key, file)| (key.as_str(), file.path.as_path(), file.size))
    }

    /// Every file as (lowercased relative path, real path, byte size, modified
    /// nanos since `UNIX_EPOCH`), sorted.
    pub fn iter_with_meta(&self) -> impl Iterator<Item = (&str, &Path, u64, Option<u128>)> {
        self.files
            .iter()
            .map(|(key, file)| (key.as_str(), file.path.as_path(), file.size, file.modified))
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn collisions(&self) -> &[CaseCollision] {
        &self.collisions
    }
}

fn normalize(relative: &str) -> String {
    fmt_ja::game_path(relative).trim_matches('/').to_string()
}
