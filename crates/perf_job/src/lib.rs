//! The perf server's jobs: what the client (`perf-job`) asks of the server
//! (`crates/game/src/perf_server.rs`), and the area files that say how to
//! start the server on an area and where its views are.
//!
//! The server reads a job from a `.json` file in its folder's `jobs`, and
//! writes its result to `results`, as JSON that the client prints.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A measurement: views, the variants to compare at each, and how many
/// frames.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Job {
    /// Filled in by the server from the job file's name.
    #[serde(default)]
    pub name: String,
    /// The module to measure in. The server travels there first when it is
    /// in another one. `None` stays where it is.
    #[serde(default)]
    pub area: Option<String>,
    #[serde(default)]
    pub views: Vec<View>,
    #[serde(default)]
    pub variants: Vec<Variant>,
    /// Frames recorded per block.
    #[serde(default = "default_frames")]
    pub frames: u32,
    /// Blocks of each variant per view.
    #[serde(default = "default_blocks")]
    pub blocks: u32,
    /// Frames let pass after a switch, once no pipeline compiles.
    #[serde(default = "default_settle")]
    pub settle: u32,
    /// Frames let pass after the camera moves to a view.
    #[serde(default = "default_view_settle")]
    pub view_settle: u32,
    #[serde(default)]
    pub clock: Clock,
    /// A screenshot of each view and variant, after its first block.
    #[serde(default)]
    pub screenshots: bool,
    /// Pictures only: one picture of each view and variant, no frames
    /// recorded. The variants take turns, each over every view, so a
    /// shader folder compiles once (`plan_pictures`).
    #[serde(default)]
    pub pictures: bool,
    /// Ends the server.
    #[serde(default)]
    pub quit: bool,
}

pub fn default_frames() -> u32 {
    120
}
pub fn default_blocks() -> u32 {
    4
}
pub fn default_settle() -> u32 {
    60
}
pub fn default_view_settle() -> u32 {
    120
}

/// A camera: its name and x y z yaw pitch, then a field of view if any.
/// A photo camera (`photo`) is photo mode's, as `ui photo on` takes it:
/// x y z pitch yaw, then a field of view if any, with the main character
/// hidden and no interface. An `own` view is the game's own camera on the
/// main character, with the interface, as the game starts the area.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct View {
    pub name: String,
    #[serde(default)]
    pub camera: Vec<f32>,
    #[serde(default)]
    pub photo: bool,
    #[serde(default)]
    pub own: bool,
    /// A photo camera that shows the main character (`ui photo own show`).
    #[serde(default)]
    pub show_own: bool,
}

impl View {
    /// A view from the words of a camera given with a job (`name x y z
    /// pitch yaw [fov] [own]`, or `name own`): a photo camera, or the own
    /// view.
    pub fn from_words(words: &[&str]) -> Result<View, String> {
        let Some((name, rest)) = words.split_first() else {
            return Err("a camera needs a name".into());
        };
        if rest == ["own"] {
            return Ok(View {
                name: (*name).to_string(),
                own: true,
                ..View::default()
            });
        }
        // A last word `own`: a photo camera that shows the main character.
        let (rest, show_own) = match rest.split_last() {
            Some((&"own", numbers)) if !numbers.is_empty() => (numbers, true),
            _ => (rest, false),
        };
        let camera = rest
            .iter()
            .map(|word| {
                word.parse::<f32>()
                    .map_err(|_| format!("camera {name}: {word} is no number"))
            })
            .collect::<Result<Vec<f32>, String>>()?;
        Ok(View {
            name: (*name).to_string(),
            camera,
            photo: true,
            own: false,
            show_own,
        })
    }
}

