//! The recovery copy: work that is not saved, kept beside the project so a
//! crash or a power cut does not lose it.
//!
//! While the project has changes that are not saved, the editor writes a
//! copy of it every `EVERY` to `<kjk's folder>/recovery/<project>`: the
//! project as a save would write it, the edited level's kjk-only content
//! whole (`FULL_KJK`, with an installed level's lights and lamps placed by
//! hand, which a save leaves out while they are the ones kjk's light data
//! holds), the project's own lighting rules (`level_edit::lighting`: the
//! kinds of fitting it changed and the edited level's room levels), and
//! each script changed in the viewer. A save removes the copy, and so does
//! leaving the level by choice. A copy that is there when the editor opens
//! the project was left by an editor that did not close: the window offers
//! to take it (`take`), as one edit that undo takes back, or to discard
//! it.
//!
//! A copy is written into a folder beside the last one (`<project>.new`),
//! and takes its place only once every file of it is written (`swap`). A
//! copy that cannot be written leaves the last one as it is. That happens
//! without any fault of the disk: a save is refused while the level has a
//! problem that blocks it, such as a tag that is too long.
//!
//! A copy that was taken stays on disk. The work it holds is then in the
//! editor's memory alone until the next save, which removes the copy, or
//! the next copy, which takes its place.
//!
//! A copy is of one level: the one that was being edited, which is the
//! only one with work that was not saved. It is taken with that level
//! open. With another level open it is refused, and stays.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::state::EditorState;

/// How often the copy is written while there are changes not saved.
const EVERY: Duration = Duration::from_secs(60);

/// The file of the edited level's whole kjk-only content.
const FULL_KJK: &str = "recovery-kjk-area.toml";

/// The file that names the level the copy was made of.
const LEVEL: &str = "recovery-level.txt";

/// When the copy was last looked at, and what it was last written of.
pub(crate) struct Autosave {
    looked: Instant,
    /// The editor's count of changes and the drafts' texts (hashed) the
    /// copy holds.
    written: Option<(u64, u64)>,
}

impl Default for Autosave {
    fn default() -> Autosave {
        Autosave {
            looked: Instant::now(),
            written: None,
        }
    }
}

/// Where the recovery copy of the project `name` is kept.
fn folder_of(name: &str) -> Option<PathBuf> {
    store::kjk_folder(|var| std::env::var(var).ok())
        .map(|folder| folder.join("recovery").join(name))
}

/// The folder beside the copy `folder` that ends in `end`: `new` for the
/// copy being written, `old` for the last one while the new one takes its
/// place. A project's name has no dot, so neither is another project's
/// copy.
fn beside(folder: &Path, end: &str) -> PathBuf {
    let mut name = folder
        .file_name()
        .map_or_else(Default::default, |name| name.to_os_string());
    name.push(".");
    name.push(end);
    folder.with_file_name(name)
}

