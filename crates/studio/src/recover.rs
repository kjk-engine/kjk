//! Unsaved-work recovery wrapper built directly on `studio_core::recover`
//! (plan section 5.2, findings 44, 45, 48, 60).
//!
//! Recovery copies live outside the mod folder in
//! `<kjk>/studio/recovery/<mod-id>/`. Autosave runs on a background thread so
//! writing never stalls the UI frame (finding 60).

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::state::EditorState;

/// How often an editor with unsaved changes writes a recovery copy.
const EVERY: Duration = Duration::from_secs(60);

/// When the last recovery copy was written, and what it held.
pub(crate) struct Autosave {
    looked: Instant,
    written: Option<(u64, u64)>,
    in_flight: Arc<AtomicBool>,
}

impl Default for Autosave {
    fn default() -> Autosave {
        Autosave {
            looked: Instant::now(),
            written: None,
            in_flight: Arc::new(AtomicBool::new(false)),
        }
    }
}

fn folder_of(mod_id: &str) -> Option<PathBuf> {
    studio_core::recover::folder_of(mod_id, |var| std::env::var(var).ok())
}

/// Returns the recovery folder for `mod_id` when a valid recovery copy exists.
pub(crate) fn found(mod_id: &str) -> Option<PathBuf> {
    let folder = folder_of(mod_id)?;
    studio_core::recover::found_in(&folder)
}

fn drafts_key(state: &EditorState) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (name, draft) in &state.drafts {
        if draft.changed() {
            name.hash(&mut hasher);
            draft.text.hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn unsaved_drafts(state: &EditorState) -> BTreeMap<String, String> {
    state
        .drafts
        .iter()
        .filter(|(_, draft)| draft.changed())
        .map(|(name, draft)| (name.clone(), draft.text.clone()))
        .collect()
}

/// Writes a recovery snapshot on a background thread every `EVERY` seconds
/// when unsaved changes exist (finding 60).
pub(crate) fn tick(state: &mut EditorState) {
    if state.autosave.looked.elapsed() < EVERY {
        return;
    }
    state.autosave.looked = Instant::now();
    if state.dragging || state.recovery.is_some() || !state.unsaved() {
        return;
    }
    if state.autosave.in_flight.load(Ordering::Acquire) {
        return;
    }
    let key = (state.editor.changes(), drafts_key(state));
    if state.autosave.written == Some(key) {
        return;
    }
    let Some(folder) = folder_of(&state.editor.project.id) else {
        return;
    };
    let project = state.editor.project.clone();
    let drafts = unsaved_drafts(state);
    let in_flight = state.autosave.in_flight.clone();
    in_flight.store(true, Ordering::Release);
    state.autosave.written = Some(key);
    let _ = std::thread::Builder::new()
        .name("studio-autosave".into())
        .spawn(move || {
            match studio_core::recover::write(&folder, &project, &drafts) {
                Ok(()) => bevy::log::info!(
                    target: "studio",
                    "recovery copy written to {}",
                    folder.display()
                ),
                Err(why) => bevy::log::warn!(
                    target: "studio",
                    "recovery copy was not written: {why}"
                ),
            }
            in_flight.store(false, Ordering::Release);
        });
}

/// Synchronously writes a recovery copy now (used by tests and `edit recover write`).
pub(crate) fn write(state: &EditorState) -> Result<PathBuf, String> {
    let folder = folder_of(&state.editor.project.id).ok_or("kjk's folder is not known")?;
    let drafts = unsaved_drafts(state);
    studio_core::recover::write(&folder, &state.editor.project, &drafts)?;
    Ok(folder)
}

/// Clears this project's recovery copy after a save or intentional exit
/// (finding 44: never resurrects stale `.old` copies).
pub(crate) fn clear(state: &mut EditorState) {
    if state.recovery.is_some() {
        return;
    }
    if let Some(folder) = folder_of(&state.editor.project.id) {
        let _ = studio_core::recover::clear(&folder);
    }
    state.autosave.written = None;
}

/// Describes the recovery copy in `folder` for the recovery prompt.
pub(crate) fn describe(folder: &Path) -> String {
    let level = std::fs::read_to_string(folder.join(studio_core::recover::LEVEL_FILE))
        .unwrap_or_else(|_| String::new());
    let age = std::fs::metadata(folder.join(studio_core::recover::LEVEL_FILE))
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|written| written.elapsed().ok())
        .map(|age| match age.as_secs() {
            seconds if seconds < 120 => format!("{seconds} seconds ago"),
            seconds if seconds < 7200 => format!("{} minutes ago", seconds / 60),
            seconds if seconds < 172_800 => format!("{} hours ago", seconds / 3600),
            seconds => format!("{} days ago", seconds / 86_400),
        });
    match (level.trim(), age) {
        ("", Some(age)) => format!("saved {age}"),
        (level, Some(age)) => format!("level {level}, saved {age}"),
        (level, None) => format!("level {level}"),
    }
}

/// Loads the recovery copy through the unified `CommandBus` so both project
/// edits and script drafts are undoable together, and restores
/// `kind_originals` from shipped light kinds (findings 45 and 48).
pub(crate) fn take(state: &mut EditorState) -> Result<(), String> {
    let folder = state
        .recovery
        .clone()
        .ok_or("there is no recovery copy to take")?;
    let module = state.editor.project.module.clone();
    let project_folder = state.editor.project.folder.clone();
    let game = state.editor.project.game.clone();
    let recovered = studio_core::recover::take(&folder, &project_folder, &module, |tex, on| {
        crate::state::shipped_kind_for(&game, tex, on)
    })?;
    let drafts_count = recovered.drafts.len();
    for (key, orig) in recovered.kind_originals {
        state.kind_originals.insert(key, orig);
    }
    let command = studio_core::bus::Command::ReplaceRecovered {
        project: Box::new(recovered.project),
        drafts: recovered.drafts.clone(),
    };
    state.bus.dispatch(
        &mut state.editor,
        studio_core::bus::CommandSource::Window,
        command,
    )?;
    state.sync_drafts_from_editor();
    state.quiet = 0;
    state.recovery = None;
    state.say(format!(
        "Recovered unsaved changes ({drafts_count} draft scripts). Press Undo to revert."
    ));
    Ok(())
}

/// Discards the recovery copy, clearing `state.recovery` only after deletion
/// succeeds (finding 44).
pub(crate) fn discard(state: &mut EditorState) -> Result<(), String> {
    if state.recovery.is_none() {
        return Err("there is no recovery copy to discard".into());
    }
    studio_core::recover::discard(&mut state.recovery)?;
    state.say("Discarded recovery copy.");
    Ok(())
}
