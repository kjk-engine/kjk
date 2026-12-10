//! What the level editor's agent link may do (`docs/LEVEL-EDIT-AGENT.md`).
//!
//! The link runs lines that a program on the same computer writes into a
//! file of its folder. That program may have read text that other people
//! wrote, such as a mod's files or a project's conversations, and it may
//! have been talked into sending a line. So the link refuses the commands
//! that decide for the person, and it keeps each command's paths to the
//! folders that command needs. The editor is a program with no library, so
//! these rules live here, where the tests reach them.

use std::path::{Path, PathBuf};

/// Why the link refuses the command `words`, or `None` when the link runs
/// it. `words` are the line's words without the `edit` in front.
///
/// `ui quit`, `ui file open`, `ui file level` and `ui file new` are not
/// refused. Each of them asks the person first when the project has
/// unsaved changes, and the link cannot answer that question.
pub fn refusal(words: &[&str]) -> Option<&'static str> {
    match words {
        ["ui", "confirm", ..] => Some(
            "The agent link cannot answer the Save changes prompt. The person answers it in the \
             editor's window.",
        ),
        ["recover"] | ["recover", "discard"] => Some(
            "The agent link cannot take or discard a recovery copy. The person chooses in the \
             editor's window.",
        ),
        ["keys", "set" | "clear" | "reset", ..] => Some(
            "The agent link cannot change the keyboard shortcuts, because they are saved for the \
             person. Change them in the Keyboard shortcuts window.",
        ),
        _ => None,
    }
}

/// What a command does with the path it is given. Each use has its own
/// folders (`Folders::roots`).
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

/// The folders that the link's commands may name a path in. A folder that
/// is not known is `None`, and no path is allowed in it.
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

/// Whether a command of the use `of` that came through the link may use
/// `path`. The path is compared as the system resolves it
/// (`crate::inside`), so `..` and a symbolic link do not lead out of the
/// folders.
///
/// An export may not name the `exports` folder itself. That folder holds
/// every other export, and an export takes out the files of an earlier
/// export in the folder it is given.
pub fn check(path: &Path, of: Use, folders: &Folders) -> Result<(), String> {
    let refused = || {
        format!(
            "Path {} is outside the folders the agent link may use for this command. Write files \
             of your own in the link's folder.",
            path.display()
        )
    };
    let roots = folders.roots(of);
    let found = crate::inside(path, &roots).map_err(|_| refused())?;
    let is_a_root = (roots.iter())
        .filter_map(|root| crate::resolved(root).ok())
        .any(|root| root == found);
    if of == Use::Export && is_a_root {
        return Err(refused());
    }
    Ok(())
}

/// The answer that the link gives as number 0 when it has set aside the
/// lines written while it was off (`set_aside`).
pub const SET_ASIDE: &str = "These lines were written while the link was off. They did not run, \
                             and they are in inbox-old.txt.";

/// Readies the link's `folder` as the link is turned on. Whether lines
/// were set aside.
///
/// A leftover `inbox.taken` is removed. The editor that wrote it stopped
/// while it ran those lines, and a rename onto that file fails on Windows,
/// so it would keep the link from taking new lines.
///
/// Unless `keep_inbox` is true, the lines in `inbox.txt` were written while
/// the link was off, and they do not run. The file is renamed to
/// `inbox-old.txt`, in place of an older one. The editor keeps the inbox
/// only when it starts again by itself to open another level. An agent may
/// write lines while that happens, and they are meant for the new level.
pub fn set_aside(folder: &Path, keep_inbox: bool) -> Result<bool, String> {
    let _ = std::fs::remove_file(folder.join("inbox.taken"));
    let inbox = folder.join("inbox.txt");
    if keep_inbox || !inbox.exists() {
        return Ok(false);
    }
    let old = folder.join("inbox-old.txt");
    // A rename onto a file that exists fails on Windows.
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&inbox, &old).map_err(|error| format!("{}: {error}", inbox.display()))?;
    Ok(true)
}