/// Puts the copy written whole into `fresh` in the place of the one in
/// `folder`. The last copy is moved aside first and removed last, so at
/// every moment one whole copy is on disk. When the new one cannot be
/// moved in, the last one is put back.
fn swap(fresh: &Path, folder: &Path) -> Result<(), String> {
    let old = beside(folder, "old");
    let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    let _ = std::fs::remove_dir_all(&old);
    let had = folder.exists();
    if had {
        std::fs::rename(folder, &old).map_err(|error| failed(folder, error))?;
    }
    if let Err(error) = std::fs::rename(fresh, folder) {
        if had {
            let _ = std::fs::rename(&old, folder);
        }
        return Err(failed(fresh, error));
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// Tidies what an editor that ended while it wrote a copy left beside
/// `folder`. The last copy, moved aside and not yet replaced, is put back.
/// A copy that was not written whole is removed.
fn mend(folder: &Path) {
    let old = beside(folder, "old");
    if !folder.exists() && old.exists() {
        let _ = std::fs::rename(&old, folder);
    }
    let _ = std::fs::remove_dir_all(&old);
    let _ = std::fs::remove_dir_all(beside(folder, "new"));
}

/// The recovery copy of the project `name` an editor left, if there is one.
pub(crate) fn found(name: &str) -> Option<PathBuf> {
    let folder = folder_of(name)?;
    mend(&folder);
    Some(folder).filter(|folder| level_edit::Project::exists(folder))
}

/// The drafts' texts as one number, to tell when one changed.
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

/// Writes the copy when it is due: every `EVERY`, while there are changes
/// not saved that the copy does not hold yet. A copy an editor left, not
/// taken or discarded yet, is not written over.
pub(crate) fn tick(state: &mut EditorState) {
    if state.autosave.looked.elapsed() < EVERY {
        return;
    }
    state.autosave.looked = Instant::now();
    if state.dragging || state.recovery.is_some() || !state.unsaved() {
        return;
    }
    let key = (state.editor.changes(), drafts_key(state));
    if state.autosave.written == Some(key) {
        return;
    }
    match write(state) {
        Ok(folder) => {
            state.autosave.written = Some(key);
            bevy::log::info!(target: "editor", "recovery copy written to {}", folder.display());
        }
        Err(why) => {
            bevy::log::warn!(target: "editor", "the recovery copy was not written: {why}");
        }
    }
}

/// Writes the copy now: whole into a folder beside the last copy, which
/// it then replaces (`swap`). When it cannot be written, the last copy
/// stays. It was removed first, so a level with a problem that blocks its
/// save lost its copy at the next turn and got no new one.
pub(crate) fn write(state: &EditorState) -> Result<PathBuf, String> {
    let folder = folder_of(&state.editor.project.name).ok_or("kjk's folder is not known")?;
    let fresh = beside(&folder, "new");
    let _ = std::fs::remove_dir_all(&fresh);
    if let Err(why) = write_into(state, &fresh) {
        let _ = std::fs::remove_dir_all(&fresh);
        return Err(why);
    }
    swap(&fresh, &folder)?;
    Ok(folder)
}

/// Writes a copy into `folder`, which holds nothing: what an earlier copy
/// held and this one does not (a script no longer changed) is not in it.
fn write_into(state: &EditorState, folder: &Path) -> Result<(), String> {
    let project = &state.editor.project;
    let mut copy = project.clone();
    copy.folder = folder.to_path_buf();
    copy.save(&format!("kjk {} (recovery copy)", kjk_game::GIT_SHA))?;
    let file = |name: &str, bytes: &[u8]| {
        let path = folder.join(name);
        std::fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))
    };
    file(FULL_KJK, project.kjk.write().as_bytes())?;
    file(LEVEL, project.module.as_bytes())?;
    // The project's own lighting rules, as a save would write them
    // (`state::save_own_rules`). A project's save does not write them, so
    // the copy held none, and kinds or room levels changed since the last
    // save were lost with the editor. The file is written even when it
    // holds nothing: it then says the project has no rules of its own.
    let mut own = level_edit::lighting::OwnLighting::read(&project.folder)?;
    own.kinds = crate::state::kinds_own(state);
    if crate::state::levels_own(state) {
        (own.levels).insert(project.module.clone(), project.levels.clone());
    } else {
        own.levels.remove(&project.module);
    }
    file(level_edit::lighting::FILE, own.write().as_bytes())?;
    for (name, draft) in &state.drafts {
        if draft.changed() {
            let mut held = draft.clone();
            crate::script_edit::write(folder, name, &mut held)?;
        }
    }
    Ok(())
}

/// Removes this editor's copy: after a save, or when the level is left by
/// choice. A copy another editor left, not taken or discarded yet, stays.
pub(crate) fn clear(state: &mut EditorState) {
    if state.recovery.is_some() {
        return;
    }
    if let Some(folder) = folder_of(&state.editor.project.name) {
        let _ = std::fs::remove_dir_all(&folder);
        mend(&folder);
    }
    state.autosave.written = None;
}

