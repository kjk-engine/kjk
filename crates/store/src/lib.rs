//! The store (`docs/IMPORT.md`, part 2): one folder per machine, outside
//! every repository, where the importer's products and other derived files
//! live, shared by every worktree, every branch and every process.
//!
//! - **Where:** `KJK_STORE`, else the user's cache folder
//!   (`~/Library/Caches/kjk`, `$XDG_CACHE_HOME/kjk` or
//!   `~/.cache/kjk`, `%LOCALAPPDATA%\kjk`).
//! - **What:** files by kind (a path such as `import/k1/items`) and key.
//!   A key is the hash of everything that made the file (`Key::of`: the
//!   maker's format word and its inputs), so two branches with different
//!   makers never write the same key, and a key found is always the bytes a
//!   key made would be.
//! - **How:** a file is written to a temporary name beside it and renamed
//!   into place, so a reader never sees half of one and two processes
//!   making the same key both end with the same file.
//! - **Use:** reading a file marks it used (its modified time), so
//!   `gc` can remove what nothing used for a while.
//! - **Formats:** a kind whose maker's format changes names it
//!   (`bake/k1/area-v3`), so `gc` drops the older ones whole once a newer
//!   one is there.
//! - **Cap:** a kind keyed by data that keeps changing (a bake per rulebook
//!   edition) is held to a size with `cap`, the least recently used going.
//! - **Kept:** the folders of `KEPT` hold what the player installed (the
//!   lighting download, `LIGHTING`). `gc` never removes anything in them.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// The folder of the installed lighting downloads (`kjk lighting install`).
pub const LIGHTING: &str = "lighting";
/// The folder of co-op synced `.kjkmod` archives (`KJK_STORE/synced-mods/`).
pub const SYNCED_MODS: &str = "synced-mods";

/// Default LRU disk cap for `synced-mods/` (`1 GiB`) enforced after sync commits.
pub const DEFAULT_SYNCED_MODS_CAP: u64 = 1024 * 1024 * 1024;

/// The folders under the root that hold what the player installed rather
/// than what kjk made. `gc` and `superseded` leave everything in them alone,
/// however long it goes unused.
pub const KEPT: &[&str] = &[LIGHTING, SYNCED_MODS];

/// A file's key: the hex BLAKE3 of what made it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(String);

/// A number that stands for the content of the store's file `path`, from its
/// key. `None` for a path that no key names. The modified time of a stored
/// file changes each time it is read (`mark_used`), so a cache that tells
/// changed files by their times takes this number for a stored one.
/// Otherwise it would miss at every start.
pub fn content_number(path: &Path) -> Option<u128> {
    let key = path.file_name()?.to_str()?;
    let folder = path.parent()?.file_name()?.to_str()?;
    let keyed = key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
    (keyed && folder == key.get(..2)?)
        .then(|| u128::from_str_radix(key.get(..32)?, 16).ok())
        .flatten()
}

impl Key {
    /// The key of the file `format` (the maker's name and version, bumped
    /// when its output changes) makes from `inputs`.
    pub fn of(format: &str, inputs: &[&[u8]]) -> Key {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&(format.len() as u64).to_le_bytes());
        hasher.update(format.as_bytes());
        for input in inputs {
            hasher.update(&(input.len() as u64).to_le_bytes());
            hasher.update(input);
        }
        Key(hasher.finalize().to_hex().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The store at a root folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    root: PathBuf,
}

/// What one kind of file takes: how many, how many bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub files: u64,
    pub bytes: u64,
}

/// One of our folders under the project's name before 2026-10-28
/// (`kotor-jk`) is moved to `folder`, its name now, the first time it is
/// looked for, so settings, saves and the store stay where they were.
pub fn carry_old_name(folder: &Path) {
    let (Some(parent), Some("kjk")) =
        (folder.parent(), folder.file_name().and_then(|n| n.to_str()))
    else {
        return;
    };
    let old = parent.join("kotor-jk");
    if !folder.exists() && old.is_dir() {
        let _ = fs::rename(&old, folder);
    }
}

