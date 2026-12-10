//! What kjk Studio's agent link may do (`docs/modding-sdk/studio/AGENT.md`).
//!
//! The link runs lines that a program on the same computer writes into a
//! file of its folder. That program may have read text that other people
//! wrote, such as a mod's files or a project's conversations, and it may
//! have been talked into sending a line. So the link refuses the commands
//! that decide for the author, and it keeps each command's paths to the
//! folders that command needs.

use std::path::{Path, PathBuf};

/// Per-instance agent-link state (finding 46: `keep_inbox` lives in state,
/// never in a process-wide environment variable; finding 47: batch tracking
/// uses `Editor::state_id` and enforces the stopped-batch guard ahead of
/// `camera` and `begin`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentLinkState {
    /// Whether the link keeps existing `inbox.txt` lines on the next enable.
    pub keep_inbox: bool,
    /// `Editor::state_id()` recorded at `begin`, if a batch is open.
    pub batch_start: Option<u64>,
    /// First error encountered in the current batch, which blocks all
    /// remaining commands in the batch until `end`.
    pub stopped: Option<String>,
}

impl AgentLinkState {
    pub fn new(keep_inbox: bool) -> AgentLinkState {
        AgentLinkState {
            keep_inbox,
            batch_start: None,
            stopped: None,
        }
    }

    /// Starts a command batch at `state_id`. Refuses nested `begin` and
    /// refuses any command if a batch has already stopped on an error
    /// (finding 47).
    pub fn begin_batch(&mut self, state_id: u64) -> Result<(), String> {
        if let Some(err) = &self.stopped {
            return Err(format!("Batch already stopped on error: {err}"));
        }
        if self.batch_start.is_some() {
            return Err("A batch is already open; end it before starting another.".into());
        }
        self.batch_start = Some(state_id);
        Ok(())
    }

    /// Checks whether `words` (without a leading `edit`) may run right now.
    /// Enforces the stopped-batch guard BEFORE `camera` and `begin`
    /// (finding 47), refuses nested `begin`, and checks `refusal(words)`.
    pub fn allow_command(&self, words: &[&str]) -> Result<(), String> {
        if matches!(words, ["end"]) {
            return Ok(());
        }
        if self.batch_start.is_some()
            && let Some(err) = &self.stopped
        {
            return Err(format!(
                "Skipped because an earlier command in this batch failed: {err}"
            ));
        }
        if matches!(words, ["begin"]) && self.batch_start.is_some() {
            return Err("A batch is already open; end it before starting another.".into());
        }
        if let Some(why) = refusal(words) {
            return Err(why.to_string());
        }
        Ok(())
    }

    /// Records a command failure inside an active batch.
    pub fn record_error(&mut self, err: &str) {
        if self.batch_start.is_some() && self.stopped.is_none() {
            self.stopped = Some(err.to_string());
        }
    }

    /// Closes the active batch, returning `(start_state_id, stopped_error)`.
    pub fn end_batch(&mut self) -> Result<(u64, Option<String>), String> {
        let start = self
            .batch_start
            .take()
            .ok_or_else(|| "No batch is open.".to_string())?;
        let stopped = self.stopped.take();
        Ok((start, stopped))
    }
}

/// Why the link refuses the command `words`, or `None` when the link runs
/// it. `words` are the line's words without the `edit` in front.
pub fn refusal(words: &[&str]) -> Option<&'static str> {
    match words {
        ["ui", "confirm", ..] => Some(
            "The agent link cannot answer the Save changes prompt. Answer it in kjk Studio's \
             window.",
        ),
        ["recover"] | ["recover", "discard"] => Some(
            "The agent link cannot take or discard a recovery copy. Choose in kjk Studio's \
             window.",
        ),
        ["keys", "set" | "clear" | "reset", ..] => Some(
            "The agent link cannot change keyboard shortcuts. Change them in the Keyboard \
             shortcuts window.",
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
/// `path`. Returns the resolved canonical path so callers never follow a
/// dangling symlink planted inside an allowed folder (finding 3).
pub fn check_path(path: &Path, of: Use, folders: &Folders) -> Result<PathBuf, String> {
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
    Ok(found)
}

/// Whether a command of the use `of` that came through the link may use
/// `path`.
pub fn check(path: &Path, of: Use, folders: &Folders) -> Result<(), String> {
    check_path(path, of, folders).map(|_| ())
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
