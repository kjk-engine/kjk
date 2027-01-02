//! The command queue that scripts drive the runtime with (`kjk --cmds '…'`).
//!
//! Commands run one at a time, and each one finishes only when what it
//! promises is true: a wait has elapsed, a screenshot file exists, a dump is
//! written. A command that cannot keep its promise ends the run with an
//! error instead of letting the next one start.
//!
//! A screenshot or a film waits until the renderer has no pipelines left to
//! compile: shaders compile in the background, and a frame captured before
//! they finish shows nothing of the scene.

mod gpu_times;
mod path;
mod picture;
#[cfg(feature = "probes")]
pub mod probes;
mod rain;
mod script;
mod video;
mod vitals;

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bevy::app::{AppExit, MainScheduleOrder};
use bevy::prelude::*;
use bevy::render::render_resource::{CachedPipelineState, Extent3d, PipelineCache};
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::render::{Render, RenderApp, RenderSystems};

pub use path::{CameraPath, PathKey};
pub use picture::{Outcome, PictureRequest, Pictures, Settle, save_picture, write_picture};
pub use rain::RainRamp;
pub use script::{
    CameraPose, Command, Frames, ParseError, Video, WaitFor, parse, parse_with_edits,
};
pub use video::AUDIO;
pub use vitals::{
    FrameEnd, FrameStart, Memory, RecentFrames, Spread, frames_spanning, memory, recent_frames,
};

/// Frames in a row with no pipeline waiting before a screenshot is taken
/// or a film starts.
const SETTLED_FRAMES: u32 = 3;
/// How long a screenshot or a film waits for pipelines, then for a
/// captured frame.
const PIPELINE_LIMIT: Duration = Duration::from_secs(60);
const CAPTURE_LIMIT: Duration = Duration::from_secs(10);

/// Where a run writes its files (screenshots, dumps).
#[derive(Resource, Clone, Debug)]
pub struct RunFolder(pub PathBuf);

/// What `screenshot` captures: the window, or the image a headless run
/// renders into.
#[derive(Resource, Clone, Debug)]
pub enum CaptureTarget {
    PrimaryWindow,
    Image(Handle<Image>),
}

/// Images other than the frame that `screenshot NAME IMAGE` captures, by
/// name. The UI catalogue names its virtual screen `screen`.
#[derive(Resource, Clone, Debug, Default)]
pub struct Captures(pub BTreeMap<String, Handle<Image>>);

/// Facts other plugins publish for `dump` (render adapter, mode, …), and
/// whether a dump is due (`DumpDue`, mirrored): facts that change every
/// frame are worth building only then (`wanted`).
#[derive(Resource, Debug)]
pub struct DumpFacts(pub BTreeMap<String, serde_json::Value>, bool);

impl Default for DumpFacts {
    fn default() -> DumpFacts {
        DumpFacts(BTreeMap::new(), true)
    }
}

impl DumpFacts {
    /// Whether a dump may be written before these facts are next published:
    /// a fact a system writes every frame is built only then.
    pub fn wanted(&self) -> bool {
        self.1
    }
}

/// The condition of a system that only writes facts, for systems in `PostUpdate` and later. It does
/// not run in a frame without a dump ([`DumpDue`]).
pub fn dump_is_due(due: Option<Res<DumpDue>>) -> bool {
    due.is_some_and(|due| due.0)
}

/// The same for systems that run before ([`DumpFacts::wanted`]).
pub fn facts_are_wanted(facts: Option<Res<DumpFacts>>) -> bool {
    facts.is_some_and(|facts| facts.wanted())
}

/// Whether the next frame's `Update` may write a dump: facts costly to
/// publish every frame (the sim's hash) are published only then. True
/// until the queue has run once, so a dump on the first frame has them.
#[derive(Resource, Debug)]
pub struct DumpDue(pub bool);

impl Default for DumpDue {
    fn default() -> DumpDue {
        DumpDue(true)
    }
}

/// Whether a headless run's frame stands for a minimized window (`size 0 0`).
/// A minimized window on Windows is 0 by 0 pixels, and every camera drawing
/// to it is sized 0 by 0. A headless run's image cannot be 0 by 0, so the
/// cameras drawing the image are sized 0 by 0 instead (`scene`).
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameMinimized(pub bool);

/// Animation time held fixed by `anim <seconds>`; `None` runs with the clock.
#[derive(Resource, Default, Debug)]
pub struct AnimationTime(pub Option<f32>);

#[derive(Resource, Default, Debug)]
pub struct HeldTick(pub Option<u64>);

#[derive(Resource, Default, Debug)]
pub struct WorldTick(pub Option<u64>);

/// The game's time the view shows (ms), once there is a game: what `clip`
/// stamps its frames with, on the clock of the run's sound.
#[derive(Resource, Default, Debug)]
pub struct GameClock(pub Option<f64>);

/// Where the run's `audio.wav` takes up the game's clock. Each mark is a
/// game time (ms) and the second of the file that time is at. The first
/// mark is where the capture began. A later mark is where the game's clock
/// jumped, such as when a save was loaded in the middle of the run.
#[derive(Resource, Default, Debug, Clone)]
pub struct AudioMarks(pub Vec<(f64, f64)>);

