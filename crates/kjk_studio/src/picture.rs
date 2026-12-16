//! kjk Studio's pictures of the view, asked by the agent link (`shot`,
//! `shot view`) or by the command line (`--shot`). The game takes and writes
//! them (`console::Pictures`), each once the view has settled.

use bevy::prelude::*;
use console::Pictures;

use crate::state::EditorState;

/// Hands the pictures asked since the last frame to the game, and keeps a
/// copy of what became of the latest ones, for `live.json`.
pub(crate) fn hand_over(mut state: ResMut<EditorState>, mut pictures: ResMut<Pictures>) {
    let state = &mut *state;
    for (request, quit) in state.pictures_asked.drain(..) {
        let ticket = pictures.ask(request);
        if quit {
            state.quit_after_picture = Some(ticket);
        }
    }
    let finished = pictures.finished();
    if state.pictures_finished != finished {
        state.pictures_finished = finished;
        state.pictures = pictures.latest();
    }
}

/// Quits once the picture of `--shot` is written and no other file is being
/// written, with a failure when it could not be written.
pub(crate) fn quit_when_written(
    state: Res<EditorState>,
    pictures: Res<Pictures>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(ticket) = state.quit_after_picture else {
        return;
    };
    let Some(outcome) = pictures.outcome(ticket) else {
        return;
    };
    if pictures.writing() {
        return;
    }
    exit.write(match outcome.error {
        None => AppExit::Success,
        Some(_) => AppExit::error(),
    });
}