/// One side of a comparison.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Variant {
    pub name: String,
    /// A folder of shaders. A shader the folder lacks stays the server's
    /// own. `None`: only the server's own.
    #[serde(default)]
    pub shaders: Option<PathBuf>,
    /// Settings the server switches while it runs, by their environment
    /// names (`LIVE_SETTINGS`).
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    /// The game's own options (`display.ssr`, `display.preset`, …), set as
    /// the Graphics options screen sets them.
    #[serde(default)]
    pub options: BTreeMap<String, String>,
    /// Settings read only at start-up. A variant with any runs on a server
    /// started with them; the client restarts the server for it.
    #[serde(default)]
    pub startup: BTreeMap<String, String>,
    /// A kjk binary of its own (built with the server in it). The client
    /// restarts the server with it, as for `startup`.
    #[serde(default)]
    pub exe: Option<PathBuf>,
    /// Whether passes are timed. A variant without the timer measures the
    /// timer's cost against one with it.
    #[serde(default = "default_timer")]
    pub timer: bool,
}

pub fn default_timer() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Clock {
    /// The game's time moves 1/60 s per frame, whatever the frame takes.
    #[default]
    Step,
    /// The game's time stands still.
    Frozen,
    /// The game's time follows the wall clock.
    Run,
}

impl Clock {
    pub fn name(self) -> &'static str {
        match self {
            Clock::Step => "step",
            Clock::Frozen => "frozen",
            Clock::Run => "run",
        }
    }
}

/// The settings a variant may switch while the server runs, frame to frame:
/// those the game's visual settings take from the environment, and the
/// anti-aliasing. `KJK_FLORA_VARIANT` names another flora file: the server
/// reads the area's remaster files again when it puts a variant in place,
/// and places the plants again (`game::area_data`).
pub const LIVE_SETTINGS: &[&str] = &[
    "KJK_TONEMAP",
    "KJK_BLOOM",
    "KJK_EXPOSURE_BIAS",
    "KJK_DARK_ROOM_LIGHT",
    "KJK_PBR",
    "KJK_PBR_SPECULAR",
    "KJK_AO",
    "KJK_AO_STRENGTH",
    "KJK_PHASE5",
    "KJK_CONTACT_SHADOWS",
    "KJK_WATER",
    "KJK_SSR",
    "KJK_SSR_STRENGTH",
    "KJK_VOLUMETRICS",
    "KJK_VOLUMETRICS_STRENGTH",
    "KJK_SOFT_PARTICLES",
    "KJK_RT",
    "KJK_PHASE6",
    "KJK_RT_DIRECT",
    "KJK_RTGI",
    "KJK_RTGI_STRENGTH",
    "KJK_RT_REFLECTIONS",
    "KJK_OVERLAY_KEY",
    "KJK_AA",
    "KJK_FLORA_VARIANT",
    "KJK_SKY",
    "KJK_SKY_SHIPS",
];

impl Job {
    /// Why the server cannot run this job, if it cannot.
    pub fn check(&self) -> Result<(), String> {
        if self.views.is_empty() {
            return Err("a job needs at least one view".into());
        }
        if self.variants.is_empty() {
            return Err("a job needs at least one variant".into());
        }
        for view in &self.views {
            check_name("a view", &view.name)?;
            if view.own {
                continue;
            }
            if !(5..=6).contains(&view.camera.len()) {
                let order = if view.photo {
                    "x y z pitch yaw [fov]"
                } else {
                    "x y z yaw pitch [fov]"
                };
                return Err(format!("view {}: a camera is {order}", view.name));
            }
        }
        for (index, variant) in self.variants.iter().enumerate() {
            check_name("a variant", &variant.name)?;
            if self.variants[..index]
                .iter()
                .any(|other| other.name == variant.name)
            {
                return Err(format!("two variants are named {}", variant.name));
            }
            if let Some(dir) = &variant.shaders
                && !dir.is_dir()
            {
                return Err(format!(
                    "variant {}: {} is not a folder",
                    variant.name,
                    dir.display()
                ));
            }
            for key in variant.settings.keys() {
                if !LIVE_SETTINGS.contains(&key.as_str()) {
                    return Err(format!(
                        "variant {}: {key} cannot change while the server runs, so it needs a server started with it (startup); the settings that can change are {}",
                        variant.name,
                        LIVE_SETTINGS.join(", ")
                    ));
                }
            }
            for key in variant.options.keys() {
                if !key.starts_with("display.") {
                    return Err(format!(
                        "variant {}: {key} is not a graphics option (display.*)",
                        variant.name
                    ));
                }
            }
        }
        if self.frames == 0 || self.blocks == 0 {
            return Err("frames and blocks must be at least 1".into());
        }
        Ok(())
    }
}

