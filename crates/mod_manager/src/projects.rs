//! The mods in My mods (`<kjk>/studio/projects`), which the player and the
//! player's AI make. A profile uses the folder of such a mod itself and no
//! copy of it, so that a change to a file is in the game at its next start.

use std::path::{Path, PathBuf};

use record::ModManifest;

use crate::library::Entry;
use crate::{Error, Paths, Result};

/// One mod in My mods.
#[derive(Clone, Debug)]
pub struct Project {
    pub folder: PathBuf,
    pub manifest: Box<ModManifest>,
}

impl Project {
    /// The mod whose folder is `folder`, when that is a folder with a
    /// `mod.toml` directly in My mods. A `mod.toml` that kjk cannot read is
    /// an error.
    pub fn at(paths: &Paths, folder: &Path) -> Result<Option<Project>> {
        let resolved = |path: &Path| std::fs::canonicalize(path).ok();
        let in_my_mods = resolved(folder)
            .zip(resolved(&paths.projects))
            .is_some_and(|(folder, projects)| folder.parent() == Some(projects.as_path()));
        let file = folder.join("mod.toml");
        if !in_my_mods || !file.is_file() {
            return Ok(None);
        }
        let manifest = Box::new(ModManifest::from_file(&file).map_err(Error::bad)?);
        let folder = (folder.file_name())
            .map_or_else(|| folder.to_path_buf(), |name| paths.projects.join(name));
        Ok(Some(Project { folder, manifest }))
    }

    /// The mod in My mods whose folder or ID is `name`.
    pub fn find(paths: &Paths, name: &str) -> Result<Option<Project>> {
        if !crate::bus::bare_name(Path::new(name)) {
            return Ok(None);
        }
        if let Some(project) = Project::at(paths, &paths.projects.join(name))? {
            return Ok(Some(project));
        }
        Ok(all(paths)
            .into_iter()
            .find(|project| project.manifest.id == name))
    }

    /// The mod as an entry of the library, so that a profile takes both in
    /// the same way. The entry's digest is the folder and not its files,
    /// because the files change while the player works on them.
    pub(crate) fn entry(&self) -> Entry {
        let folder = self.folder.file_name().unwrap_or(self.folder.as_os_str());
        let folder = folder.to_string_lossy().into_owned();
        Entry {
            id: self.manifest.id.clone(),
            version: self.manifest.version.clone(),
            name: self.manifest.name.clone(),
            layer_kind: "mod_folder".to_string(),
            game: Some(self.manifest.game.key().to_string()),
            digest: format!("my-mods:{folder}"),
            files: 0,
            bytes: 0,
            source: folder,
            added: 0,
            options: Vec::new(),
        }
    }
}

/// Every mod in My mods whose `mod.toml` kjk can read, by folder.
pub fn all(paths: &Paths) -> Vec<Project> {
    let mut found: Vec<Project> = std::fs::read_dir(&paths.projects)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Project::at(paths, &entry.path()).ok()?)
        .collect();
    found.sort_by(|a, b| a.folder.cmp(&b.folder));
    found
}
