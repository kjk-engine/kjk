//! The mod library (plan section 5.1, part 1). Each mod the player adds is
//! kept once under `<kjk>/mods/library/<id>/<version>/`. A `.kjkmod` stays
//! one archive, and a folder or an archive is unpacked once into `files/`.
//! Two adds of the same content use one entry, found by the digest of
//! every file.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::import::{Budget, Inspection, Limits, ModKind, PatchOption, walk};
use crate::mcp::call_hint;
use crate::{Error, ErrorCode, Paths, Result, fsio, own};

/// One mod in the library (`entry.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub version: String,
    /// The mod's name, which is third-party text.
    pub name: String,
    /// `mod_folder`, `tsl_patch` or `kjkmod`, as the profile layer kind.
    pub layer_kind: String,
    /// The game key (`k1`, `tsl`), when kjk could tell.
    pub game: Option<String>,
    /// The BLAKE3 digest of every file, as hex.
    pub digest: String,
    pub files: u64,
    pub bytes: u64,
    /// The name of the archive or folder the mod came from.
    pub source: String,
    /// When the mod was added, in seconds since the Unix epoch.
    pub added: u64,
    /// The install options of a TSLPatcher mod.
    #[serde(default)]
    pub options: Vec<LibraryOption>,
}

/// An install option of a library mod.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryOption {
    pub name: String,
    pub description: Option<String>,
}

impl From<&PatchOption> for LibraryOption {
    fn from(option: &PatchOption) -> LibraryOption {
        LibraryOption {
            name: option.name.clone(),
            description: option.description.clone(),
        }
    }
}

impl Entry {
    /// The entry's folder, `<library>/<id>/<version>`.
    pub fn dir(&self, paths: &Paths) -> PathBuf {
        self.dir_in(&paths.library())
    }

    /// The entry's folder in the library folder `library`. A caller that
    /// looks at many entries reads the library folder once.
    pub fn dir_in(&self, library: &Path) -> PathBuf {
        library.join(&self.id).join(&self.version)
    }

    /// The folder or archive that a profile layer points at.
    pub fn content(&self, paths: &Paths) -> PathBuf {
        match self.layer_kind.as_str() {
            "kjkmod" => self.dir(paths).join(format!("{}.kjkmod", self.id)),
            _ => self.dir(paths).join("files"),
        }
    }

    /// The `<id>@<version>` name of the entry.
    pub fn key(&self) -> String {
        format!("{}@{}", self.id, self.version)
    }
}

/// Every entry of the library, sorted by ID and version.
pub fn entries(paths: &Paths) -> Result<Vec<Entry>> {
    let mut out = Vec::new();
    let Ok(ids) = fs::read_dir(paths.library()) else {
        return Ok(out);
    };
    for id in ids.flatten() {
        // `.staging` and the mark of an unfinished move are no mods.
        if id.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(versions) = fs::read_dir(id.path()) else {
            continue;
        };
        for version in versions.flatten() {
            let file = version.path().join("entry.json");
            if let Some(entry) =
                fsio::read_json::<Entry>(&file).map_err(|error| Error::io(file.display(), error))?
            {
                out.push(entry);
            }
        }
    }
    out.sort_by(|a, b| (&a.id, &a.version).cmp(&(&b.id, &b.version)));
    Ok(out)
}

