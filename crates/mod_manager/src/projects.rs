//! The mods in My mods (`<kjk>/studio/projects`), which the player and the
//! player's AI make. A profile uses the folder of such a mod itself and no
//! copy of it, so that a change to a file is in the game at its next start.

use std::path::{Path, PathBuf};

use record::shown::Shown;
use record::{ModManifest, ModSource};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};
use vfs::Game;

use crate::library::Entry;
use crate::{Error, ErrorCode, Paths, Result, patch, query, trials, untrusted};

/// The file in a new mod's folder that names its template. kjk Studio's
/// folder is not a part of the mod, so that the game and a package never have
/// the file.
pub const TEMPLATE_FILE: &str = ".kjk-studio/template.toml";

/// The file with kjk Studio's settings of a mod. Studio makes it when it saves
/// the mod for the first time.
const STUDIO_FILE: &str = ".kjk-studio/project.toml";

/// One mod in My mods.
#[derive(Clone, Debug)]
pub struct Project {
    pub folder: PathBuf,
    pub manifest: Box<ModManifest>,
}

impl Project {
    /// The folder `folder` as My mods has it, when it lies directly in My
    /// mods. The links in its path are followed first. The folder does not
    /// have to be there yet.
    pub fn folder(paths: &Paths, folder: &Path) -> Option<PathBuf> {
        let whole = agent_guard::resolved(folder).ok()?;
        let my_mods = agent_guard::resolved(&paths.projects).ok()?;
        let name = whole.file_name()?;
        (whole.parent() == Some(my_mods.as_path())).then(|| paths.projects.join(name))
    }

    /// The mod whose folder is `folder`, when that is a folder with a
    /// `mod.toml` directly in My mods. A `mod.toml` that kjk cannot read is
    /// an error.
    pub fn at(paths: &Paths, folder: &Path) -> Result<Option<Project>> {
        let Some(folder) = Project::folder(paths, folder) else {
            return Ok(None);
        };
        let file = folder.join("mod.toml");
        if !file.is_file() {
            return Ok(None);
        }
        let manifest = Box::new(read_manifest(&folder)?);
        Ok(Some(Project { folder, manifest }))
    }

    /// The mod in My mods whose folder or ID is `name`. Each version of a
    /// patch that kjk made has a folder of its own, and the ID of the patch
    /// means the newest version.
    pub fn find(paths: &Paths, name: &str) -> Result<Option<Project>> {
        if !crate::bus::bare_name(Path::new(name)) {
            return Ok(None);
        }
        let has_id = |project: &Project| project.manifest.id == name;
        let found = Project::at(paths, &paths.projects.join(name))?
            .or_else(|| all(paths).into_iter().find(has_id));
        let is_patch = |project: &Project| project.folder.join(patch::PATCH_FILE).is_file();
        if !(found.as_ref()).is_some_and(|project| has_id(project) && is_patch(project)) {
            return Ok(found);
        }
        Ok((all(paths).into_iter())
            .filter(|project| has_id(project) && is_patch(project))
            .max_by_key(|project| patch::version(&project.manifest))
            .or(found))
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
            // A mod for both games is added to either game's profile.
            game: (!self.manifest.any_game).then(|| self.manifest.game.key().to_string()),
            digest: format!("my-mods:{folder}"),
            files: 0,
            bytes: 0,
            source: folder,
            added: 0,
            options: Vec::new(),
        }
    }
}

