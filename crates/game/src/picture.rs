//! Takes the pictures asked of the view (`console::Pictures`): the console's
//! `screenshot`, and kjk Studio's agent link and `--shot`.
//!
//! A picture that asks for it (`Settle::View`) is taken once the view has
//! settled. The console's `screenshot` waits for its own settle and asks
//! for the frame it is next (`Settle::Now`). The view is ready when
//! the render world can draw it whole (`lifecycle_view::PictureWait`, as
//! for the loading screen), and the picture is taken after
//! `PICTURE_SETTLED_FRAMES` ready frames in a row, which also lets the
//! temporal anti-aliasing gather its history at the camera. While pipelines
//! are still compiling, as during a shader reload whose last pipelines draw
//! meanwhile, the view is not ready, for at most `PictureWait`'s longest
//! compile. A picture also waits while a redo runs (`redo`). A picture
//! asked while a warm-up runs holds the scene's clock (`Time<Virtual>`)
//! until the warm-up is done, so that it shows the same moment of the
//! scene's animation in every run, however many frames the warm-up took.
//! The file is
//! written on a worker thread
//! (`console::Pictures::writer`). A picture taken because a wait ran out
//! carries a note that says so (`console::Outcome::note`).

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::render_resource::Extent3d;
use bevy::render::view::screenshot::Screenshot;
use bevy::window::PrimaryWindow;
use console::{CaptureTarget, GameClock, Pictures, Settle};

use crate::lifecycle_view::PictureWait;
use crate::warmup::{Compiled, Warmup};

/// Ready frames in a row before a picture is taken. On 402dxn at 1920x1080,
/// in two headless Studios that each filmed the 60 frames after a camera
/// move, every frame from the 8th on differed from a picture taken 3 s
/// later by no more than two runs of one program differ (a mean of about
/// 0.1 per channel, out of 255). The first frame differed by 0.26.
const PICTURE_SETTLED_FRAMES: u32 = 10;

pub(crate) struct PicturePlugin;

impl Plugin for PicturePlugin {
    fn build(&self, app: &mut App) {
        // The system holds the images for writing, so it runs only while a
        // picture is asked, and other systems that use the images run beside
        // it the rest of the time.
        app.init_resource::<HeldClock>().add_systems(
            Update,
            (
                take.after(console::ConsoleQueue)
                    .run_if(|pictures: Res<Pictures>| pictures.next().is_some()),
                release_clock.run_if(|pictures: Res<Pictures>| pictures.next().is_none()),
            ),
        );
    }
}

/// Whether a picture holds the scene's clock while a warm-up runs
/// (`take`).
#[derive(Resource, Default)]
struct HeldClock(bool);

/// Lets the scene's clock go on when no picture is asked any more while it
/// is held.
fn release_clock(mut held: ResMut<HeldClock>, mut time: ResMut<Time<Virtual>>) {
    if held.0 {
        time.unpause();
        held.0 = false;
    }
}

/// The picture being waited for.
#[derive(Default)]
struct Waiting {
    ticket: Option<u64>,
    wait: Option<PictureWait>,
    /// Frames since it was asked, and ready frames in a row.
    frames: u32,
    settled: u32,
}

/// With `KJK_SHOT_FILM=N`, the first N frames after a picture is asked are
/// also written, as `NAME-f01.png` and so on, to test the settle again by
/// comparing them with the picture.
fn film_frames() -> u32 {
    static FRAMES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *FRAMES.get_or_init(|| {
        std::env::var("KJK_SHOT_FILM")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    })
}

/// The `frame`th frame of the film of the picture at `path`, beside it.
fn film_path(path: &std::path::Path, frame: u32) -> PathBuf {
    let stem = path
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    path.with_file_name(format!("{stem}-f{frame:02}.png"))
}

/// What a picture of a settled view waits for: the warm-up, the pipelines
/// being compiled, and the redos (`redo`).
type Waits<'w> = (
    Option<Res<'w, Warmup>>,
    Option<Res<'w, Compiled>>,
    Option<Res<'w, crate::redo::Redos>>,
);

