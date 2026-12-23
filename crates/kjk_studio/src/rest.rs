//! A headless Studio rests while it has nothing to do. It would otherwise
//! draw its view up to 60 times a second for no one, at the full settings
//! its pictures are taken with, and every Studio on the machine would share
//! the graphics card with the others' idle frames.
//!
//! While it rests, the scene's camera draws nothing and each frame waits up
//! to `TICK`, ending the wait early once the agent link's inbox has
//! commands. The editor and the game still run every frame, so the
//! watcher, the agent link and work in the background go on. A rest begins
//! `AFTER` the last work: a command answered, an edit, a picture, a redo, a
//! change of the area's files, or pipelines compiling. The rest
//! ends in the frame work arrives, so a picture asked is drawn and settles
//! as it would without the rest. A Studio with a window never rests.
//!
//! A running bake is no work of the view's: the bake is a program of its own
//! that needs the graphics card and the processor, so the view rests for it.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use kjk_game::scene::FlyCamera;

use crate::state::EditorState;
use crate::ui::UiState;

/// How long after the last work the Studio rests.
const AFTER: Duration = Duration::from_secs(3);

/// The longest a resting frame waits.
const TICK: Duration = Duration::from_millis(100);

/// How often a resting frame looks for the inbox.
const LOOK: Duration = Duration::from_millis(10);

/// Render frames in a row with no pipeline compiling before the Studio may
/// rest, so that a shader saved is compiled at once.
const COMPILED_QUIET: u64 = 30;

/// When the Studio last had work, and what it had answered then.
pub(crate) struct Rest {
    last_work: Instant,
    answered: u64,
    watched: u32,
    /// The cameras the rest turned off, which it turns on again on waking.
    stopped: Vec<Entity>,
}

impl Default for Rest {
    fn default() -> Self {
        Rest {
            last_work: Instant::now(),
            answered: 0,
            watched: 0,
            stopped: Vec::new(),
        }
    }
}

/// Rests a headless Studio that has had no work for `AFTER`, and wakes it
/// in the frame work arrives. Runs last in the frame, so the camera's
/// choice holds for the frame the render world draws next.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rest(
    headless: Res<crate::file::Headless>,
    mut state: ResMut<EditorState>,
    ui: Res<UiState>,
    pictures: Res<console::Pictures>,
    redos: Option<Res<kjk_game::redo::Redos>>,
    compiled: Option<Res<kjk_game::pipelines::Compiled>>,
    warming: Option<Res<kjk_game::pipelines::WarmingUp>>,
    mut cameras: Query<(Entity, &mut Camera), With<FlyCamera>>,
    mut rest: Local<Rest>,
) {
    if !headless.0 {
        return;
    }
    let inbox = ui.link.as_ref().map(|link| link.folder.join("inbox.txt"));
    let answered = ui
        .link
        .as_ref()
        .map_or(0, crate::agent::Link::answered_count);
    let work = state.has_work()
        || pictures.busy()
        || redos.is_some_and(|redos| redos.busy())
        || warming.is_some()
        || compiled.is_some_and(|compiled| compiled.quiet_frames() < COMPILED_QUIET)
        || answered != rest.answered
        || state.watched != rest.watched
        || inbox.as_ref().is_some_and(|inbox| inbox.exists());
    rest.answered = answered;
    rest.watched = state.watched;
    if work {
        rest.last_work = Instant::now();
    }
    let resting = rest.last_work.elapsed() >= AFTER;
    if resting != state.resting {
        state.resting = resting;
        info!(
            target: "studio",
            "{}",
            if resting {
                "resting: no work for 3 s, so the view draws nothing until a command arrives"
            } else {
                "awake: drawing the view again"
            }
        );
    }
    if resting {
        for (entity, mut camera) in &mut cameras {
            if camera.is_active {
                camera.is_active = false;
                rest.stopped.push(entity);
            }
        }
    } else {
        for entity in std::mem::take(&mut rest.stopped) {
            if let Ok((_, mut camera)) = cameras.get_mut(entity) {
                camera.is_active = true;
            }
        }
    }
    if !resting {
        return;
    }
    let until = Instant::now() + TICK;
    while Instant::now() < until {
        if inbox.as_ref().is_some_and(|inbox| inbox.exists()) {
            return;
        }
        std::thread::sleep(LOOK);
    }
}