/// The `mod.toml` in the mod folder `folder`.
pub fn read_manifest(folder: &Path) -> Result<ModManifest> {
    ModManifest::from_file(&folder.join("mod.toml")).map_err(|why| {
        Error::new(
            ErrorCode::ModInvalid,
            "kjk cannot read the mod.toml of the mod.",
        )
        .quoting(why)
    })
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
    #[serde(serialize_with = "clean_path")]
    pub folder: PathBuf,
    /// `k1`, `tsl` or `ja`, or `both` for a mod for KOTOR and KOTOR II alike.
    /// None when kjk cannot read the `mod.toml`.
    pub game: Option<&'static str>,
    /// The mod's version, when it follows the rule for versions
    /// (`record::validate_mod_version`). Another version could be any text.
    pub version: Option<String>,
    /// The template that the mod was made from, such as `saber`.
    pub template: Option<String>,
    /// Whether kjk Studio can open the mod with something of it on the screen.
    pub studio: bool,
    /// Where `kjk mod try --start` can start with the mod, the best place
    /// first ([`starts_of`]). It is empty for a mod that kjk cannot try.
    pub starts: Vec<&'static str>,
    /// The slugs of the profiles that use the mod.
    pub used_by: Vec<String>,
    /// The small picture of the mod's last preview or trial. Its name has the
    /// mod's ID and no other text of the mod.
    pub picture: Option<PathBuf>,
    /// The mod's `name`, `authors`, `description`, `license` and `repository`,
    /// or the `error` in its `mod.toml`.
    pub untrusted_metadata: Value,
}

/// Writes `path` without control characters. The player can give a folder any
/// name.
fn clean_path<S: Serializer>(path: &Path, out: S) -> std::result::Result<S::Ok, S::Error> {
    out.serialize_str(&untrusted::clean(&path.to_string_lossy()))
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
                studio: false,
                starts: Vec::new(),
                used_by: profiles.using(&folder),
                picture: None,
                untrusted_metadata: Value::Null,
                folder,
            };
            match read {
                Ok(Project { manifest, folder }) => {
                    let shown = Shown::of(&ModSource::Dir(folder.clone()));
                    row.studio = in_studio(&folder, &manifest, &shown);
                    row.starts = starts_of(&manifest, &shown);
                    row.game = Some(manifest.game_key());
                    row.picture = Some(trials::cover(paths, &manifest.id)).filter(|p| p.is_file());
                    row.untrusted_metadata = untrusted::metadata([
                        ("name", json!(manifest.name)),
                        ("authors", json!(manifest.authors)),
                        ("description", json!(manifest.description)),
                        ("license", json!(manifest.license)),
                        ("repository", json!(manifest.repository)),
                    ]);
                    let checked = |version: &String| record::validate_mod_version(version).is_ok();
                    row.version = Some(manifest.version).filter(checked);
                    row.id = manifest.id;
                }
                Err(error) => {
                    let why = (error.quoted).unwrap_or_else(|| error.message.to_string());
                    row.untrusted_metadata = untrusted::metadata([("error", json!(why))]);
                }
            }
            Some(row)
        })
        .collect()
}

/// The places where `kjk mod try --start` starts: a new game, and the test
/// area with an enemy.
pub const NEW_GAME: &str = "new-game";
pub const TEST_AREA: &str = "test-area";
pub const STARTS: [&str; 2] = [NEW_GAME, TEST_AREA];

/// Where a trial of the mod can start. The test area is the best place for an
/// item or a Force power, because the character has it there at once. Every
/// other mod is best seen in the game itself.
fn starts_of(manifest: &ModManifest, shown: &Shown) -> Vec<&'static str> {
    match manifest.game {
        Game::JediAcademy => Vec::new(),
        _ if shown.has_item_or_power() => vec![TEST_AREA, NEW_GAME],
        _ => STARTS.to_vec(),
    }
}

/// Whether kjk Studio has something to show of the mod in `folder`. Studio
/// opens a level of Jedi Academy only from a project that it saved before. It
/// does not open a mod that is over one of the limits of kjk.
fn in_studio(folder: &Path, manifest: &ModManifest, shown: &Shown) -> bool {
    record::limits::check_files(folder).is_ok()
        && (folder.join(STUDIO_FILE).is_file()
            || (manifest.game != Game::JediAcademy && !shown.is_empty()))
}

/// The name of the template that the mod in `folder` was made from.
pub(crate) fn template_of(folder: &Path) -> Option<String> {
    let text = std::fs::read_to_string(folder.join(TEMPLATE_FILE)).ok()?;
    let doc = toml_edit::Document::parse(text).ok()?;
    let name = doc.get("template")?.as_str()?;
    let word = |c: char| c.is_ascii_alphanumeric() || c == '-';
    (name.len() <= 32 && name.chars().all(word)).then(|| name.to_string())
}