/// kjk's folder for its settings and saves, as `var` (the environment)
/// gives it: `KJK_HOME` when it is set. Otherwise the platform's own
/// place: `Application Support` on macOS, `%APPDATA%` on Windows, else the
/// XDG config folder. A folder under the old name is carried over to that
/// place. When that place has a `moved-to.txt` whose first line names an
/// existing folder, that folder is kjk's folder instead. `None` without a
/// home to tell it by.
pub fn kjk_folder(var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let set = |name: &str| {
        var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(home) = set("KJK_HOME") {
        return Some(home);
    }
    let base = if cfg!(target_os = "macos") {
        set("HOME").map(|home| home.join("Library").join("Application Support"))
    } else if cfg!(windows) {
        set("APPDATA")
    } else {
        set("XDG_CONFIG_HOME").or_else(|| set("HOME").map(|home| home.join(".config")))
    };
    let default = base
        .map(|base| base.join("kjk"))
        .inspect(|folder| carry_old_name(folder))?;
    Some(moved_to(&default).unwrap_or(default))
}

/// The file in kjk's default folder that names the folder it was moved to.
pub const MOVED_TO: &str = "moved-to.txt";

/// The existing folder that the first line of `MOVED_TO` in `default`
/// names.
fn moved_to(default: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(default.join(MOVED_TO)).ok()?;
    let first = text.lines().next()?.trim();
    let folder = PathBuf::from(first);
    (!first.is_empty() && folder.is_dir()).then_some(folder)
}

impl Store {
    /// The machine's store: `KJK_STORE`, else the user's cache folder.
    /// `None` when neither can be told (no home folder).
    pub fn open() -> Option<Store> {
        Store::root_from(|name| std::env::var(name).ok())
            .inspect(|root| carry_old_name(root))
            .map(Store::at)
    }

    /// The store's root as `var` (the environment) gives it.
    pub fn root_from(var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
        let set = |name: &str| {
            var(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        if let Some(root) = set("KJK_STORE") {
            return Some(root);
        }
        let base = if cfg!(target_os = "macos") {
            set("HOME").map(|home| home.join("Library/Caches"))
        } else if cfg!(windows) {
            set("LOCALAPPDATA")
        } else {
            set("XDG_CACHE_HOME").or_else(|| set("HOME").map(|home| home.join(".cache")))
        };
        base.map(|base| base.join("kjk"))
    }

    /// The store at `root` (made when first written to).
    pub fn at(root: impl Into<PathBuf>) -> Store {
        Store { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where `kind`'s file `key` is (it may not exist).
    pub fn path(&self, kind: &str, key: &Key) -> PathBuf {
        self.root.join(kind).join(&key.0[..2]).join(&key.0)
    }

    /// The bytes of `kind`'s file `key`, if it is there (marked used).
    pub fn get(&self, kind: &str, key: &Key) -> Option<Vec<u8>> {
        let path = self.path(kind, key);
        let bytes = fs::read(&path).ok()?;
        mark_used(&path);
        Some(bytes)
    }

    /// The path of `kind`'s file `key`, if it is there (marked used). For a
    /// file that its reader opens by path.
    pub fn find(&self, kind: &str, key: &Key) -> Option<PathBuf> {
        let path = self.path(kind, key);
        path.is_file().then(|| {
            mark_used(&path);
            path
        })
    }

    /// Puts `bytes` as `kind`'s file `key`, atomically; its path.
    ///
    /// Refuses writes from cancelled or tainted `TaskBudget` tasks so partial
    /// outputs can never corrupt the persistent on-disk store.
    pub fn put(&self, kind: &str, key: &Key, bytes: &[u8]) -> io::Result<PathBuf> {
        if rules::task_budget::is_tainted_or_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "refusing to persist tainted/cancelled task output to store",
            ));
        }
        let path = self.path(kind, key);
        write_atomically(&path, bytes)?;
        Ok(path)
    }

    /// Removes `kind`'s file `key` if it exists.
    pub fn remove(&self, kind: &str, key: &Key) -> io::Result<()> {
        let path = self.path(kind, key);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// `kind`'s file `key`: the one there, else what `make` makes, put.
    /// A store that cannot be written still answers with what `make` made.
    pub fn get_or_make<E>(
        &self,
        kind: &str,
        key: &Key,
        make: impl FnOnce() -> Result<Vec<u8>, E>,
    ) -> Result<Vec<u8>, E> {
        if let Some(bytes) = self.get(kind, key) {
            return Ok(bytes);
        }
        let bytes = make()?;
        let _ = self.put(kind, key, &bytes);
        Ok(bytes)
    }

    /// `kind`'s file `key`, validated by `validate`. If the cached file fails
    /// `validate`, `on_corrupt` receives its path and error, the corrupt file
    /// is removed, `make` rebuilds it, and the validated output is stored back.
    /// Returns `(made, value)`.
    pub fn get_or_make_valid<T, E>(
        &self,
        kind: &str,
        key: &Key,
        mut validate: impl FnMut(&[u8]) -> Result<T, E>,
        on_corrupt: impl FnOnce(&Path, &E),
        make: impl FnOnce() -> Result<Vec<u8>, E>,
    ) -> Result<(bool, T), E> {
        if let Some(bytes) = self.get(kind, key) {
            match validate(&bytes) {
                Ok(value) => return Ok((false, value)),
                Err(err) => {
                    on_corrupt(&self.path(kind, key), &err);
                    let _ = self.remove(kind, key);
                }
            }
        }
        let bytes = make()?;
        let value = validate(&bytes)?;
        let _ = self.put(kind, key, &bytes);
        Ok((true, value))
    }

    /// A file of `kind` named `name` (not content-addressed: an index the
    /// maker keeps up to date itself, such as the install fingerprints).
    pub fn named(&self, kind: &str, name: &str) -> PathBuf {
        self.root.join(kind).join(name)
    }

    /// What each kind takes, by kind (the folder above each file's key
    /// folder, relative to the root), in order.
    pub fn usage(&self) -> io::Result<Vec<(String, Usage)>> {
        let mut usage: std::collections::BTreeMap<String, Usage> = Default::default();
        for (path, meta) in files(&self.root)? {
            let kind = path
                .strip_prefix(&self.root)
                .ok()
                .and_then(|relative| relative.parent())
                .map(|parent| {
                    // A content-addressed file sits in `<kind>/<xx>/<key>`.
                    let keyed = path.file_name().is_some_and(|n| n.len() == 64)
                        && parent.file_name().is_some_and(|n| n.len() == 2);
                    let kind = if keyed { parent.parent() } else { Some(parent) };
                    kind.map_or_else(String::new, |kind| kind.display().to_string())
                })
                .unwrap_or_else(String::new);
            usage.entry(kind).or_default().add(&meta);
        }
        Ok(usage.into_iter().collect())
    }

    /// Removes every kind a newer format supersedes (`superseded`), then
    /// every file not used for `unused` (by its modified time), or only
    /// counts them with `dry_run`; what it removed (or would). Nothing in
    /// the `KEPT` folders is removed.
    pub fn gc(&self, unused: Duration, dry_run: bool) -> io::Result<Collected> {
        let mut collected = Collected {
            folders: self.superseded()?,
            ..Collected::default()
        };
        for folder in &collected.folders {
            // File by file, so what is counted is what went.
            for (path, meta) in files(folder)? {
                if dry_run || fs::remove_file(&path).is_ok() {
                    collected.superseded.add(&meta);
                }
            }
            if !dry_run {
                let _ = fs::remove_dir_all(folder);
            }
        }
        let abandoned = (unfinished(&self.root)?.into_iter())
            .filter(|(path, _)| !self.kept(path))
            .collect();
        let removed = remove_unfinished(abandoned, dry_run);
        collected.unused.files += removed.files;
        collected.unused.bytes += removed.bytes;
        for (path, meta) in files(&self.root)? {
            let is_orphaned_sync_tmp = path.starts_with(self.root.join(SYNCED_MODS))
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains(".kjkmod.tmp."));
            if (!is_orphaned_sync_tmp && self.kept(&path))
                || collected
                    .folders
                    .iter()
                    .any(|folder| path.starts_with(folder))
                || !is_older(&meta, unused)
            {
                continue;
            }
            if dry_run || fs::remove_file(&path).is_ok() {
                collected.unused.add(&meta);
            }
        }
        Ok(collected)
    }

    /// Removes orphaned `*.kjkmod.tmp.*` files and applies LRU eviction to
    /// `SYNCED_MODS` so total synced archive storage stays at or below `bytes`.
    pub fn cap_synced_mods(&self, bytes: u64) -> io::Result<Usage> {
        let dir = self.root.join(SYNCED_MODS);
        let mut removed = Usage::default();
        for (path, meta) in files(&dir)? {
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains(".kjkmod.tmp."))
                && fs::remove_file(&path).is_ok()
            {
                removed.add(&meta);
            }
        }
        let evicted = self.cap(SYNCED_MODS, bytes)?;
        removed.files += evicted.files;
        removed.bytes += evicted.bytes;
        Ok(removed)
    }

    /// Removes `kind`'s least recently used files (by modified time) until
    /// it takes at most `bytes`, keeping the most recent one whatever its
    /// size; what it removed. Bakes keyed by data no longer current go
    /// first, and those still used stay warm.
    pub fn cap(&self, kind: &str, bytes: u64) -> io::Result<Usage> {
        self.cap_unused(kind, bytes, Duration::ZERO)
    }

    /// Does what `cap` does, but keeps every file that was used within
    /// `in_use`, so `kind` can take more than `bytes`. It is for files that a
    /// program can have open for a long time. It also removes the files that
    /// a stopped program did not finish.
    pub fn cap_unused(&self, kind: &str, bytes: u64, in_use: Duration) -> io::Result<Usage> {
        let folder = self.root.join(kind);
        let _ = remove_unfinished(unfinished(&folder)?, false);
        let mut found = files(&folder)?;
        found.sort_by_key(|(path, meta)| (meta.modified().ok(), path.clone()));
        let mut total: u64 = found.iter().map(|(_, meta)| meta.len()).sum();
        let mut removed = Usage::default();
        for (path, meta) in found.iter().take(found.len().saturating_sub(1)) {
            if total <= bytes || !is_older(meta, in_use) {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total -= meta.len();
                removed.add(meta);
            }
        }
        Ok(removed)
    }

    /// Whether `path` lies in one of the `KEPT` folders.
    fn kept(&self, path: &Path) -> bool {
        KEPT.iter()
            .any(|kept| path.starts_with(self.root.join(kept)))
    }

    /// The kind folders a newer format of theirs supersedes: `<name>-v<N>`
    /// beside a `<name>-v<M>` with M greater, and a plain `<name>` (kept
    /// before kinds named their format) beside any `<name>-v<M>`. The `KEPT`
    /// folders are not looked into. A store
    /// a newer build wrote loses nothing to an older one's gc: only lower
    /// versions than the highest there go. Only kind folders count (their
    /// folders all key folders, `<xx>`), so a root shared with other
    /// programs' folders loses none of theirs.
    pub fn superseded(&self) -> io::Result<Vec<PathBuf>> {
        let mut found = Vec::new();
        let mut folders = vec![self.root.clone()];
        while let Some(folder) = folders.pop() {
            if self.kept(&folder) {
                continue;
            }
            let entries = match fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let mut children = Vec::new();
            for entry in entries {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    children.push((is_kind(&entry.path())?, name));
                }
            }
            let mut newest: std::collections::BTreeMap<&str, u32> = Default::default();
            for (name, version) in children
                .iter()
                .filter(|(kind, _)| *kind)
                .filter_map(|(_, child)| versioned(child))
            {
                let highest = newest.entry(name).or_default();
                *highest = (*highest).max(version);
            }
            for (kind, child) in &children {
                let old = *kind
                    && match versioned(child) {
                        Some((name, version)) => version < newest[name],
                        None => newest.contains_key(child.as_str()),
                    };
                let path = folder.join(child);
                if old {
                    found.push(path);
                } else {
                    folders.push(path);
                }
            }
        }
        found.sort();
        Ok(found)
    }
}