/// What the copy an editor left is of, for the window to say: the level,
/// and how long ago it was written.
pub(crate) fn describe(folder: &Path) -> String {
    let level = std::fs::read_to_string(folder.join(LEVEL)).unwrap_or_else(|_| String::new());
    let age = std::fs::metadata(folder.join(FULL_KJK))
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
        ("", Some(age)) => format!("written {age}"),
        (level, Some(age)) => format!("of the level {level}, written {age}"),
        (level, None) => format!("of the level {level}"),
    }
}

/// Why the copy made of the level `made_of` is not taken while the level
/// `open` is edited, if it is not: it is of another level. Taken there, it
/// gave that level nothing of the work that was not saved, which is all in
/// the level the copy is of, and was then removed. A copy that does not
/// say what it is of (none does not) is taken.
fn of_another_level(made_of: &str, open: &str) -> Option<String> {
    let made_of = made_of.trim();
    (!made_of.is_empty() && !made_of.eq_ignore_ascii_case(open)).then(|| {
        format!(
            "the recovery copy is of the level {made_of}: open that level to take it, or discard it"
        )
    })
}

/// Takes the copy an editor left into the project being edited, as one
/// edit: the level's objects, kjk-only content, templates, conversations,
/// area settings, changed kinds of fitting and room levels, and the scripts
/// that were being written. The project's folder is not touched until the
/// next save. A copy of another level than the one edited is refused
/// (`of_another_level`), and stays.
///
/// The copy stays on disk once it is taken. It is this editor's copy from
/// then on: the next save removes it, and the next copy takes its place.
/// It was removed here, so an editor that ended before either lost the
/// work it had just taken.
pub(crate) fn take(state: &mut EditorState) -> Result<(), String> {
    let folder = state
        .recovery
        .clone()
        .ok_or("there is no recovery copy to take")?;
    let module = state.editor.project.module.clone();
    let made_of = std::fs::read_to_string(folder.join(LEVEL)).unwrap_or_else(|_| String::new());
    if let Some(why) = of_another_level(&made_of, &module) {
        return Err(why);
    }
    let mut copy = level_edit::Project::open(&folder)?;
    copy.switch_to(&module, || {
        Err(format!("the recovery copy has no level {module}"))
    })?;
    // The whole kjk-only content, when the copy was made of this level.
    if made_of.trim() == module
        && let Ok(text) = std::fs::read_to_string(folder.join(FULL_KJK))
    {
        copy.kjk = level_edit::KjkArea::parse(&text)?;
    }
    // The project's own lighting rules, as the editor reads them when it
    // opens a project: the kinds it changed, and this level's room levels,
    // which are the light data's when the copy has none for the level. A
    // copy written before it held the rules has no file of them, and the
    // editor's own stay.
    let lighting = if folder.join(level_edit::lighting::FILE).is_file() {
        let own = level_edit::lighting::OwnLighting::read(&folder)?;
        let levels =
            (own.levels.get(&module).cloned()).unwrap_or_else(|| state.levels_original.clone());
        Some((own.kinds, levels))
    } else {
        None
    };
    state.editor.replace_content(copy, lighting);
    state.quiet = 0;
    // The scripts that were being written: each `NAME.nss` of the copy.
    let mut scripts = 0;
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("nss") {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let text: String = bytes.into_iter().map(char::from).collect();
        let saved = crate::state::script_text_on_disk(state, name).unwrap_or_else(String::new);
        state.drafts.insert(
            name.to_ascii_lowercase(),
            crate::script_edit::Draft { text, saved },
        );
        scripts += 1;
    }
    state.recovery = None;
    state.say(format!(
        "took the recovery copy, with {scripts} scripts that were being written; undo gives the saved level back"
    ));
    Ok(())
}

/// Discards the copy an editor left.
pub(crate) fn discard(state: &mut EditorState) -> Result<(), String> {
    let folder = state
        .recovery
        .take()
        .ok_or("there is no recovery copy to discard")?;
    std::fs::remove_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    state.say("discarded the recovery copy");
    Ok(())
}