/// The BLAKE3 digest of every file under `root` (or of the file `root`), by
/// relative path in lower case and content. The files are taken in the
/// order of their lower-case paths, so the digest is the same on a system
/// that sorts names with case and on one that does not.
pub fn digest_of(root: &Path) -> Result<String> {
    let files = if root.is_file() {
        vec![(String::new(), root.to_path_buf())]
    } else {
        walk(root).map_err(|error| Error::io(root.display(), error))?
    };
    let mut files: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|(rel, path)| (rel.to_ascii_lowercase(), path))
        .filter(|(rel, _)| !rel.rsplit('/').next().is_some_and(vfs::system_file))
        .collect();
    files.sort();
    let mut hasher = blake3::Hasher::new();
    for (rel, path) in files {
        let bytes =
            vfs::profile::blake3_file(&path).map_err(|error| Error::io(path.display(), error))?;
        hasher.update(&(rel.len() as u64).to_le_bytes());
        hasher.update(rel.as_bytes());
        hasher.update(&bytes);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// An inspected mod whose files wait in a staging folder under
/// `<kjk>/mods/.staging` until [`commit`] moves them into the library. kjk
/// prepares a mod before it takes the lock, because copying can take
/// minutes. A `Prepared` that is dropped without a commit removes its
/// staging folder, so a refused request or a dry run leaves the library as
/// it was.
pub struct Prepared {
    pub found: Inspection,
    /// The BLAKE3 digest of every file of the mod.
    pub digest: String,
    /// The staging folder, or `None` when the library already had the same
    /// content when kjk prepared the mod.
    staged: Option<PathBuf>,
}

impl Prepared {
    /// Where the files of `entry` wait until [`commit`] moves them. For a
    /// packed mod it is the staged archive, and for any other mod the
    /// staged folder of its files.
    pub fn staged_content(&self, entry: &Entry) -> Option<PathBuf> {
        let staged = self.staged.as_ref()?;
        Some(match entry.layer_kind.as_str() {
            "kjkmod" => staged.join(PACKED_FILE),
            _ => staged.join("files"),
        })
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if let Some(staged) = &self.staged {
            let _ = fs::remove_dir_all(staged);
        }
    }
}

/// Copies the mod that `found` inspected into a staging folder, checking
/// `limits` while it copies. Files that kjk unpacked are moved instead of
/// copied. Nothing is copied when the library already has the same content.
pub fn prepare(paths: &Paths, found: Inspection, limits: Limits) -> Result<Prepared> {
    let digest = digest_of(&found.root)?;
    if entries(paths)?.iter().any(|entry| entry.digest == digest) {
        return Ok(Prepared {
            found,
            digest,
            staged: None,
        });
    }
    let staged = paths.staging().join(fsio::unique_name("add-"));
    let prepared = Prepared {
        found,
        digest,
        staged: Some(staged.clone()),
    };
    fs::create_dir_all(&staged).map_err(|error| Error::io(staged.display(), error))?;
    let found = &prepared.found;
    match found.kind {
        ModKind::Packed => fs::copy(&found.root, staged.join(PACKED_FILE))
            .map(drop)
            .map_err(|error| Error::io(found.root.display(), error))?,
        // A kjk mod can have files that are not part of it, so kjk takes its
        // files one by one.
        ModKind::TslPatch | ModKind::PlainFiles
            if found.is_staged() && fsio::rename(&found.root, &staged.join("files")).is_ok() => {}
        _ => copy_tree(found, &staged.join("files"), limits)?,
    }
    Ok(prepared)
}

/// The name of a packed mod's archive in its staging folder. [`commit`]
/// renames it after the mod's ID.
const PACKED_FILE: &str = "mod.kjkmod";

/// The library entry for `prepared`: the entry that already has the same
/// content, and `true`, or a new entry and `false`. A new entry gets a
/// version that no other entry of the mod has. `pending` lists the entries
/// that the same request adds before this one. kjk calls this under the
/// lock.
pub fn place(paths: &Paths, prepared: &Prepared, pending: &[Entry]) -> Result<(Entry, bool)> {
    let existing = entries(paths)?;
    let all = || existing.iter().chain(pending);
    if let Some(entry) = all().find(|entry| entry.digest == prepared.digest) {
        return Ok((entry.clone(), true));
    }
    if prepared.staged.is_none() {
        return Err(Error::new(
            ErrorCode::Io,
            "another program deleted the mod from the library while kjk added it",
        )
        .hint("add the mod again"));
    }
    let found = &prepared.found;
    let digest = &prepared.digest;
    let base = crate::slug::slug(found.version.as_deref().unwrap_or(&digest[..8]), "1");
    let taken = |version: &str| all().any(|entry| entry.id == found.id && entry.version == version);
    let mut version = base.clone();
    let mut digits = 8;
    while taken(&version) {
        if digits > digest.len() {
            return Err(Error::bad(own!(
                "the library already has every version name kjk can make for {}",
                found.id
            )));
        }
        version = crate::slug::with_suffix(&base, &digest[..digits]);
        digits += 8;
    }
    let entry = Entry {
        id: found.id.clone(),
        version,
        name: found.name.clone(),
        layer_kind: found.kind.layer_kind().as_str().to_string(),
        game: found.game.map(|game| game.key().to_string()),
        digest: digest.clone(),
        files: found.files,
        bytes: found.bytes,
        source: found
            .source
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        added: fsio::now(),
        options: found.options.iter().map(LibraryOption::from).collect(),
    };
    Ok((entry, false))
}

/// Moves `prepared` into the library as `entry`, which [`place`] made. kjk
/// calls this under the lock, after every check of the request passed.
pub fn commit(paths: &Paths, mut prepared: Prepared, entry: &Entry) -> Result<()> {
    let staged = prepared
        .staged
        .take()
        .ok_or_else(|| Error::bad("the mod has no staged files"))?;
    let moved = (|| {
        if entry.layer_kind == "kjkmod" {
            fsio::rename(
                &staged.join(PACKED_FILE),
                &staged.join(format!("{}.kjkmod", entry.id)),
            )?;
        }
        fsio::write_json(&staged.join("entry.json"), entry)?;
        let dir = entry.dir(paths);
        // A folder without `entry.json` is left from a move that failed
        // half way. No entry uses it.
        if dir.is_dir() && !dir.join("entry.json").is_file() {
            fs::remove_dir_all(&dir)?;
        }
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        fsio::rename(&staged, &dir)
    })();
    if moved.is_err() {
        let _ = fs::remove_dir_all(&staged);
    }
    moved.map_err(|error| Error::io(entry.dir(paths).display(), error))
}

/// Copies every file of the mod `found` into `to`, checking `limits` while it
/// copies. It follows links to files and never links to folders ([`walk`]). A
/// file that kjk unpacked itself is moved, because it passed `limits` then.
fn copy_tree(found: &Inspection, to: &Path, limits: Limits) -> Result<()> {
    let from = &found.root;
    let mut budget = Budget::new(limits);
    fs::create_dir_all(to).map_err(|error| Error::io(to.display(), error))?;
    for (rel, path) in walk(from).map_err(|error| Error::io(from.display(), error))? {
        let target = budget.place(to, &rel, false, false)?;
        let folder = target.parent().map_or(Ok(()), fs::create_dir_all);
        if found.is_staged() && folder.is_ok() && fsio::rename(&path, &target).is_ok() {
            continue;
        }
        let mut file = fs::File::open(&path).map_err(|error| Error::io(path.display(), error))?;
        budget.write(&target, &mut file)?;
    }
    Ok(())
}

/// Deletes the entry `key` (`<id>@<version>`, or `<id>` when it has one
/// version) from disk.
pub fn delete(paths: &Paths, key: &str) -> Result<Entry> {
    let entry = find(paths, key)?;
    let dir = entry.dir(paths);
    fs::remove_dir_all(&dir).map_err(|error| Error::io(dir.display(), error))?;
    let parent = paths.library().join(&entry.id);
    let _ = fs::remove_dir(parent);
    Ok(entry)
}

/// The entry named `key`: `<id>@<version>`, or `<id>` when the library has
/// one version of it.
pub fn find(paths: &Paths, key: &str) -> Result<Entry> {
    let (id, version) = key
        .split_once('@')
        .map_or((key, None), |(id, v)| (id, Some(v)));
    let mut matches: Vec<Entry> = entries(paths)?
        .into_iter()
        .filter(|entry| entry.id == id && version.is_none_or(|v| v == entry.version))
        .collect();
    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => Err(Error::new(
            ErrorCode::ModNotFound,
            own!("The library has no mod named \"{key}\"."),
        )
        .hints("kjk mod library", call_hint("library", &[]))),
        _ => Err(
            Error::bad(own!("The library has several versions of \"{key}\"."))
                .hint(own!("name one as {id}@<version>")),
        ),
    }
}
