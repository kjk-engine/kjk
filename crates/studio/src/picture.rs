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