/// Refuses a name that cannot be one file name on every system. A job's,
/// a view's and a variant's names name the folders and files of its
/// pictures, and perf-job empties the job's picture folder first, so an
/// empty name, `.` or `..` would empty the folder above it.
pub fn check_name(what: &str, name: &str) -> Result<(), String> {
    let forbidden = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(forbidden)
        || name.chars().any(char::is_control)
        || name.ends_with(['.', ' '])
    {
        return Err(format!(
            "{what} is named {name:?}; a name must be one file name, without / \\ : * ? \" < > |, and not . or .."
        ));
    }
    Ok(())
}

/// One block: a view, a variant, and its round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub view: usize,
    pub variant: usize,
    pub round: u32,
}

/// The blocks of a job in the order they run: per view, rounds of every
/// variant, each round in the reverse order of the one before (A B, B A,
/// A B, …), so a slow drift of the machine's speed falls on all alike.
pub fn plan(views: usize, variants: usize, rounds: u32) -> Vec<Block> {
    let mut blocks = Vec::new();
    for view in 0..views {
        for round in 0..rounds {
            let order: Vec<usize> = if round % 2 == 0 {
                (0..variants).collect()
            } else {
                (0..variants).rev().collect()
            };
            for variant in order {
                blocks.push(Block {
                    view,
                    variant,
                    round,
                });
            }
        }
    }
    blocks
}

/// The blocks of a pictures job (`Job::pictures`): each variant over every
/// view, one block each.
pub fn plan_pictures(views: usize, variants: usize) -> Vec<Block> {
    (0..variants)
        .flat_map(|variant| {
            (0..views).map(move |view| Block {
                view,
                variant,
                round: 0,
            })
        })
        .collect()
}

/// How to start the server on an area, and its views.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Area {
    /// The module to load (`tar_m02ae`).
    pub module: String,
    /// Settings the area is measured with, set before the server starts.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// The game's own settings file to start from (`settings.json`).
    #[serde(default)]
    pub settings: Option<PathBuf>,
    /// A mod profile file (`profile-mods.toml`) the server is started with,
    /// as `kjk --profile`. Its mods give the area's look file, surroundings
    /// picture and texture maps. Without one, the server runs on the bare
    /// install.
    #[serde(default)]
    pub profile: Option<PathBuf>,
    #[serde(default)]
    pub views: Vec<View>,
}

impl Area {
    /// The area that `text`, an area file read from `file`, describes. A
    /// relative `settings` or `profile` path is taken from the file's
    /// folder.
    pub fn parse(text: &str, file: &Path) -> Result<Area, String> {
        let mut area: Area =
            serde_json::from_str(text).map_err(|e| format!("{}: {e}", file.display()))?;
        if let Some(dir) = file.parent() {
            for path in [&mut area.settings, &mut area.profile]
                .into_iter()
                .flatten()
            {
                if path.is_relative() {
                    *path = dir.join(&*path);
                }
            }
        }
        Ok(area)
    }

    /// The arguments that start kjk on this area's profile: `--profile`
    /// and its file, or none.
    pub fn profile_args(&self) -> Vec<std::ffi::OsString> {
        match &self.profile {
            Some(profile) => vec!["--profile".into(), profile.clone().into_os_string()],
            None => Vec::new(),
        }
    }
}