/// What a gc removed (or would): the kind folders a newer format
/// superseded and their files, and files no run used for a while.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Collected {
    pub folders: Vec<PathBuf>,
    pub superseded: Usage,
    pub unused: Usage,
}

impl Usage {
    fn add(&mut self, meta: &fs::Metadata) {
        self.files += 1;
        self.bytes += meta.len();
    }
}

/// Whether `folder` holds keyed files only: its entries all key folders
/// (two hex digits), and at least one.
fn is_kind(folder: &Path) -> io::Result<bool> {
    let mut any = false;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let keyed = name.len() == 2
            && name
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_hexdigit());
        if !keyed || !entry.file_type()?.is_dir() {
            return Ok(false);
        }
        any = true;
    }
    Ok(any)
}

/// A kind folder's name and format version: `area-v3` is `("area", 3)`.
fn versioned(folder: &str) -> Option<(&str, u32)> {
    let (name, version) = folder.rsplit_once("-v")?;
    if name.is_empty() || !version.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((name, version.parse().ok()?))
}

/// Every file under `root` (none when it does not exist yet), skipping
/// temporary ones being written.
fn files(root: &Path) -> io::Result<Vec<(PathBuf, fs::Metadata)>> {
    files_that(root, |path| !is_temporary(path))
}

/// The temporary files under `root` that no program writes any more, because
/// they are older than any write takes.
fn unfinished(root: &Path) -> io::Result<Vec<(PathBuf, fs::Metadata)>> {
    const LONGEST_WRITE: Duration = Duration::from_secs(60 * 60);
    let mut found = files_that(root, is_temporary)?;
    found.retain(|(_, meta)| is_older(meta, LONGEST_WRITE));
    Ok(found)
}

