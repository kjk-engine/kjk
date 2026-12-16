//! Pictures of the view, asked by the agent link (`shot`, `shot view`) or
//! by the command line (`--shot`).
//!
//! A picture is taken once the view has settled: every pipeline the frame
//! draws with is compiled, and `SETTLE_FRAMES` frames in a row have been
//! drawn so, which also lets the temporal anti-aliasing gather its history
//! at the camera. The file is written on a worker thread under a temporary
//! name and then renamed (`console::write_picture`), so a program that
//! waits for it never reads a picture that is not complete.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bevy::prelude::*;
use bevy::render::render_resource::Extent3d;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};

use crate::state::EditorState;

/// Frames in a row with every pipeline compiled before a picture is taken.
/// In experiment E5 on 402dxn, every frame from the 10th after a camera move
/// differed from the picture after 3 s by no more than two runs of one
/// program differ (a mean of 0.09 per channel, out of 255).
pub(crate) const SETTLE_FRAMES: u32 = 10;

/// A picture asked for and not yet taken.
pub(crate) struct Request {
    /// The file it is written to.
    pub(crate) path: PathBuf,
    /// Whether the panels are left out of it.
    pub(crate) bare: bool,
    /// The size of the frame it is taken at, for a run without a window.
    pub(crate) size: Option<(u32, u32)>,
    /// Whether Studio quits once it is written (`--shot`).
    pub(crate) quit: bool,
    asked: Instant,
    frames: u32,
    settled: u32,
}

impl Request {
    pub(crate) fn new(path: PathBuf, bare: bool, size: Option<(u32, u32)>, quit: bool) -> Self {
        Self {
            path,
            bare,
            size,
            quit,
            asked: Instant::now(),
            frames: 0,
            settled: 0,
        }
    }
}

/// Each picture's file, and its error if it was not written.
type Results = Vec<(PathBuf, Option<String>)>;

/// What became of the pictures taken so far, shared with the threads that
/// write them.
#[derive(Clone, Default)]
pub(crate) struct Written(Arc<Mutex<Results>>);

impl Written {
    fn add(&self, path: PathBuf, error: Option<String>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((path, error));
    }

    /// The pictures written or failed so far, oldest first.
    pub(crate) fn all(&self) -> Results {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The settle test of experiment E5: with `KJK_SHOT_FILM=N`, the first N
/// frames after a picture is asked are also written, as `NAME-f01.png` and
/// so on, to compare with the picture itself.
fn film_frames() -> u32 {
    static FRAMES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *FRAMES.get_or_init(|| {
        std::env::var("KJK_SHOT_FILM")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    })
}

/// A frame of `request`'s film, `NAME-fNN.png` beside its file.
fn film_path(request: &Request) -> PathBuf {
    let stem = request
        .path
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    request
        .path
        .with_file_name(format!("{stem}-f{:02}.png", request.frames))
}

/// Writes the captured frame to `path` on a worker thread, and records the
/// result in `written`.
fn write_on_a_thread(
    path: PathBuf,
    written: Option<Written>,
    asked: Instant,
) -> impl FnMut(On<ScreenshotCaptured>) {
    move |captured: On<ScreenshotCaptured>| {
        let image = captured.image.clone();
        let path = path.clone();
        let written = written.clone();
        std::thread::spawn(move || {
            let result = console::write_picture(&image, &path);
            match &result {
                Ok(()) => info!(
                    target: "studio",
                    "picture: {} written {:.2} s after it was asked",
                    path.display(),
                    asked.elapsed().as_secs_f64()
                ),
                Err(why) => error!(target: "studio", "picture: {}: {why}", path.display()),
            }
            if let Some(written) = written {
                written.add(path, result.err());
            }
        });
    }
}

/// Takes the picture asked for (`EditorState::picture`) once the view has
/// settled. A run without a window draws into an image
/// (`console::CaptureTarget::Image`), and the picture is taken of that
/// image, after it is brought to the size asked for.
pub(crate) fn take(
    mut commands: Commands,
    mut state: ResMut<EditorState>,
    headless: Res<crate::file::Headless>,
    target: Option<Res<console::CaptureTarget>>,
    compiled: Option<Res<kjk_game::pipelines::Compiled>>,
    mut images: ResMut<Assets<Image>>,
) {
    state.picture_hide = state.picture_hide.saturating_sub(1);
    let Some(mut request) = state.picture.take() else {
        return;
    };
    let screenshot = match target.as_deref() {
        Some(console::CaptureTarget::Image(image)) if headless.0 => {
            if let Some((width, height)) = request.size
                && let Some(mut frame) = images.get_mut(image)
                && (frame.width(), frame.height()) != (width, height)
            {
                frame.resize(Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                });
                request.settled = 0;
            }
            Screenshot::image(image.clone())
        }
        _ if headless.0 => {
            state.say("shot: this run has no window or image to picture");
            return;
        }
        _ => Screenshot::primary_window(),
    };
    request.frames += 1;
    let ready = compiled
        .as_deref()
        .is_none_or(|compiled| compiled.quiet() && compiled.passes_ready());
    request.settled = if ready { request.settled + 1 } else { 0 };
    // A film of the settle runs to its last frame before the picture. One
    // frame takes one screenshot of a target, so the frame of the picture
    // is not filmed.
    let done = request.settled >= SETTLE_FRAMES && request.frames >= film_frames();
    if !done {
        if request.frames <= film_frames() {
            let path = film_path(&request);
            commands
                .spawn(Screenshot(screenshot.0.clone()))
                .observe(write_on_a_thread(path, None, request.asked));
        }
        state.picture = Some(request);
        return;
    }
    if request.bare {
        // The frame asked for now is the one drawn next, so the panels stay
        // out past it.
        state.picture_hide = 2;
    }
    state.quit_after_picture |= request.quit;
    let written = state.pictures.clone();
    commands.spawn(screenshot).observe(write_on_a_thread(
        request.path,
        Some(written),
        request.asked,
    ));
}

/// Quits once the picture of `--shot` is written, with a failure when it
/// could not be.
pub(crate) fn quit_when_written(state: Res<EditorState>, mut exit: MessageWriter<AppExit>) {
    if !state.quit_after_picture {
        return;
    }
    let Some((_, error)) = state.pictures.all().pop() else {
        return;
    };
    exit.write(match error {
        None => AppExit::Success,
        Some(_) => AppExit::error(),
    });
}