/// What the server gives back for a job: every block's frames, in the
/// order they ran.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct JobResult {
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub job: String,
    #[serde(default)]
    pub seconds: u64,
    #[serde(default)]
    pub clock: String,
    #[serde(default)]
    pub blocks: Vec<BlockResult>,
    /// Variants whose pipelines failed to compile, with how many failed.
    #[serde(default)]
    pub pipelines_failed: BTreeMap<String, usize>,
    /// Frames that had more passes than a frame can time.
    #[serde(default)]
    pub frames_over_pass_limit: usize,
    /// Screenshots taken, as `<view>-<variant>`, in `results/<job>/`.
    #[serde(default)]
    pub screenshots: Vec<String>,
    /// The pass timer's state on this machine: "on", or why it times
    /// nothing (a backend without timestamp queries).
    #[serde(default)]
    pub timer: String,
    /// The graphics backend and adapter the server runs on.
    #[serde(default)]
    pub adapter: String,
    /// The machine the job ran on (`KJK_PERF_MACHINE`, else its host
    /// name), filled in by the client.
    #[serde(default)]
    pub machine: String,
}

/// One block's frames. Each list has one value per recorded frame: the
/// wall ms from its start to the next frame's, the main schedules' ms, the
/// render schedule's ms, and for each timed frame the GPU's busy ms and the
/// ms from its first pass's start to its last pass's end.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct BlockResult {
    pub view: String,
    pub variant: String,
    pub round: u32,
    pub wall: Vec<f32>,
    pub main: Vec<f32>,
    pub render: Vec<f32>,
    /// The main thread's and the render thread's own CPU ms per frame (the
    /// wall times above also count their waits for each other).
    #[serde(default)]
    pub main_cpu: Vec<f32>,
    #[serde(default)]
    pub render_cpu: Vec<f32>,
    pub busy: Vec<f32>,
    pub span: Vec<f32>,
    /// Each pass label's sums over the block's timed frames.
    pub passes: BTreeMap<String, PassSums>,
    /// Pass readings dropped because their timestamps were not written.
    #[serde(default)]
    pub dropped: u32,
    /// The same, by pass label.
    #[serde(default)]
    pub dropped_passes: BTreeMap<String, u32>,
    /// Frames of the block that were not timed, by why.
    #[serde(default)]
    pub untimed: BTreeMap<String, u32>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
pub struct PassSums {
    /// Exclusive ms, summed over the timed frames.
    pub exclusive: f64,
    /// Start-to-end ms, summed over the timed frames.
    pub own: f64,
    /// Passes with this label, over the timed frames.
    pub count: u32,
}

/// A spread of values: median, quartiles, tail percentiles, 1%/0.1% lows, mean and count.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
pub struct Spread {
    pub median: f64,
    pub p25: f64,
    pub p75: f64,
    #[serde(default)]
    pub p95: f64,
    #[serde(default)]
    pub p99: f64,
    #[serde(default)]
    pub max: f64,
    #[serde(default)]
    pub low_1pct_ms: f64,
    #[serde(default)]
    pub low_01pct_ms: f64,
    pub mean: f64,
    pub n: usize,
}

impl Spread {
    pub fn of(values: &[f64]) -> Spread {
        let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
        sorted.sort_by(f64::total_cmp);
        let n = sorted.len();
        let mean = if n == 0 {
            f64::NAN
        } else {
            sorted.iter().sum::<f64>() / n as f64
        };
        let tail_mean = |frac: f64| -> f64 {
            if n == 0 {
                return f64::NAN;
            }
            let count = ((n as f64 * frac).ceil() as usize).clamp(1, n);
            let slice = &sorted[n - count..];
            slice.iter().sum::<f64>() / slice.len() as f64
        };
        Spread {
            median: quantile(&sorted, 0.5),
            p25: quantile(&sorted, 0.25),
            p75: quantile(&sorted, 0.75),
            p95: quantile(&sorted, 0.95),
            p99: quantile(&sorted, 0.99),
            max: sorted.last().copied().unwrap_or(f64::NAN),
            low_1pct_ms: tail_mean(0.01),
            low_01pct_ms: tail_mean(0.001),
            mean,
            n,
        }
    }
}

