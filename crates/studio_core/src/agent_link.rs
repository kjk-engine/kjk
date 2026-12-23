//! What an AI may do in kjk Studio (`docs/modding-sdk/studio/AGENT.md`).
//!
//! Studio runs lines that an AI on the same computer sends through MCP or
//! writes into a file of the link folder. That AI may have read text that
//! other people wrote, such as a mod's files or a project's conversations, and
//! it may have been talked into sending a line. So Studio refuses the commands
//! that decide for the author, and it keeps each command's paths to the
//! folders that command needs.

use std::path::{Path, PathBuf};

/// The state of the batch that an AI has open (finding 46: `keep_inbox` lives in state,
/// never in a process-wide environment variable; finding 47: batch tracking
/// uses `Editor::state_id` and enforces the stopped-batch guard ahead of
/// `camera` and `begin`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentLinkState {
    /// Whether the lines that wait in the inbox still run when AI access is
    /// turned on.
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

/// Why an AI does not decide about the copy that Studio offers after a crash.
pub(crate) const NO_RECOVERY: &str = "An AI cannot take or discard the copy from before a crash. \
                                      Choose in kjk Studio's window.";

/// Why an AI may never run the command `words`, or `None` when it may run
/// it. `words` are the line's words without the `edit` in front.
pub fn refusal(words: &[&str]) -> Option<&'static str> {
    match words {
        ["ui", "confirm", ..] => Some(
            "An AI cannot answer the question about unsaved changes. Answer it in kjk Studio's \
             window.",
        ),
        ["ui", "link", "on"] => Some(
            "An AI cannot turn on AI access. Turn it on at the top right of kjk Studio's window.",
        ),
        ["ui", "mods"] => Some(
            "An AI cannot open the launcher. The tools of kjk mod mcp change the player's mods.",
        ),
        ["recover"] | ["recover", "discard"] => Some(NO_RECOVERY),
        ["keys", "set" | "clear" | "reset", ..] => Some(
            "An AI cannot change the keyboard shortcuts. Change them in the Keyboard shortcuts \
             window.",
        ),
        _ => None,
    }
}

// The path checks live in `agent_guard`, which the mod service uses too
// (plan section 11.4).
pub use agent_guard::{Folders, Use, check, check_path};

/// The answer with the number 0, when Studio has set aside the lines that were
/// written while AI access was off ([`set_aside`]).
pub const SET_ASIDE: &str = "These lines were written while AI access was off. They did not run. \
                             They are in the files whose names begin with inbox-old.";

/// How the names of the files begin that [`set_aside`] renames.
const OLD: &str = "inbox-old";

/// The files of the inbox in `folder`, in the order of their names: every
/// `inbox*.txt` that [`set_aside`] did not rename.
pub fn inboxes(folder: &Path) -> Vec<PathBuf> {
    let mut found = files(folder, |name| {
        name.starts_with("inbox") && name.ends_with(".txt") && !name.starts_with(OLD)
    });
    found.sort();
    found
}

/// The files of `folder` with a name that `wanted` takes.
fn files(folder: &Path, wanted: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_name().to_str().is_some_and(&wanted))
        .map(|entry| entry.path())
        .collect()
}

/// Readies the link folder `folder` as AI access is turned on. Whether lines
/// were set aside.
///
/// A leftover `inbox.taken` is removed. The Studio that wrote it stopped while
/// it ran those lines, and a rename onto that file fails on Windows, so Studio
/// could take no new lines.
///
/// Unless `keep_inbox` is true, the files of the inbox were written while AI
/// access was off, and their lines do not run. `inbox.txt` is renamed to
/// `inbox-old.txt`, and `inbox-5.txt` to `inbox-old-5.txt`. The files that
/// were renamed the time before are removed.
pub fn set_aside(folder: &Path, keep_inbox: bool) -> Result<bool, String> {
    let _ = std::fs::remove_file(folder.join("inbox.taken"));
    let waiting = inboxes(folder);
    if keep_inbox || waiting.is_empty() {
        return Ok(false);
    }
    for old in files(folder, |name| name.starts_with(OLD)) {
        let _ = std::fs::remove_file(old);
    }
    for inbox in waiting {
        let name = inbox.file_name().and_then(|name| name.to_str());
        let rest = name.and_then(|name| name.strip_prefix("inbox"));
        let old = folder.join(format!("{OLD}{}", rest.unwrap_or(".txt")));
        std::fs::rename(&inbox, &old).map_err(|error| format!("{}: {error}", inbox.display()))?;
    }
    Ok(true)
}