/// Removes `found`, or only counts it with `dry_run`.
fn remove_unfinished(found: Vec<(PathBuf, fs::Metadata)>, dry_run: bool) -> Usage {
    let mut removed = Usage::default();
    for (path, meta) in found {
        if dry_run || fs::remove_file(&path).is_ok() {
            removed.add(&meta);
        }
    }
    removed
}

/// Whether a file was last changed or used at least `age` ago.
fn is_older(meta: &fs::Metadata, age: Duration) -> bool {
    let since = |used| SystemTime::now().duration_since(used).ok();
    (meta.modified().ok().and_then(since)).unwrap_or(Duration::ZERO) >= age
}

/// Every file under `root` for which `wanted` is true.
fn files_that(
    root: &Path,
    wanted: impl Fn(&Path) -> bool,
) -> io::Result<Vec<(PathBuf, fs::Metadata)>> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            let meta = entry.metadata()?;
            let path = entry.path();
            if meta.is_dir() {
                folders.push(path);
            } else if wanted(&path) {
                found.push((path, meta));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found)
}

const TEMPORARY: &str = ".kjk-tmp";

fn is_temporary(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == &TEMPORARY[1..])
}

/// Writes `bytes` to `path` through a temporary file beside it renamed into
/// place: readers see the old file or the whole new one.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomically_with(path, |file| file.write_all(bytes))
}