impl AudioMarks {
    /// The second of `audio.wav` that the game's time `ms` is at. Without
    /// marks the file is taken to start at the game's 0 ms.
    pub fn file_seconds(&self, ms: f64) -> f64 {
        let mark = self.0.iter().rev().find(|(at, _)| *at <= ms);
        mark.or(self.0.first()).map_or(ms / 1000.0, |(at, second)| {
            (second + (ms - at) / 1000.0).max(0.0)
        })
    }
}

/// The film clock (seconds), which `path` and `rain` play on: it starts at
/// 0 when either of them runs, starts again at 0 on a film's first frame,
/// and moves with the game's time. `None` while neither plays.
#[derive(Resource, Default, Debug)]
pub struct Timeline(pub Option<f64>);

/// The path `path` set the camera on, if any.
#[derive(Resource, Default, Debug)]
pub struct PathPlaying(pub Option<CameraPath>);

/// The rain `rain` set, if any. While there is one, it alone sets how hard
/// it rains in an area whose look file has a weather profile, whatever the
/// weather's roll gives.
#[derive(Resource, Default, Debug)]
pub struct RainSet(pub Option<RainRamp>);

/// A lightning flash a script asked for, which the storm starts once the
/// film clock reaches its time (at once for a time of 0), and then clears.
#[derive(Resource, Default, Debug)]
pub struct LightningAsked(pub Option<LightningStrike>);

/// A flash's clip (1 to 3), how far its light stands off the controlled
/// character along X and Y (metres), and when it strikes on the film clock
/// (`Timeline`, seconds; 0 for at once).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightningStrike {
    pub clip: u8,
    pub aside: [f32; 2],
    pub at: f32,
}

impl LightningStrike {
    /// Whether it strikes now, with the film clock at `clock`.
    pub fn due(&self, clock: Option<f64>) -> bool {
        self.at <= 0.0 || clock.is_some_and(|clock| clock >= f64::from(self.at))
    }
}

/// A camera placement the scene applies on its next frame, then clears.
#[derive(Resource, Default, Debug)]
pub struct CameraRequest(pub Option<CameraPose>);

/// The way toward the area's first sun (game space) that a script asked for.
#[derive(Resource, Debug)]
pub struct SunRequest(pub [f32; 3]);

/// States other plugins publish for `wait <state>` (`world`, `loading`).
#[derive(Resource, Default, Debug)]
pub struct States(pub BTreeMap<String, bool>);

/// A `module` command's install, for the host to take (`pending`), and
/// why it failed, if it did.
#[derive(Resource, Default, Debug)]
pub struct ModuleRequest {
    pub pending: Option<(String, Option<String>)>,
    pub failed: Option<String>,
}

/// While true, the script waits: a run whose session loads behind its
/// window (`kjk play`) starts its script once the session is in, so a
/// script's frames are the game's, as when the window opened on it.
#[derive(Resource, Default, Debug)]
pub struct Hold(pub bool);

/// Where the console's queue runs: what takes its requests runs after.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConsoleQueue;

/// `ui` commands for the game's screens to take, oldest first.
#[derive(Resource, Default, Debug)]
pub struct UiRequests(pub Vec<Vec<String>>);

/// `vfx` commands for the view to play, oldest first.
#[derive(Resource, Default, Debug)]
pub struct VfxRequests(pub Vec<Vec<String>>);

/// Lines for the console's table of commands to run (`Command::Line`),
/// oldest first.
#[derive(Resource, Default, Debug)]
pub struct LineRequests(pub Vec<String>);

/// Pending toggles or explicit states from `net_graph` console commands.
#[derive(Resource, Default)]
pub struct NetGraphRequests(pub Vec<Option<bool>>);

/// `edit` commands for the level editor to take, oldest first.
#[derive(Resource, Default, Debug)]
pub struct EditRequests(pub Vec<Vec<String>>);

/// How long `wait <state>` and `module` wait.
const STATE_LIMIT: Duration = Duration::from_secs(120);

/// The render world's pipeline counts, published every frame.
#[derive(Resource, Clone, Default)]
struct Pipelines {
    waiting: Arc<AtomicUsize>,
    failed: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
}

/// Commands given while the run goes on, which join the end of its script
/// (the catalogue's bridge, `console LINE`).
#[derive(Resource, Default, Debug)]
pub struct Appended(pub Vec<Command>);

pub struct ConsolePlugin {
    pub commands: Vec<Command>,
    pub exit_when_done: bool,
}