/// Takes the next picture asked once the view has settled. A run without a
/// window draws into an image (`CaptureTarget::Image`), which is first
/// brought to the size asked for.
#[allow(clippy::too_many_arguments)]
fn take(
    mut commands: Commands,
    mut pictures: ResMut<Pictures>,
    target: Option<Res<CaptureTarget>>,
    window: Query<(), With<PrimaryWindow>>,
    (warmup, compiled, redos): Waits<'_>,
    mut images: ResMut<Assets<Image>>,
    clock: Res<GameClock>,
    (mut time, mut held): (ResMut<Time<Virtual>>, ResMut<HeldClock>),
    mut waiting: Local<Waiting>,
) {
    let compiled = compiled.as_deref();
    let Some((ticket, request)) = pictures.next() else {
        return;
    };
    if waiting.ticket != Some(ticket) {
        *waiting = Waiting {
            ticket: Some(ticket),
            wait: Some(PictureWait::begin(compiled)),
            ..Waiting::default()
        };
    }
    let (path, of, size, settle) = (
        request.path.clone(),
        request.of.clone(),
        request.size,
        request.settle,
    );
    let screenshot = match (of, target.as_deref()) {
        (Some(image), _) => Screenshot::image(image),
        (None, Some(CaptureTarget::Image(image))) => {
            if let Some((width, height)) = size
                && let Some(mut frame) = images.get_mut(image)
                && (frame.width(), frame.height()) != (width, height)
            {
                frame.resize(Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                });
                waiting.wait = Some(PictureWait::begin(compiled));
                waiting.settled = 0;
            }
            Screenshot::image(image.clone())
        }
        (None, Some(CaptureTarget::PrimaryWindow)) => Screenshot::primary_window(),
        (None, None) if !window.is_empty() => Screenshot::primary_window(),
        (None, None) => {
            pictures.refuse("this run has no window or image to picture".to_string());
            return;
        }
    };
    // The console's screenshot waited for its own settle before it asked.
    if settle == Settle::Now {
        if let Some(writer) = pictures.take_next(clock.0, None) {
            commands.spawn(screenshot).observe(writer);
        }
        return;
    }
    waiting.frames += 1;
    // The scene's clock stands still while a warm-up runs, and goes on once
    // it is done. A clock that was already held is left as it is.
    if warmup.is_some() && !time.is_paused() {
        time.pause();
        held.0 = true;
    } else if warmup.is_none() && held.0 {
        time.unpause();
        held.0 = false;
    }
    // A shader reload compiles pipelines while their last versions draw, so
    // the view looks settled. A picture waits for them up to the longest
    // compile, not only the loading screen's shorter wait.
    let reloading = compiled.is_some_and(|compiled| compiled.waiting() > 0)
        && !(waiting.wait.as_ref()).is_some_and(PictureWait::compile_timed_out);
    // A redo asked or running changes the view once it is done (`redo`).
    let redoing = redos.is_some_and(|redos| redos.busy());
    let ready = !reloading
        && !redoing
        && (waiting.wait.as_mut()).is_none_or(|wait| wait.ready(compiled, warmup.is_some()));
    waiting.settled = if ready { waiting.settled + 1 } else { 0 };
    // A film of the settle runs to its last frame before the picture. One
    // frame takes one screenshot of a target, so the frame of the picture
    // is not filmed.
    let film = film_frames();
    if waiting.settled < PICTURE_SETTLED_FRAMES || waiting.frames < film {
        if waiting.frames <= film {
            let writer =
                pictures.writer(film_path(&path, waiting.frames), None, None, Settle::View);
            commands.spawn(screenshot).observe(writer);
        }
        return;
    }
    // A wait that ran out takes the picture all the same, with a note that
    // says so.
    let note = compiled
        .filter(|compiled| warmup.is_some() || compiled.waiting() > 0 || !compiled.passes_ready())
        .map(|compiled| {
            format!(
                "taken after {:.0} s with {} pipelines still compiling",
                (waiting.wait.as_ref()).map_or(0.0, PictureWait::waited),
                compiled.waiting()
            )
        });
    if held.0 {
        time.unpause();
        held.0 = false;
    }
    if let Some(writer) = pictures.take_next(clock.0, note) {
        commands.spawn(screenshot).observe(writer);
    }
}
