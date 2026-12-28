//! Unified [`ModSource`] abstraction over unpacked mod folders and direct
//! zero-extraction `KJKM` v1 `.kjkmod` archives (PR 4.4).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use level_data::every;
use vfs::kjkm::MAX_ENTRY_UNCOMPRESSED;
pub use vfs::kjkm::{
    Compression, KjkmArchive, KjkmEntry, KjkmError, Sig1Trailer, compute_mod_digest,
    sig1_signing_message, validate_kjkm_path,
};

use crate::manifest::{ModManifest, read_mod_file_bounded};

/// Where a mounted mod's files live: either a loose folder on disk or an
/// already-validated `KJKM` v1 archive mounted directly with 0 disk writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModSource {
    Dir(PathBuf),
    Archive(Arc<KjkmArchive>),
}

impl ModSource {
    /// Opens a mod source from either a directory or a `.kjkmod` file.
    pub fn open(path: &Path) -> Result<Self, String> {
        if path.is_dir() {
            Ok(ModSource::Dir(path.to_path_buf()))
        } else if path.is_file() {
            let archive = KjkmArchive::open(path).map_err(|err| err.to_string())?;
            Ok(ModSource::Archive(Arc::new(archive)))
        } else {
            Err(format!("mod source not found: {}", path.display()))
        }
    }

    /// Reads and validates `mod.toml` from this source.
    pub fn manifest(&self) -> Result<ModManifest, String> {
        let raw = self.read_file("mod.toml", 1024 * 1024)?;
        let src = String::from_utf8(raw).map_err(|_| "mod.toml is not valid UTF-8".to_string())?;
        ModManifest::with_lines(&src)
    }

    /// Reads a relative file inside this mod source enforcing `max_bytes`.
    pub fn read_file(&self, rel_path: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
        match self {
            ModSource::Dir(root) => {
                read_mod_file_bounded(root, rel_path, max_bytes).map_err(|err| err.to_string())
            }
            ModSource::Archive(archive) => archive
                .read_entry_bounded(rel_path, max_bytes)
                .map_err(|err| err.to_string()),
        }
    }

    /// Reads a UTF-8 text file inside this mod source.
    pub fn read_to_string(&self, rel_path: &str, max_bytes: u64) -> Result<String, String> {
        let bytes = self.read_file(rel_path, max_bytes)?;
        String::from_utf8(bytes).map_err(|_| format!("mod file {rel_path:?} is not valid UTF-8"))
    }

    /// Lists all files under `subdir/` matching `ext` (e.g. `"rules"`, `"toml"`),
    /// returning canonical relative paths in deterministic sorted order.
    pub fn list_subdir(&self, subdir: &str, ext: &str) -> Result<Vec<String>, String> {
        match self {
            ModSource::Archive(archive) => {
                let prefix = format!("{}/", subdir.trim_matches('/').to_ascii_lowercase());
                Ok(archive
                    .list_prefix(&prefix, ext)
                    .into_iter()
                    .map(str::to_string)
                    .collect())
            }
            ModSource::Dir(root) => {
                let dir = root.join(subdir);
                if !dir.is_dir() {
                    return Ok(Vec::new());
                }
                let mut out = Vec::new();
                let mut walk = Walk::default();
                walk.collect(root, &dir, ext, &mut out)?;
                out.sort();
                Ok(out)
            }
        }
    }

    /// The path inside the mod of every file under `subdir/` whose name
    /// ends with `suffix` (compared without case), in path order. With
    /// `nested` false, only the files directly inside `subdir/` count.
    pub fn names(&self, subdir: &str, suffix: &str, nested: bool) -> Result<Vec<String>, String> {
        let prefix = format!("{}/", subdir.trim_matches('/'));
        let suffix = suffix.to_ascii_lowercase();
        let mut names = self.list_subdir(subdir, "")?;
        names.retain(|rel| {
            rel.get(prefix.len()..).is_some_and(|rest| {
                rest.to_ascii_lowercase().ends_with(&suffix) && (nested || !rest.contains('/'))
            })
        });
        Ok(names)
    }

    /// The text of every file that [`Self::names`] lists, with its path
    /// inside the mod, in path order.
    pub fn texts(
        &self,
        subdir: &str,
        suffix: &str,
        nested: bool,
    ) -> Result<Vec<(String, String)>, String> {
        self.parsed(subdir, suffix, nested, |rel, text| {
            Ok((rel.to_string(), text.to_string()))
        })
    }

