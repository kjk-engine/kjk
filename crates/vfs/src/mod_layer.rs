//! A profile's mod layers as the resolver mounts them. A mod layer is a mod
//! folder of loose files or a packed mod (`.kjkmod`). The resolver serves
//! the files of both at the same ranks and in the profile's load order.

use std::io;
use std::path::Path;
use std::sync::Arc;

use toml_edit::DocumentMut;

use crate::DirIndex;
use crate::kjkm::{KjkmArchive, MAX_ENTRY_UNCOMPRESSED};
use crate::resolver::Location;

/// One mod layer of a profile.
#[derive(Debug, Clone)]
pub enum ModLayer {
    /// A mod folder (or a materialized patch folder) and its index.
    Folder { name: String, files: Arc<DirIndex> },
    /// A packed mod, read without extracting it.
    Archive {
        name: String,
        archive: Arc<KjkmArchive>,
    },
}

/// A file of a folder or a packed mod: its path inside the folder or the mod
/// in lower case, the file, and its size in bytes.
pub type FileRow<'a> = (&'a str, ModFile<'a>, u64);

/// Every file of `index` as a [`FileRow`].
pub fn dir_files(index: &DirIndex) -> Vec<FileRow<'_>> {
    index
        .iter_with_size()
        .map(|(rel, path, size)| (rel, ModFile::Disk(path), size))
        .collect()
}

/// A file of a mod layer: a file on disk, or an entry of a packed mod.
#[derive(Debug, Clone, Copy)]
pub enum ModFile<'a> {
    Disk(&'a Path),
    Entry(&'a Arc<KjkmArchive>, &'a str),
}

impl ModLayer {
    /// The layer's name in the profile.
    pub fn name(&self) -> &str {
        match self {
            ModLayer::Folder { name, .. } | ModLayer::Archive { name, .. } => name,
        }
    }

    /// The id of the mod in the layer (`id` in the table `[mod]` of its `mod.toml`). A profile
    /// can call the layer by another name. A layer without an id that reads has its own name.
    pub fn mod_id(&self) -> String {
        let read = || {
            let (file, _) = self.get("mod.toml")?;
            let text = String::from_utf8(file.read().ok()?).ok()?;
            let manifest: DocumentMut = text.parse().ok()?;
            let id = manifest.get("mod")?.get("id")?.as_str()?;
            Some(id.to_string())
        };
        read().unwrap_or_else(|| self.name().to_string())
    }

    /// The label of the layer's resolver layers, `mod/<name>/`.
    pub fn label(&self) -> String {
        format!("mod/{}/", self.name())
    }

    /// The file at `relative` (a path inside the mod, compared without
    /// case) and its size in bytes, if the layer has one.
    pub fn get(&self, relative: &str) -> Option<(ModFile<'_>, u64)> {
        match self {
            ModLayer::Folder { files, .. } => {
                Some((ModFile::Disk(files.get(relative)?), files.size(relative)?))
            }
            ModLayer::Archive { archive, .. } => archive.entry(relative).map(|entry| {
                (
                    ModFile::Entry(archive, entry.path.as_str()),
                    u64::from(entry.uncompressed_len),
                )
            }),
        }
    }

    /// Every file of the layer.
    pub fn files(&self) -> Vec<FileRow<'_>> {
        match self {
            ModLayer::Folder { files, .. } => dir_files(files),
            ModLayer::Archive { archive, .. } => archive
                .entries()
                .iter()
                .map(|entry| {
                    (
                        entry.path.as_str(),
                        ModFile::Entry(archive, entry.path.as_str()),
                        u64::from(entry.uncompressed_len),
                    )
                })
                .collect(),
        }
    }
}

impl ModFile<'_> {
    /// Where the resolver reads the file's `size` bytes from.
    pub fn location(self, size: u64) -> Location {
        match self {
            ModFile::Disk(path) => Location::on_disk(path.to_path_buf(), 0, size),
            ModFile::Entry(archive, entry) => {
                Location::from_kjkm(Arc::clone(archive), entry.to_string(), size)
            }
        }
    }

    /// The file's bytes. An entry of a packed mod is read with the
    /// archive's limit for one entry (`MAX_ENTRY_UNCOMPRESSED`).
    pub fn read(self) -> io::Result<Vec<u8>> {
        match self {
            ModFile::Disk(path) => std::fs::read(path),
            ModFile::Entry(archive, entry) => archive
                .read_entry_bounded(entry, MAX_ENTRY_UNCOMPRESSED as u64)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string())),
        }
    }
}
