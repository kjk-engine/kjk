//! The mods in My mods (`<kjk>/studio/projects`), which the player and the
//! player's AI make. A profile uses the folder of such a mod itself and no
//! copy of it, so that a change to a file is in the game at its next start.

use std::path::{Path, PathBuf};

use record::ModManifest;
use serde::Serialize;
use serde_json::{Value, json};

use crate::library::Entry;
use crate::{Error, Paths, Result, query, trials, untrusted};

/// The file in a new mod's folder that names its template. kjk Studio's
/// folder is not a part of the mod, so that the game and a package never have
/// the file.
pub const TEMPLATE_FILE: &str = ".kjk-studio/template.toml";

/// The file with kjk Studio's settings of a mod. Studio opens only a folder
/// that has it.
const STUDIO_FILE: &str = ".kjk-studio/project.toml";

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

/// Every folder in My mods, by name.
fn folders(paths: &Paths) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(&paths.projects)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

/// Every mod in My mods whose `mod.toml` kjk can read, by folder.
pub fn all(paths: &Paths) -> Vec<Project> {
    folders(paths)
        .iter()
        .filter_map(|folder| Project::at(paths, folder).ok()?)
        .collect()
}

/// One mod in `my_mods`.
#[derive(Clone, Debug, Serialize)]
pub struct MyMod {
    /// The mod's ID, or the name of its folder when kjk cannot read the
    /// `mod.toml`.
    pub id: String,
    pub folder: PathBuf,
    /// `k1`, `tsl` or `ja`.
    pub game: Option<&'static str>,
    pub version: Option<String>,
    /// The template that the mod was made from, such as `saber`.
    pub template: Option<String>,
    /// Whether kjk Studio can open the mod.
    pub studio: bool,
    /// The slugs of the profiles that use the mod.
    pub used_by: Vec<String>,
    /// The small picture of the mod's last preview or trial.
    pub picture: Option<PathBuf>,
    /// The mod's `name`, `authors` and `description`, or the `error` in its
    /// `mod.toml`.
    pub untrusted_metadata: Value,
}

/// Every mod in My mods, by folder. A mod with a broken `mod.toml` is in the
/// list too, with the error.
pub fn my_mods(paths: &Paths) -> Vec<MyMod> {
    let profiles = query::Profiles::read(paths);
    (folders(paths).into_iter())
        .filter_map(|folder| {
            let read = Project::at(paths, &folder).transpose()?;
            let mut row = MyMod {
                id: untrusted::clean(&folder.file_name()?.to_string_lossy()),
                game: None,
                version: None,
                template: template_of(&folder),
                studio: folder.join(STUDIO_FILE).is_file(),
                used_by: profiles.using(&folder),
                picture: None,
                untrusted_metadata: Value::Null,
                folder,
            };
            match read {
                Ok(Project { manifest, .. }) => {
                    row.game = Some(manifest.game.key());
                    row.picture = Some(trials::cover(paths, &manifest.id)).filter(|p| p.is_file());
                    row.untrusted_metadata = untrusted::metadata([
                        ("name", json!(manifest.name)),
                        ("authors", json!(manifest.authors)),
                        ("description", json!(manifest.description)),
                    ]);
                    row.version = Some(manifest.version);
                    row.id = manifest.id;
                }
                Err(error) => {
                    row.untrusted_metadata = untrusted::metadata([("error", json!(error.message))]);
                }
            }
            Some(row)
        })
        .collect()
}

/// The name of the template that the mod in `folder` was made from.
fn template_of(folder: &Path) -> Option<String> {
    let text = std::fs::read_to_string(folder.join(TEMPLATE_FILE)).ok()?;
    let doc = toml_edit::Document::parse(text).ok()?;
    let name = doc.get("template")?.as_str()?;
    let word = |c: char| c.is_ascii_alphanumeric() || c == '-';
    (name.len() <= 32 && name.chars().all(word)).then(|| name.to_string())
}