impl Plugin for ConsolePlugin {
    fn build(&self, app: &mut App) {
        let pipelines = Pipelines::default();
        app.insert_resource(Queue {
            pending: self.commands.iter().cloned().collect(),
            exit_when_done: self.exit_when_done,
            active: None,
            frame: 0,
            started: Instant::now(),
            settled: 0,
            finished: None,
            clip: None,
            rolling: None,
        })
        .insert_resource(pipelines.clone())
        .init_resource::<DumpFacts>()
        .init_resource::<Captures>()
        .init_resource::<Pictures>()
        .init_resource::<Appended>()
        .init_resource::<CameraRequest>()
        .init_resource::<Timeline>()
        .init_resource::<PathPlaying>()
        .init_resource::<RainSet>()
        .init_resource::<LightningAsked>()
        .insert_resource(AnimationTime(
            std::env::var("KJK_ANIM_HOLD")
                .ok()
                .and_then(|value| value.trim().parse::<f32>().ok()),
        ))
        .init_resource::<HeldTick>()
        .init_resource::<WorldTick>()
        .init_resource::<FrameMinimized>()
        .init_resource::<GameClock>()
        .init_resource::<AudioMarks>()
        .init_resource::<States>()
        .init_resource::<ModuleRequest>()
        .init_resource::<UiRequests>()
        .init_resource::<VfxRequests>()
        .init_resource::<LineRequests>()
        .init_resource::<NetGraphRequests>()
        .init_resource::<EditRequests>()
        .init_resource::<DumpDue>()
        .init_resource::<Hold>()
        .init_resource::<vitals::FrameTimes>()
        .init_resource::<vitals::MainTimes>()
        .add_systems(First, vitals::time_frames)
        .add_systems(vitals::FrameStart, vitals::main_started)
        .add_systems(
            vitals::FrameEnd,
            (vitals::main_ended, vitals::census).chain(),
        )
        .add_systems(
            Update,
            (vitals::publish, run_queue, follow_path, dump_due)
                .chain()
                .in_set(ConsoleQueue)
                .run_if(|hold: Res<Hold>| !hold.0),
        );
        let mut order = app.world_mut().resource_mut::<MainScheduleOrder>();
        order.insert_before(First, vitals::FrameStart);
        order.insert_after(Last, vitals::FrameEnd);
        if gpu_times::wanted() {
            app.add_plugins(gpu_times::GpuTimesPlugin);
        }
        let render_times = vitals::RenderTimes::default();
        app.insert_resource(render_times.clone());
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .insert_resource(pipelines)
                .insert_resource(render_times)
                .add_systems(
                    Render,
                    (
                        vitals::render_started.in_set(RenderSystems::ExtractCommands),
                        vitals::graph_started
                            .in_set(RenderSystems::Render)
                            .before(bevy::render::renderer::render_system),
                        vitals::graph_ended
                            .in_set(RenderSystems::Render)
                            .after(bevy::render::renderer::render_system),
                        (
                            count_pipelines,
                            vitals::render_views,
                            vitals::count_gpu_objects,
                        )
                            .in_set(RenderSystems::Cleanup),
                        vitals::render_ended.in_set(RenderSystems::PostCleanup),
                    ),
                );
        }
    }
}

fn count_pipelines(cache: Res<PipelineCache>, pipelines: Res<Pipelines>) {
    let failed = cache
        .pipelines()
        .filter(|pipeline| matches!(pipeline.state, CachedPipelineState::Err(_)))
        .count();
    pipelines
        .waiting
        .store(cache.waiting_pipelines().count(), Ordering::Release);
    pipelines.failed.store(failed, Ordering::Release);
    pipelines
        .total
        .store(cache.pipelines().count(), Ordering::Release);
}

#[derive(Resource)]
struct Queue {
    pending: VecDeque<Command>,
    exit_when_done: bool,
    active: Option<Active>,
    frame: u64,
    started: Instant,
    /// Frames in a row with no pipeline waiting.
    settled: u32,
    /// When the script ran out of commands, or reached `quit`, and began to
    /// wait for the pictures being written.
    finished: Option<Instant>,
    /// A clip being made: the game's time it started, and each screenshot's
    /// since.
    clip: Option<(f64, Vec<f64>)>,
    /// A `roll` filming while the script goes on.
    rolling: Option<Rolling>,
}

struct Active {
    command: Command,
    since: Instant,
    since_frame: u64,
    /// For a screenshot: its ticket (`Pictures::ask`), and when it was
    /// asked, in the frame it is taken.
    picture: Option<u64>,
    taken_at: Option<Instant>,
    /// For a video: `ffmpeg` at work.
    making: Option<std::thread::JoinHandle<Result<bool, String>>>,
    /// For a film: its frames so far.
    recording: Option<Recording>,
    /// For a `cut`, or a film on its own clock that has all its frames:
    /// the roll it ends.
    rolled: Option<Rolling>,
}

/// A `film`'s frames: when it started, each frame's ms since, and the
/// thread that writes them.
struct Recording {
    started: Instant,
    times: Vec<u128>,
    /// Each frame with its number: the graphics card may hand back two
    /// frames in another order than the one they were asked for in.
    frames: std::sync::mpsc::SyncSender<(usize, Image)>,
    /// Frames written so far, and the size of the first.
    written: Arc<AtomicUsize>,
    size: Arc<std::sync::Mutex<Option<UVec2>>>,
    /// The first frame that could not be converted or written.
    failed: Arc<std::sync::Mutex<Option<String>>>,
}

/// The most frames a film holds in memory before they are written. A
/// frame captured beyond them waits until one is written, so a long film
/// never fills the memory (a 1080p frame is about 8 MB).
const QUEUED_FRAMES: usize = 8;

/// A film on its own clock, filming every frame from the one after it
/// started: a `roll` while the script goes on, or a `film … FPS`, which is
/// a roll that stops at its count of frames.
struct Rolling {
    name: String,
    fps: u32,
    /// A film's count of frames; a roll has none and films until `cut`.
    until: Option<u32>,
    stepped: Stepped,
}

