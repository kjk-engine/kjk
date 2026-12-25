//! kjk Studio's pictures of the view, asked by an AI (`shot`, `shot view`) or
//! by the command line (`--shot`). The game takes and writes
//! them (`console::Pictures`), each once the view has settled.

use bevy::prelude::*;
use console::Pictures;

use crate::state::EditorState;

/// Where the queue writes the number of a picture, for whoever asked for it.
pub(crate) type Ticket = std::sync::Arc<std::sync::Mutex<Option<u64>>>;

/// A picture Studio asks for: whether its panels are left out of it, and
/// whether Studio quits once it is written (`--shot`).
pub(crate) struct Asked {
    pub(crate) request: console::PictureRequest,
    pub(crate) bare: bool,
    pub(crate) quit: bool,
    pub(crate) ticket: Ticket,
}

/// Where the panels stand with Studio's pictures of the view alone.
#[derive(Default)]
pub(crate) struct Panels {
    /// The tickets of the pictures of the view alone not yet taken.
    pub(crate) bare: Vec<u64>,
    /// The picture next in the queue, and for how many frames it has been.
    next: Option<u64>,
    next_frames: u8,
    /// How many more frames are drawn without the panels after a picture
    /// of the view alone was taken.
    after: u8,
}

/// Whether the panels are left out of the frame drawn now. They are left
/// out while one of Studio's pictures of the view alone is next in the
/// queue, from the second frame it is there, so that the picture taken
/// just before it, which may be a picture with the panels, keeps them. They
/// stay out for the frame a picture of the view alone is captured in and
/// the next one.
pub(crate) fn panels_hidden(panels: &mut Panels, pictures: &Pictures) -> bool {
    panels.after = panels.after.saturating_sub(1);
    let after = &mut panels.after;
    panels.bare.retain(|&ticket| {
        let taken = pictures.taken(ticket).is_some() || pictures.outcome(ticket).is_some();
        if taken {
            *after = 2;
        }
        !taken
    });
    let next = pictures.next().map(|(ticket, _)| ticket);
    if next == panels.next {
        panels.next_frames = panels.next_frames.saturating_add(1);
    } else {
        panels.next = next;
        panels.next_frames = 0;
    }
    let bare_next = next.is_some_and(|ticket| panels.bare.contains(&ticket));
    panels.after > 0 || (bare_next && panels.next_frames >= 2)
}

/// Hands the pictures asked since the last frame to the game, and keeps a
/// copy of what became of the latest ones, for `live.json`.
///
/// Holds back queued picture requests while any live asset reload, character
/// command, watcher stability burst, or level redraw is still pending so
/// `reload` + `shot view` in the same `inbox.txt` batch always captures the
/// post-reload frame.
pub(crate) fn hand_over(
    mut state: ResMut<EditorState>,
    mut pictures: ResMut<Pictures>,
    watcher: Option<Res<crate::watch::AssetWatcher>>,
    char_state: Option<Res<crate::character::CharacterState>>,
) {
    let state = &mut *state;
    let reload_pending = state.manual_reload_requested
        || state.force_redraw
        || !state.pending_char_commands.is_empty()
        || (!state.character_mode && state.built != state.editor.changes())
        || watcher.as_ref().is_some_and(|w| w.is_settling())
        || char_state
            .as_ref()
            .is_some_and(|c| c.is_busy() || !c.initial_entities_bound);
    if !reload_pending {
        for asked in state.pictures_asked.drain(..) {
            let ticket = pictures.ask(asked.request);
            *(asked.ticket.lock()).unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(ticket);
            if asked.bare {
                state.panels.bare.push(ticket);
            }
            if asked.quit {
                state.quit_after_picture = Some(ticket);
            }
        }
    }
    let finished = pictures.finished();
    if state.pictures_finished != finished {
        state.pictures_finished = finished;
        state.pictures = pictures.latest();
    }
}

/// How long `--shot` waits, once its picture is taken, for its file and
/// then for the other files being written, such as a film's frames.
const WRITE_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Quits once the picture of `--shot` is written and no other file is being
/// written, with a failure when it could not be written. A frame that Bevy
/// never captures and never drops would leave the picture with no outcome,
/// so the wait after the picture is taken has a limit.
pub(crate) fn quit_when_written(
    state: Res<EditorState>,
    pictures: Res<Pictures>,
    mut exit: MessageWriter<AppExit>,
    mut taken: Local<Option<std::time::Instant>>,
) {
    let Some(ticket) = state.quit_after_picture else {
        return;
    };
    if pictures.taken(ticket).is_none() {
        return;
    }
    let since = *taken.get_or_insert_with(std::time::Instant::now);
    let late = since.elapsed() > WRITE_LIMIT;
    let Some(outcome) = pictures.outcome(ticket) else {
        if late {
            error!(target: "studio", "--shot: the picture was not written within {} s", WRITE_LIMIT.as_secs());
            exit.write(AppExit::error());
        }
        return;
    };
    if pictures.writing() && !late {
        return;
    }
    exit.write(match outcome.error {
        None => AppExit::Success,
        Some(_) => AppExit::error(),
    });
}
