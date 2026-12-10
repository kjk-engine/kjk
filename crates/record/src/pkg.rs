//! Unified [`ModSource`] abstraction over unpacked mod folders and direct
//! zero-extraction `KJKM` v1 `.kjkmod` archives (PR 4.4).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
        ModManifest::from_toml(&src)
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
                collect_rel_files(root, &dir, ext, &mut out)?;
                out.sort();
                Ok(out)
            }
        }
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

fn collect_rel_files(
    root: &Path,
    dir: &Path,
    ext: &str,
    out: &mut Vec<String>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|err| format!("reading {}: {err}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rel_files(root, &path, ext, out)?;
        } else if path.is_file() {
            let matches_ext = ext.is_empty()
                || path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case(ext));
            if matches_ext && let Ok(rel) = path.strip_prefix(root) {
                let rel_str = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push(rel_str);
            }
        }
    }
    Ok(())
}