impl Rolling {
    /// Starts the game's time moving one frame's share of a second a frame
    /// (`step`), from the next frame on.
    fn start(
        step: &mut bevy::time::TimeUpdateStrategy,
        folder: &std::path::Path,
        name: &str,
        fps: u32,
        until: Option<u32>,
    ) -> Self {
        *step = bevy::time::TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(
            1.0 / f64::from(fps),
        ));
        Self {
            name: name.to_string(),
            fps,
            until,
            stepped: Stepped {
                recording: Recording::new(folder.join(format!("{name}.rgb"))),
                shot: 0,
                progress: (0, Instant::now()),
            },
        }
    }
}

/// A rolling film's frames so far.
struct Stepped {
    recording: Recording,
    /// Frames asked for so far.
    shot: u32,
    /// The frames written when that count last changed, and when.
    progress: (usize, Instant),
}

impl Stepped {
    /// Whether every frame asked for is written, and then `<name>.txt`
    /// in `folder` with them (the frame size, then each frame's moment in
    /// ms): `Ok(false)` while frames are still being written, or why the
    /// film failed (a frame or the list not written, or no frame written
    /// for 30 s). Both `film … FPS` and `cut` end this way.
    fn finished(&mut self, folder: &std::path::Path, name: &str) -> Result<bool, String> {
        let recording = &self.recording;
        let written = recording.written.load(Ordering::Acquire);
        if written != self.progress.0 {
            self.progress = (written, Instant::now());
        }
        if let Some(why) = recording.failure() {
            return Err(why);
        }
        if written < recording.times.len() {
            return if self.progress.1.elapsed() > CAPTURE_LIMIT * 3 {
                Err("no frame was written for 30 s".into())
            } else {
                Ok(false)
            };
        }
        let size = recording.size.lock().expect("the recording's size");
        let size = size.map_or(String::from("0x0"), |s| format!("{}x{}", s.x, s.y));
        let times: Vec<String> = recording.times.iter().map(u128::to_string).collect();
        let path = folder.join(format!("{name}.txt"));
        let text = format!("{size}\n{}\n", times.join("\n"));
        std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(true)
    }
}

impl Recording {
    /// A recording whose frames go to `path` as raw RGB, one after another,
    /// on a thread of its own (encoding a frame takes longer than one).
    fn new(path: PathBuf) -> Recording {
        let (frames, incoming) = std::sync::mpsc::sync_channel::<(usize, Image)>(QUEUED_FRAMES);
        let written = Arc::new(AtomicUsize::new(0));
        let size = Arc::new(std::sync::Mutex::new(None));
        let failed = Arc::new(std::sync::Mutex::new(None));
        let (count, first, failure) = (written.clone(), size.clone(), failed.clone());
        std::thread::spawn(move || {
            use std::io::Write as _;
            let fail = |why: String| {
                error!(target: "console", "{}: {why}", path.display());
                failure
                    .lock()
                    .expect("the recording's failure")
                    .get_or_insert(why);
            };
            let mut file = match std::fs::File::create(&path) {
                Ok(file) => Some(std::io::BufWriter::new(file)),
                Err(error) => {
                    fail(error.to_string());
                    None
                }
            };
            for (at, image) in in_order(incoming) {
                if let Some(out) = file.as_mut() {
                    match image.try_into_dynamic() {
                        Ok(image) => {
                            let rgb = image.to_rgb8();
                            first
                                .lock()
                                .expect("the recording's size")
                                .get_or_insert(UVec2::new(rgb.width(), rgb.height()));
                            if let Err(error) = out.write_all(rgb.as_raw()) {
                                fail(error.to_string());
                                file = None;
                            }
                        }
                        Err(error) => {
                            fail(format!("frame {at} could not be converted: {error}"));
                            file = None;
                        }
                    }
                }
                count.fetch_add(1, Ordering::Release);
            }
            if let Some(mut out) = file
                && let Err(error) = out.flush()
            {
                fail(error.to_string());
            }
        });
        Recording {
            started: Instant::now(),
            times: Vec::new(),
            frames,
            written,
            size,
            failed,
        }
    }

    /// Asks for the next frame, which the film shows at `ms`.
    fn shoot(&mut self, commands: &mut Commands, target: &CaptureTarget, ms: u128) {
        let (at, frames) = (self.times.len(), self.frames.clone());
        commands
            .spawn(screenshot(target))
            .observe(move |captured: On<ScreenshotCaptured>| {
                let _ = frames.send((at, captured.image.clone()));
            });
        self.times.push(ms);
    }

    /// Why the film failed, once a frame could not be converted or written.
    fn failure(&self) -> Option<String> {
        self.failed.lock().expect("the recording's failure").clone()
    }
}

/// The numbered items of `incoming` by their number, from 0. One that comes
/// too early waits for those before it.
fn in_order<T>(incoming: impl IntoIterator<Item = (usize, T)>) -> impl Iterator<Item = (usize, T)> {
    let mut incoming = incoming.into_iter();
    let mut early = std::collections::BTreeMap::new();
    (0..).map_while(move |next| {
        while !early.contains_key(&next) {
            let (at, item) = incoming.next()?;
            early.insert(at, item);
        }
        early.remove(&next).map(|item| (next, item))
    })
}