    /// What `parse` makes of the path inside the mod and the text of every
    /// file that [`Self::names`] lists, in path order. Each file is read with
    /// the packed mod's limit for one entry. The error names every file that
    /// cannot be read or parsed.
    pub fn parsed<T>(
        &self,
        subdir: &str,
        suffix: &str,
        nested: bool,
        mut parse: impl FnMut(&str, &str) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        let names = self.names(subdir, suffix, nested)?;
        every(names.iter().map(|rel| {
            let text = (self.read_to_string(rel, MAX_ENTRY_UNCOMPRESSED as u64)).map_err(
                |why| match why.contains(rel.as_str()) {
                    true => why,
                    false => format!("{rel}: {why}"),
                },
            )?;
            parse(rel, &text)
        }))
    }

    /// Returns the compressor- & signature-independent `mod_digest` if backed
    /// by a `KJKM` archive, or `None` for an unpacked folder.
    pub fn archive_digest(&self) -> Option<[u8; 32]> {
        match self {
            ModSource::Dir(_) => None,
            ModSource::Archive(archive) => Some(archive.mod_digest()),
        }
    }
}

/// The opened source of each mod of a profile, by its root: a mod folder,
/// or a packed mod's file. A profile opens each packed mod once and gives
/// these sources to every reader, so one install open reads each archive
/// from disk once. A reader that asks for a root without an entry gets it
/// opened then.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModSources(BTreeMap<PathBuf, ModSource>);

impl ModSources {
    /// Keeps `source` as the opened source of the mod at `root`.
    pub fn insert(&mut self, root: PathBuf, source: ModSource) {
        self.0.insert(root, source);
    }

    /// The source of the mod at `root`: the one kept for it, or else the
    /// mod opened now.
    pub fn get(&self, root: &Path) -> Result<ModSource, String> {
        match self.0.get(root) {
            Some(source) => Ok(source.clone()),
            None => ModSource::open(root),
        }
    }

    /// Every packed mod kept here, by its file's path.
    pub fn archives(&self) -> BTreeMap<PathBuf, Arc<KjkmArchive>> {
        let archives = self.0.iter().filter_map(|(root, source)| match source {
            ModSource::Archive(archive) => Some((root.clone(), Arc::clone(archive))),
            ModSource::Dir(_) => None,
        });
        archives.collect()
    }
}

/// The deepest folder a walk of a mod folder enters.
pub const MAX_WALK_DEPTH: usize = 64;

/// A walk of a mod folder that follows links into folders. A link to a
/// folder on the way from the mod's folder to the link, such as a link back
/// to its parent, is a loop, and it ends the walk with an error. A folder
/// that the walk has already read through another link is skipped, so no
/// folder is read twice. A folder deeper than [`MAX_WALK_DEPTH`] also ends
/// the walk with an error.
#[derive(Default)]
struct Walk {
    /// Every folder the walk has read, by its resolved path.
    read: BTreeSet<PathBuf>,
    /// The resolved folders from the mod's folder to the one being read.
    path: Vec<PathBuf>,
}

impl Walk {
    fn collect(
        &mut self,
        root: &Path,
        dir: &Path,
        ext: &str,
        out: &mut Vec<String>,
    ) -> Result<(), String> {
        if self.path.len() > MAX_WALK_DEPTH {
            return Err(format!(
                "{} is more than {MAX_WALK_DEPTH} folders deep",
                dir.display()
            ));
        }
        let resolved =
            fs::canonicalize(dir).map_err(|err| format!("reading {}: {err}", dir.display()))?;
        if self.path.contains(&resolved) {
            return Err(format!(
                "{} leads back to {}, a folder that holds it, so the links form a loop",
                dir.display(),
                resolved.display()
            ));
        }
        if !self.read.insert(resolved.clone()) {
            return Ok(());
        }
        self.path.push(resolved);
        let walked = collect_rel_files(self, root, dir, ext, out);
        self.path.pop();
        walked
    }
}

fn collect_rel_files(
    walk: &mut Walk,
    root: &Path,
    dir: &Path,
    ext: &str,
    out: &mut Vec<String>,
) -> Result<(), String> {
    // In name order, so that the first of two links to one folder is the
    // one the walk follows, on every file system.
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|err| format!("reading {}: {err}", dir.display()))?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let is_dir = path.is_dir();
        if vfs::not_part_of_mod(&if is_dir {
            format!("{rel}/")
        } else {
            rel.clone()
        }) {
            continue;
        }
        if is_dir {
            walk.collect(root, &path, ext, out)?;
        } else if path.is_file() {
            let matches_ext = ext.is_empty()
                || path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case(ext));
            if matches_ext {
                out.push(rel);
            }
        }
    }
    Ok(())
}