/// The `q` quantile of sorted values, by linear interpolation.
pub fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let at = q * (sorted.len() - 1) as f64;
    let (low, high) = (at.floor() as usize, at.ceil() as usize);
    sorted[low] + (sorted[high] - sorted[low]) * (at - low as f64)
}

/// One view and variant, summed up over its blocks.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Summary {
    pub frame_ms: Spread,
    pub gpu_busy_ms: Spread,
    pub gpu_span_ms: Spread,
    pub main_ms: Spread,
    pub render_ms: Spread,
    /// The main and render threads' own CPU time.
    pub main_cpu_ms: Spread,
    pub render_cpu_ms: Spread,
    /// Each block's median, in the order of the rounds.
    pub frame_ms_blocks: Vec<f64>,
    pub gpu_busy_ms_blocks: Vec<f64>,
    pub main_ms_blocks: Vec<f64>,
    pub timed_frames: usize,
    /// Each pass's mean exclusive ms and start-to-end ms per timed frame,
    /// and how many times a frame ran it.
    pub passes: BTreeMap<String, PassMean>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
pub struct PassMean {
    pub exclusive: f64,
    pub own: f64,
    pub per_frame: f64,
}

fn to64(values: &[f32]) -> Vec<f64> {
    values.iter().map(|&v| f64::from(v)).collect()
}

/// The summary of the blocks of one view and variant.
pub fn summarize(blocks: &[&BlockResult]) -> Summary {
    let all = |pick: fn(&BlockResult) -> &Vec<f32>| -> Vec<f64> {
        blocks.iter().flat_map(|b| to64(pick(b))).collect()
    };
    let medians = |pick: fn(&BlockResult) -> &Vec<f32>| -> Vec<f64> {
        blocks
            .iter()
            .map(|b| Spread::of(&to64(pick(b))).median)
            .collect()
    };
    let timed: usize = blocks.iter().map(|b| b.busy.len()).sum();
    let mut passes: BTreeMap<String, PassMean> = BTreeMap::new();
    for block in blocks {
        for (label, sums) in &block.passes {
            let entry = passes.entry(label.clone()).or_default();
            entry.exclusive += sums.exclusive;
            entry.own += sums.own;
            entry.per_frame += f64::from(sums.count);
        }
    }
    let frames = timed.max(1) as f64;
    for mean in passes.values_mut() {
        mean.exclusive /= frames;
        mean.own /= frames;
        mean.per_frame /= frames;
    }
    Summary {
        frame_ms: Spread::of(&all(|b| &b.wall)),
        gpu_busy_ms: Spread::of(&all(|b| &b.busy)),
        gpu_span_ms: Spread::of(&all(|b| &b.span)),
        main_ms: Spread::of(&all(|b| &b.main)),
        render_ms: Spread::of(&all(|b| &b.render)),
        main_cpu_ms: Spread::of(&all(|b| &b.main_cpu)),
        render_cpu_ms: Spread::of(&all(|b| &b.render_cpu)),
        frame_ms_blocks: medians(|b| &b.wall),
        gpu_busy_ms_blocks: medians(|b| &b.busy),
        main_ms_blocks: medians(|b| &b.main),
        timed_frames: timed,
        passes,
    }
}

/// The differences of `b`'s block medians from `a`'s, round by round:
/// their median, smallest and largest.
pub fn paired(a: &[f64], b: &[f64]) -> Option<(f64, f64, f64)> {
    let mut d: Vec<f64> = a
        .iter()
        .zip(b)
        .map(|(a, b)| b - a)
        .filter(|d| d.is_finite())
        .collect();
    if d.is_empty() {
        return None;
    }
    d.sort_by(f64::total_cmp);
    Some((quantile(&d, 0.5), d[0], d[d.len() - 1]))
}
