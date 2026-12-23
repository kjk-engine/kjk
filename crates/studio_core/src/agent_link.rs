//! What kjk Studio's agent link may do (`docs/modding-sdk/studio/AGENT.md`).
//!
//! The link runs lines that a program on the same computer writes into a
//! file of its folder. That program may have read text that other people
//! wrote, such as a mod's files or a project's conversations, and it may
//! have been talked into sending a line. So the link refuses the commands
//! that decide for the author, and it keeps each command's paths to the
//! folders that command needs.

use std::path::Path;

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
        ["ui", "link", "on"] => Some(
            "An AI cannot turn on AI access. Turn it on at the top right of kjk Studio's window.",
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

// The path checks live in `agent_guard`, which the mod service uses too
// (plan section 11.4).
pub use agent_guard::{Folders, Use, check, check_path};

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