/// Does what `write_atomically` does with the bytes that `write` writes. When
/// `write` fails, such as on a full disk, no file is left.
pub fn write_atomically_with(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let temporary = path.with_file_name(format!(
        "{name}.{}-{}{TEMPORARY}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    // Flush file data to disk and close the handle before renaming into place,
    // so an unclean shutdown cannot leave a zero-filled file at `path`.
    fs::File::create(&temporary)
        .and_then(|mut file| {
            write(&mut file)?;
            file.sync_data()
        })
        .and_then(|()| fs::rename(&temporary, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })
}

/// Moves a file that cannot be read out of the way, so that a start can go
/// on without it and the player still has it. The file is renamed to
/// `<name>.bad` beside it, or `<name>.bad-2`, `<name>.bad-3` and so on when
/// that name is taken. The result is the new path.
pub fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let mut aside = path.with_file_name(format!("{name}.bad"));
    for n in 2.. {
        if !aside.exists() {
            break;
        }
        aside = path.with_file_name(format!("{name}.bad-{n}"));
    }
    fs::rename(path, &aside)?;
    Ok(aside)
}

/// Marks `path` used now (its modified time), for `gc`; failing is fine.
fn mark_used(path: &Path) {
    if let Ok(file) = fs::File::options().append(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_file_keeps_its_number_when_it_is_read() {
        let root = std::env::temp_dir().join(format!("kjk-content-number-{}", std::process::id()));
        let store = Store::at(&root);
        let (one, two) = (Key::of("test-v1", &[b"one"]), Key::of("test-v1", &[b"two"]));
        let path = store.put("test-v1", &one, b"bytes").unwrap();
        let old = SystemTime::now() - Duration::from_secs(60);
        let file = fs::File::options().append(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
        let number = content_number(&path).expect("a stored file has a number");
        store.get("test-v1", &one).unwrap();
        assert_ne!(fs::metadata(&path).unwrap().modified().unwrap(), old);
        assert_eq!(content_number(&path), Some(number));
        assert_ne!(content_number(&store.path("test-v1", &two)), Some(number));
        assert_eq!(content_number(&root.join("mod/rooms/m14aa_01f.glb")), None);
        let _ = fs::remove_dir_all(&root);
    }
}
