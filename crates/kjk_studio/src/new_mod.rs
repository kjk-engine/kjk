//! Making the folder of a new mod.
//!
//! [`write`] is the one place where Studio puts a mod into a folder that has
//! none. A new mod starts from a level of the game, from a new map, from the
//! proving ground or from an old project, and every one of them goes through
//! it. There it also gets what every mod of kjk has besides its own files
//! ([`mod_folder::complete`]).

use std::path::Path;

use mod_manager::fsio::WriteFolder;
use mod_manager::mod_folder::{self, About};
use mod_manager::{Error, Result as Done};
use studio_core::import::{ImportReport, import_old_project, import_override_export};
use studio_core::project::Project;

/// Puts a new mod into `folder`. `files` writes the files of the mod, and
/// `first` is the line of its changelog.
fn write<T>(
    folder: &Path,
    first: &'static str,
    files: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if crate::project_exists(folder) {
        return Err(format!("{} already has a mod.", folder.display()));
    }
    let written = files()?;
    complete(folder, first).map_err(|why| {
        format!(
            "The new mod is in {}, but kjk could not add the README, the changelog and the git repository. {}",
            folder.display(),
            why.full()
        )
    })?;
    Ok(written)
}

/// Adds the documents, the settings for git and the empty git repository of a
/// new mod to its folder.
fn complete(folder: &Path, first: &'static str) -> Done<()> {
    let about = About {
        first,
        ..About::at(folder)?
    };
    let folder = WriteFolder::at(folder).map_err(|why| Error::io(folder.display(), why))?;
    mod_folder::complete(&folder, &about, true).map(|_| ())
}

/// Writes the new mod `project` into its folder.
pub(crate) fn save(project: &Project) -> Result<(), String> {
    write(&project.folder, "The first version.", || {
        crate::save_whole(project)
    })
}

/// Makes a mod from `old`, the folder of an old kjk-editor project or a folder
/// with old `override/kjk-*` files (decision D10). The mod goes into `folder`,
/// or into My mods under the name `id` or the name of the old folder.
pub(crate) fn import(
    old: &Path,
    folder: Option<&Path>,
    id: Option<&str>,
) -> Result<ImportReport, String> {
    let folder = match folder {
        Some(folder) => folder.to_path_buf(),
        None => {
            let name = id.or_else(|| old.file_name()?.to_str());
            studio_core::projects_folder(|var| std::env::var(var).ok())
                .ok_or(
                    "kjk Studio has no folder for new mods. Set KJK_HOME or KJK_STUDIO_PROJECTS.",
                )?
                .join(name.unwrap_or("imported-mod"))
        }
    };
    let moved = "Moved the mod into a folder for kjk Studio.";
    let report = write(&folder, moved, || {
        if old.join("project.toml").is_file() {
            import_old_project(old, &folder, id)
        } else {
            import_override_export(old, &folder, "k1", id)
        }
    })?;
    crate::picker::record_recent(&report.dest_folder);
    Ok(report)
}