/// The screenshot of `target`'s next frame.
fn screenshot(target: &CaptureTarget) -> Screenshot {
    match target {
        CaptureTarget::PrimaryWindow => Screenshot::primary_window(),
        CaptureTarget::Image(handle) => Screenshot::image(handle.clone()),
    }
}

/// After the queue ran: a dump starts next frame when nothing is active
/// and a dump is next.
fn dump_due(queue: Res<Queue>, mut due: ResMut<DumpDue>, mut facts: ResMut<DumpFacts>) {
    let awaiting = matches!(
        queue.active.as_ref().map(|a| &a.command),
        Some(Command::Await { .. })
    ) || matches!(queue.pending.front(), Some(Command::Await { .. }));
    due.0 = awaiting
        || (queue.active.is_none() && matches!(queue.pending.front(), Some(Command::Dump(_))));
    facts.1 = due.0;
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn run_queue(
    mut queue: ResMut<Queue>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
    folder: Res<RunFolder>,
    (target, captures): (Option<Res<CaptureTarget>>, Res<Captures>),
    mut facts: ResMut<DumpFacts>,
    mut camera: ResMut<CameraRequest>,
    (mut animation, mut held, world_tick): (
        ResMut<AnimationTime>,
        ResMut<HeldTick>,
        Res<WorldTick>,
    ),
    (pipelines, states, mut pictures): (Res<Pipelines>, Res<States>, ResMut<Pictures>),
    (mut module, mut screens, mut visuals, mut lines, mut net_graph): (
        ResMut<ModuleRequest>,
        ResMut<UiRequests>,
        ResMut<VfxRequests>,
        ResMut<LineRequests>,
        ResMut<NetGraphRequests>,
    ),
    (clock, marks, mut appended): (Res<GameClock>, Res<AudioMarks>, ResMut<Appended>),
    entities: Query<Entity>,
    (mut images, mut minimized, mut edits): (
        ResMut<Assets<Image>>,
        ResMut<FrameMinimized>,
        ResMut<EditRequests>,
    ),
    (time, mut step, mut timeline, mut path, mut rain, mut lightning): (
        Res<Time>,
        ResMut<bevy::time::TimeUpdateStrategy>,
        ResMut<Timeline>,
        ResMut<PathPlaying>,
        ResMut<RainSet>,
        ResMut<LightningAsked>,
    ),
) {
    if let Some(clock) = &mut timeline.0 {
        *clock += time.delta_secs_f64();
    }
    queue.pending.extend(appended.0.drain(..));
    queue.frame += 1;
    let frame = queue.frame;
    let waiting = pipelines.waiting.load(Ordering::Acquire);
    let failed = pipelines.failed.load(Ordering::Acquire);
    queue.settled = if waiting == 0 { queue.settled + 1 } else { 0 };
    if facts.wanted() {
        facts.0.insert(
            "pipelines".into(),
            serde_json::json!({
                "total": pipelines.total.load(Ordering::Acquire),
                "waiting": waiting,
                "failed": failed,
            }),
        );
    }

    // A roll records every frame from the one after it started, whatever
    // command runs meanwhile, and a film until it has its frames, when the
    // game's time runs with the clock again.
    if let Some(rolling) = &mut queue.rolling
        && let Some(target) = target.as_deref()
        && rolling
            .until
            .is_none_or(|until| rolling.stepped.shot < until)
    {
        let ms = u128::from(rolling.stepped.shot) * 1000 / u128::from(rolling.fps);
        rolling.stepped.recording.shoot(&mut commands, target, ms);
        rolling.stepped.shot += 1;
        if rolling.until == Some(rolling.stepped.shot) {
            *step = bevy::time::TimeUpdateStrategy::Automatic;
        }
    }

    if queue.active.is_none() {
        let Some(command) = queue.pending.pop_front() else {
            // The pictures asked are all written before the run ends, for at
            // most `CAPTURE_LIMIT` three times over: a frame that Bevy never
            // captures would hold the end for ever.
            if queue.exit_when_done {
                let finished = *queue.finished.get_or_insert_with(Instant::now);
                let late = finished.elapsed() > CAPTURE_LIMIT * 3;
                if late && pictures.busy() {
                    warn!(target: "console", "pictures still being written after 30 s; exiting all the same");
                }
                if late || !pictures.busy() {
                    info!(target: "console", "headless script finished; exiting");
                    exit.write(AppExit::Success);
                }
            }
            return;
        };
        info!(target: "console", "start: {command}");
        let mut active = Active {
            command: command.clone(),
            since: Instant::now(),
            since_frame: frame,
            picture: None,
            taken_at: None,
            making: None,
            recording: None,
            rolled: None,
        };
        match &command {
            Command::Screenshot(_)
            | Command::Film(..)
            | Command::FilmFrames { .. }
            | Command::Roll { .. }
                if target.is_none() =>
            {
                fail(&mut exit, &command, "nothing renders in this run");
                return;
            }
            Command::ScreenshotOf(_, of) if !captures.0.contains_key(of) => {
                let named: Vec<&str> = captures.0.keys().map(String::as_str).collect();
                let why = match named[..] {
                    [] => format!("this run has no image {of}, and no other image to capture"),
                    _ => format!("this run has no image {of}; it has {}", named.join(", ")),
                };
                fail(&mut exit, &command, &why);
                return;
            }
            Command::Dump(name) => {
                let path = folder.0.join(format!("{name}.json"));
                let dump = serde_json::json!({
                    "frame": frame,
                    "elapsed_ms": queue.started.elapsed().as_millis() as u64,
                    "entities": entities.iter().count(),
                    "facts": facts.0,
                });
                let text = serde_json::to_string_pretty(&dump).expect("json values serialize");
                if let Err(error) = std::fs::write(&path, text) {
                    fail(&mut exit, &command, &format!("{}: {error}", path.display()));
                    return;
                }
            }
            Command::Quit => {
                // As at the end of a script, the pictures being written are
                // written first, for at most 30 s.
                let waiting = *queue.finished.get_or_insert_with(Instant::now);
                if pictures.busy() && waiting.elapsed() <= CAPTURE_LIMIT * 3 {
                    queue.pending.push_front(command.clone());
                    return;
                }
                info!(target: "console", "done: quit");
                exit.write(AppExit::Success);
                return;
            }
            Command::Crash => panic!("crash requested"),
            Command::Camera(pose) => camera.0 = Some(*pose),
            Command::Sun(way) => commands.insert_resource(SunRequest(*way)),
            Command::Path(playing) => {
                path.0 = playing.clone();
                if playing.is_some() {
                    timeline.0 = Some(0.0);
                } else if rain.0.is_none() {
                    timeline.0 = None;
                }
            }
            Command::Lightning(strike) => lightning.0 = Some(*strike),
            Command::Rain(ramp) => {
                rain.0 = *ramp;
                if ramp.is_some() {
                    // The ramp plays on the clock of a path that plays,
                    // and otherwise on a clock that starts now, whatever an
                    // earlier ramp or film left on it.
                    if path.0.is_some() {
                        timeline.0.get_or_insert(0.0);
                    } else {
                        timeline.0 = Some(0.0);
                    }
                } else if path.0.is_none() {
                    timeline.0 = None;
                }
            }
            Command::Ui(words) => screens.0.push(words.clone()),
            Command::Vfx(words) => visuals.0.push(words.clone()),
            Command::Line(line) => lines.0.push(line.clone()),
            Command::NetGraph(state) => net_graph.0.push(*state),
            Command::Edit(words) => edits.0.push(words.clone()),
            Command::Clip => match clock.0 {
                Some(now) => queue.clip = Some((now, Vec::new())),
                None => {
                    fail(&mut exit, &command, "no game runs here to clip");
                    return;
                }
            },
            Command::Video(video) => {
                let mut video = video.clone();
                if let Frames::Clipped(times) = &mut video.frames {
                    *times = queue.clip.take().map_or(Vec::new(), |(_, times)| times);
                }
                let folder = folder.0.clone();
                let marks = marks.clone();
                queue.active = Some(Active {
                    making: Some(std::thread::spawn(move || {
                        video::make(&folder, &video, &marks)
                    })),
                    ..active
                });
                return;
            }
            Command::Roll { .. } => {
                if queue.rolling.is_some() {
                    fail(
                        &mut exit,
                        &command,
                        "a roll is rolling already: cut it first",
                    );
                    return;
                }
            }
            Command::Cut => {
                let Some(rolling) = queue.rolling.take() else {
                    fail(&mut exit, &command, "no roll is rolling");
                    return;
                };
                *step = bevy::time::TimeUpdateStrategy::Automatic;
                active.rolled = Some(rolling);
            }
            Command::Anim(seconds) => animation.0 = *seconds,
            Command::Tick(tick) => held.0 = *tick,
            Command::Size(width, height) => {
                // A run with a window draws into the window itself, and only
                // the player resizes the window. A headless run draws into an
                // image, which this command resizes.
                let frame = match target.as_deref() {
                    Some(CaptureTarget::Image(handle)) => images.get_mut(handle),
                    _ => None,
                };
                let Some(mut frame) = frame else {
                    fail(
                        &mut exit,
                        &command,
                        "only a headless run's frame can be sized",
                    );
                    return;
                };
                minimized.0 = (*width, *height) == (0, 0);
                if !minimized.0 {
                    frame.resize(Extent3d {
                        width: *width,
                        height: *height,
                        depth_or_array_layers: 1,
                    });
                }
            }
            Command::Module {
                module: name,
                arrival,
                ..
            } => {
                module.pending = Some((name.clone(), arrival.clone()));
                module.failed = None;
            }
            Command::Wait(_)
            | Command::Screenshot(_)
            | Command::ScreenshotOf(..)
            | Command::Film(..)
            | Command::FilmFrames { .. }
            | Command::Until(_)
            | Command::Await { .. }
            | Command::ClipAt(_) => {}
        }
        queue.active = Some(active);
    }

    let queue = &mut *queue;
    let settled = queue.settled;
    let clipping = queue.clip.as_ref().map(|(start, _)| *start);
    let mut clipped = None;
    let active = queue.active.as_mut().expect("set above");
    let finished = match &active.command {
        Command::Wait(WaitFor::Time(duration)) => active.since.elapsed() >= *duration,
        Command::Wait(WaitFor::Frames(frames)) => frame - active.since_frame >= u64::from(*frames),
        Command::Screenshot(name) | Command::ScreenshotOf(name, _) => match active.picture {
            // As before the shared picture module: once no pipeline has
            // waited for `SETTLED_FRAMES` frames, counted across commands,
            // the picture is taken in this frame (`Settle::Now`), so a
            // `clip` renders one frame for each frame it captures.
            None => {
                if settled >= SETTLED_FRAMES {
                    if failed > 0 {
                        warn!(target: "console", "{failed} render pipelines failed to compile");
                    }
                    let of = match &active.command {
                        Command::ScreenshotOf(_, of) => Some(captures.0[of].clone()),
                        _ => None,
                    };
                    active.picture = Some(pictures.ask(PictureRequest {
                        path: folder.0.join(format!("{name}.png")),
                        of,
                        size: None,
                        settle: Settle::Now,
                    }));
                    active.taken_at = Some(Instant::now());
                    clipped = clock.0;
                } else if active.since.elapsed() > PIPELINE_LIMIT {
                    let command = active.command.clone();
                    fail(
                        &mut exit,
                        &command,
                        &format!("{waiting} render pipelines still compiling after 60 s"),
                    );
                }
                false
            }
            Some(ticket) => {
                let asked = active.taken_at.expect("set with the ticket");
                let written = match pictures.outcome(ticket) {
                    None if asked.elapsed() > CAPTURE_LIMIT => {
                        Err("no frame was captured within 10 s".to_string())
                    }
                    None => Ok(false),
                    Some(outcome) => match outcome.error {
                        Some(why) => Err(why),
                        None if !outcome.path.is_file() => {
                            Err(format!("{} was not written", outcome.path.display()))
                        }
                        None => Ok(true),
                    },
                };
                written.unwrap_or_else(|why| {
                    let command = active.command.clone();
                    fail(&mut exit, &command, &why);
                    false
                })
            }
        },
        Command::Dump(_)
        | Command::Anim(_)
        | Command::Sun(_)
        | Command::Clip
        | Command::Ui(_)
        | Command::Vfx(_)
        | Command::Line(_)
        | Command::NetGraph(_)
        | Command::Edit(_)
        | Command::Path(_)
        | Command::Rain(_)
        | Command::Lightning(_)
        | Command::Size(..) => true,
        Command::ClipAt(ms) => match (clipping, clock.0) {
            (Some(start), Some(now)) => now >= start + ms,
            _ => true,
        },
        Command::Video(video) => {
            let made = active
                .making
                .take_if(|making| making.is_finished())
                .map(|making| {
                    making
                        .join()
                        .unwrap_or(Err("ffmpeg's thread panicked".into()))
                });
            match made {
                None => false,
                Some(Ok(true)) => true,
                Some(Ok(false)) => {
                    warn!(target: "console", "no ffmpeg: {}'s frames are kept as they are", video.name);
                    true
                }
                Some(Err(why)) => {
                    let command = active.command.clone();
                    fail(&mut exit, &command, &why);
                    false
                }
            }
        }
        Command::Film(name, duration) => {
            let target = target.as_deref().expect("checked at start");
            match &mut active.recording {
                None if settled >= SETTLED_FRAMES => {
                    active.recording = Some(Recording::new(folder.0.join(format!("{name}.rgb"))));
                    false
                }
                None => {
                    if active.since.elapsed() > PIPELINE_LIMIT {
                        let command = active.command.clone();
                        fail(
                            &mut exit,
                            &command,
                            &format!("{waiting} render pipelines still compiling after 60 s"),
                        );
                    }
                    false
                }
                Some(recording) if recording.started.elapsed() < *duration => {
                    let ms = recording.started.elapsed().as_millis();
                    recording.shoot(&mut commands, target, ms);
                    false
                }
                Some(recording) => {
                    let written = recording.written.load(Ordering::Acquire);
                    if let Some(why) = recording.failure() {
                        let command = active.command.clone();
                        fail(&mut exit, &command, &why);
                        return;
                    }
                    if written >= recording.times.len() {
                        let size = recording.size.lock().expect("the recording's size");
                        let size = size.map_or(String::from("0x0"), |s| format!("{}x{}", s.x, s.y));
                        let times: Vec<String> =
                            recording.times.iter().map(u128::to_string).collect();
                        let path = folder.0.join(format!("{name}.txt"));
                        let text = format!("{size}\n{}\n", times.join("\n"));
                        if let Err(error) = std::fs::write(&path, text) {
                            let command = active.command.clone();
                            fail(&mut exit, &command, &format!("{}: {error}", path.display()));
                            return;
                        }
                        true
                    } else {
                        if recording.started.elapsed() > *duration + CAPTURE_LIMIT * 3 {
                            let command = active.command.clone();
                            fail(&mut exit, &command, "frames were not written within 30 s");
                        }
                        false
                    }
                }
            }
        }
        Command::FilmFrames { name, frames, fps } => {
            if let Some(rolled) = active.rolled.as_mut() {
                match rolled.stepped.finished(&folder.0, &rolled.name) {
                    Ok(done) => done,
                    Err(why) => {
                        let command = active.command.clone();
                        fail(&mut exit, &command, &why);
                        return;
                    }
                }
            } else if let Some(rolling) = &queue.rolling {
                if rolling.stepped.shot >= *frames {
                    active.rolled = queue.rolling.take();
                }
                false
            } else if settled >= SETTLED_FRAMES {
                // The film clock starts here, so `follow_path` puts the
                // camera at the path's start for the first frame filmed.
                timeline.0 = Some(0.0);
                queue.rolling = Some(Rolling::start(
                    &mut step,
                    &folder.0,
                    name,
                    *fps,
                    Some(*frames),
                ));
                false
            } else {
                if active.since.elapsed() > PIPELINE_LIMIT {
                    let command = active.command.clone();
                    fail(
                        &mut exit,
                        &command,
                        &format!("{waiting} render pipelines still compiling after 60 s"),
                    );
                }
                false
            }
        }
        Command::Tick(None) => true,
        Command::Tick(Some(tick)) => {
            if let Some(now) = world_tick.0.filter(|now| now > tick) {
                let command = active.command.clone();
                fail(
                    &mut exit,
                    &command,
                    &format!("the world was at tick {now} already"),
                );
                false
            } else if world_tick.0 == Some(*tick) {
                true
            } else if active.since.elapsed() > STATE_LIMIT {
                let command = active.command.clone();
                fail(
                    &mut exit,
                    &command,
                    "the world did not reach the tick within 120 s",
                );
                false
            } else {
                false
            }
        }
        Command::Until(state) => {
            if states.0.get(state).copied().unwrap_or(false) {
                true
            } else if active.since.elapsed() > STATE_LIMIT {
                let command = active.command.clone();
                fail(&mut exit, &command, "not reached within 120 s");
                false
            } else {
                false
            }
        }
        Command::Await {
            pointer,
            op,
            value,
            limit,
            otherwise,
        } => {
            let root = serde_json::Value::Object(
                facts
                    .0
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            );
            let found = golden::expect::pointer_at(&root, pointer);
            if golden::expect::compare(found, *op, value) {
                true
            } else if active.since.elapsed() <= *limit {
                false
            } else if let Some(words) = otherwise {
                queue.pending.push_front(Command::Ui(words.clone()));
                true
            } else {
                let command = active.command.clone();
                let last = found
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "null".to_string());
                fail(
                    &mut exit,
                    &command,
                    &format!(
                        "timed out after {}ms waiting for {pointer} {} {value} (last: {last})",
                        limit.as_millis(),
                        op.symbol()
                    ),
                );
                false
            }
        }
        Command::Module { wait, .. } => {
            let wait = *wait;
            if let Some(why) = module.failed.take() {
                let command = active.command.clone();
                fail(&mut exit, &command, &why);
                false
            } else if module.pending.is_none()
                && (!wait || states.0.get("world").copied().unwrap_or(false))
            {
                true
            } else if active.since.elapsed() > STATE_LIMIT {
                let command = active.command.clone();
                fail(&mut exit, &command, "the module was not up within 120 s");
                false
            } else {
                false
            }
        }
        Command::Camera(_) => {
            if camera.0.is_none() {
                true
            } else if frame - active.since_frame > 60 {
                let command = active.command.clone();
                fail(
                    &mut exit,
                    &command,
                    "nothing placed the camera within 60 frames",
                );
                false
            } else {
                false
            }
        }
        // As a film, the roll starts once no pipeline has waited for
        // `SETTLED_FRAMES` frames, so its first frames miss nothing that
        // was still compiling.
        Command::Roll { name, fps } if settled >= SETTLED_FRAMES => {
            // A camera path or a rain ramp already playing plays on: the
            // roll leaves their clock alone, and one started after it
            // starts its own (`Command::Path`, `Command::Rain`).
            queue.rolling = Some(Rolling::start(&mut step, &folder.0, name, *fps, None));
            true
        }
        Command::Roll { .. } => {
            if active.since.elapsed() > PIPELINE_LIMIT {
                let command = active.command.clone();
                fail(
                    &mut exit,
                    &command,
                    &format!("{waiting} render pipelines still compiling after 60 s"),
                );
            }
            false
        }
        Command::Cut => {
            let Some(rolled) = active.rolled.as_mut() else {
                return;
            };
            match rolled.stepped.finished(&folder.0, &rolled.name) {
                Ok(done) => done,
                Err(why) => {
                    let command = active.command.clone();
                    fail(&mut exit, &command, &why);
                    return;
                }
            }
        }
        Command::Quit | Command::Crash => unreachable!("quit and crash never become active"),
    };
    if let (Some(at), Some((_, times))) = (clipped, &mut queue.clip) {
        times.push(at);
    }
    if finished {
        info!(
            target: "console",
            "done: {} ({} frames, {} ms)",
            active.command,
            frame - active.since_frame,
            active.since.elapsed().as_millis()
        );
        queue.active = None;
    }
}

/// Puts the camera where the path `path` set has it on the film clock.
fn follow_path(timeline: Res<Timeline>, path: Res<PathPlaying>, mut camera: ResMut<CameraRequest>) {
    if let Some(path) = &path.0 {
        let seconds = timeline.0.unwrap_or(0.0) as f32;
        camera.0 = Some(path.at(seconds));
    }
}

fn fail(exit: &mut MessageWriter<AppExit>, command: &Command, reason: &str) {
    error!(target: "console", "failed: {command}: {reason}");
    exit.write(AppExit::error());
}
