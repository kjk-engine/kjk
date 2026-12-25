//! The path checks for commands that an AI sends (plan section 11.4).
//!
//! kjk Studio's AI access and the mod service (`mod_manager`) both run
//! commands that an AI wrote. That AI may have read text that other people
//! wrote, such as a mod's files, and it may have been talked into sending a
//! path. So each command that names a path may use only the folders that it
//! needs. The engine must not depend on kjk Studio, so these checks live in
//! this small crate, which both programs use.
//!
//! These checks prevent accidents. They are not a sandbox, because an AI
//! that may run any shell command can change files without kjk.

use std::path::{Path, PathBuf};

/// `path` as the system finds it: made whole from the folder the program
/// runs in, its links followed and its `..` taken out.
///
/// Inspects `symlink_metadata()` before popping each component so a
/// dangling symlink or inaccessible entry is rejected immediately instead
/// of being treated as a nonexistent file.
pub fn resolved(path: &Path) -> Result<PathBuf, String> {
    let odd = || format!("Invalid path: {}", path.display());
    let whole = std::path::absolute(path).map_err(|_| odd())?;
    let mut exists = whole.as_path();
    let mut new = Vec::new();
    loop {
        match exists.symlink_metadata() {
            Ok(_) => {
                // A dangling symlink succeeds in symlink_metadata() and fails
                // canonicalize(), rejecting it immediately so a write cannot
                // follow it outside roots.
                let found = exists.canonicalize().map_err(|_| odd())?;
                return Ok(new.iter().rev().fold(found, |out, name| out.join(name)));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                new.push(exists.file_name().ok_or_else(odd)?);
                exists = exists.parent().ok_or_else(odd)?;
            }
            Err(_) => return Err(odd()),
        }
    }
}

/// `path` resolved, when it lies in one of the folders `roots` or is one of
/// them. Refused otherwise.
pub fn inside(path: &Path, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let found = resolved(path)?;
    let within = (roots.iter())
        .filter_map(|root| resolved(root).ok())
        .any(|root| found.starts_with(root));
    if within {
        Ok(found)
    } else {
        Err(format!(
            "Path {} is outside the allowed folders.",
            path.display()
        ))
    }
}

/// `path` resolved, when it lies inside one of `roots`. When `roots_too` is
/// false, a path that is one of the roots itself is refused.
fn within(path: &Path, roots: &[PathBuf], roots_too: bool) -> Option<PathBuf> {
    let found = inside(path, roots).ok()?;
    let is_a_root = (roots.iter())
        .filter_map(|root| resolved(root).ok())
        .any(|root| root == found);
    (roots_too || !is_a_root).then_some(found)
}

/// What an AI's command in kjk Studio does with the path it is given. Each
/// use has its own folders (`Folders::roots`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// `copy to FILE` writes a file.
    Write,
    /// `paste from FILE` and `script text NAME FILE` read a file.
    Read,
    /// `export FOLDER` writes a mod into a folder.
    Export,
    /// `light view baked FOLDER` shows the bake in a folder.
    Bake,
}

/// The folders that an AI's command in kjk Studio may name a path in. A
/// folder that is not known is `None`, and no path is allowed in it.
#[derive(Clone, Debug, Default)]
pub struct Folders {
    /// The link's own folder, such as `editor-link` in kjk's folder.
    pub link: Option<PathBuf>,
    /// The folder of the project that is open.
    pub project: Option<PathBuf>,
    /// `exports` in kjk's folder, where a bare `export` writes the mod.
    pub exports: Option<PathBuf>,
    /// The folder the bakes are made in (`light-kinds`).
    pub bakes: Option<PathBuf>,
}

impl Folders {
    /// The folders a command of the use `of` may name a path in.
    ///
    /// - A file is written only in the link's folder.
    /// - A file is read from the link's folder or the project's folder.
    /// - A mod is exported only into a folder inside `exports`.
    /// - A bake is shown from the project's folder, the bakes folder or the
    ///   link's folder.
    pub fn roots(&self, of: Use) -> Vec<PathBuf> {
        let folders = match of {
            Use::Write => vec![&self.link],
            Use::Read => vec![&self.link, &self.project],
            Use::Export => vec![&self.exports],
            Use::Bake => vec![&self.project, &self.bakes, &self.link],
        };
        folders.into_iter().flatten().cloned().collect()
    }
}

/// Whether an AI's command of the use `of` in kjk Studio may use `path`. A
/// relative path starts in the first folder of the use. Returns the resolved
/// canonical path so callers never follow a dangling symlink planted inside
/// an allowed folder.
pub fn check_path(path: &Path, of: Use, folders: &Folders) -> Result<PathBuf, String> {
    let roots = folders.roots(of);
    let whole = (roots.first()).map_or_else(|| path.to_path_buf(), |first| first.join(path));
    within(&whole, &roots, of != Use::Export).ok_or_else(|| {
        format!(
            "Path {} is outside the folders that an AI may use for this command. Write files of \
             your own in the link folder.",
            path.display()
        )
    })
}

/// Whether an AI's command of the use `of` in kjk Studio may use `path`.
pub fn check(path: &Path, of: Use, folders: &Folders) -> Result<(), String> {
    check_path(path, of, folders).map(|_| ())
}

/// The folders that an AI may name a mod's files in, when it asks the mod
/// service to inspect, add or make a mod (plan section 9.5).
#[derive(Clone, Debug, Default)]
pub struct ModFolders {
    /// The player's Downloads folder.
    pub downloads: Option<PathBuf>,
    /// `<kjk>/mods`, the mod service's folder.
    pub mods: Option<PathBuf>,
    /// `<kjk>/studio/projects`, the folder of "My mods".
    pub my_mods: Option<PathBuf>,
}

impl ModFolders {
    pub fn roots(&self) -> Vec<PathBuf> {
        [&self.downloads, &self.mods, &self.my_mods]
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    }
}

/// Whether an AI may name `path` as a mod's archive or folder. The path must
/// lie inside one of the folders of `folders`, after every link is
/// followed. One of those folders itself is refused, because a whole
/// Downloads folder is never one mod. Returns the resolved path.
pub fn check_mod_path(path: &Path, folders: &ModFolders) -> Result<PathBuf, String> {
    within(path, &folders.roots(), false).ok_or_else(|| {
        format!(
            "An AI may use only files in the Downloads folder, in kjk's mods folder or in My mods, \
             and {} is elsewhere, so move it into the Downloads folder first.",
            path.display()
        )
    })
}
