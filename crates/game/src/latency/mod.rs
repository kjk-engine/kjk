//! Low latency mode (`display.low_latency`, `docs/LOW-LATENCY.md`).
//!
//! A frame reads its input when the main schedule starts. Every wait between
//! that moment and the frame's present makes the input older. Bevy's
//! pipelined rendering runs the `RenderExtractApp` schedule after a frame has
//! gone to the render thread and before the next frame's window events, so
//! every wait that should make input newer runs there (`before_input`), on
//! the main thread itself:
//!
//! - the frame rate limit (`display::pace` only works out when the next frame
//!   is due, and leaves the wait to this module),
//! - kjk's own limiter (`Method::Own`), which waits until the graphics card
//!   has at most 1 or 2 frames left to draw (`queue.rs`). `KJK_LATENCY_QUEUE`
//!   fixes the number at 1, 2 or 3 for measurements,
//! - AMD Anti-Lag's input call (`Method::AmdAntiLag`, `vulkan.rs`),
//! - NVIDIA's latency sleep (`Method::NvLowLatency`, `vulkan.rs`).
//!
//! The module also times every frame (`stats.rs`): from the moment it read
//! input to its present, and, while it measures, to the moment the graphics
//! card finished it. `performance.txt` reports the spread.
//!
//! Environment overrides:
//! - `KJK_LOW_LATENCY=off|on|boost` overrides the saved setting. A headless
//!   run keeps the mode off unless this asks for it.
//! - `KJK_LATENCY_LOG=1` measures, and logs the delays once a second. wgpu
//!   learns that the graphics card finished a frame only when someone polls
//!   the device, which the render thread does at its next submit, up to a
//!   frame later. So while it measures, a thread of this module polls the
//!   device every 250 microseconds, and only then is the "graphics card
//!   done" delay recorded.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bevy::ecs::schedule::{ScheduleLabel, SingleThreadedExecutor};
use bevy::prelude::*;
use bevy::render::pipelined_rendering::RenderExtractApp;
use bevy::render::renderer::RenderDevice;
use bevy::render::view::window::frame_gen::{PrimaryWindowLatencyHooks, RenderLatencyHooks};
use bevy::render::{ExtractSchedule, RenderApp};

mod queue;
mod stats;
#[cfg(any(windows, target_os = "linux"))]
mod vulkan;

pub use stats::{Delay, Spread};

/// The longest kjk's own limiter waits for the graphics card, so a lost
/// signal can never freeze the game.
const LONGEST_WAIT: Duration = Duration::from_millis(100);

/// The player's choice (`display.low_latency`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LatencyMode {
    Off,
    #[default]
    On,
    /// On, and on NVIDIA cards the graphics card also keeps its clock speed
    /// high while the game waits.
    Boost,
}

impl LatencyMode {
    pub fn named(value: &str) -> LatencyMode {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "false" => LatencyMode::Off,
            "boost" => LatencyMode::Boost,
            _ => LatencyMode::On,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            LatencyMode::Off => "off",
            LatencyMode::On => "on",
            LatencyMode::Boost => "boost",
        }
    }
}

/// `KJK_LOW_LATENCY`, when it is set.
pub fn env_override() -> Option<LatencyMode> {
    std::env::var("KJK_LOW_LATENCY")
        .ok()
        .map(|value| LatencyMode::named(&value))
}

/// How the game lowers the delay in this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Method {
    /// Low latency mode is off. The frame rate limit still waits before input.
    None = 0,
    /// kjk's own limiter.
    Own = 1,
    /// AMD Anti-Lag (`VK_AMD_anti_lag`).
    AmdAntiLag = 2,
    /// NVIDIA's low latency mode (`VK_NV_low_latency2`).
    NvLowLatency = 3,
}

impl Method {
    fn from_u8(value: u8) -> Method {
        match value {
            1 => Method::Own,
            2 => Method::AmdAntiLag,
            3 => Method::NvLowLatency,
            _ => Method::None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Method::None => "off",
            Method::Own => "kjk's own limiter",
            Method::AmdAntiLag => "AMD Anti-Lag",
            Method::NvLowLatency => "NVIDIA low latency mode",
        }
    }
}

/// What the graphics driver offers this run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DriverSupport {
    /// `VK_AMD_anti_lag` is enabled and working.
    pub amd: bool,
    /// `VK_NV_low_latency2` is enabled, working, and the window's swapchain
    /// was made for it.
    pub nvidia: bool,
}

/// The method for `mode` on a computer whose driver offers `support`.
/// NVIDIA's own mode comes first, then AMD's, then kjk's own limiter.
pub fn choose(mode: LatencyMode, support: DriverSupport) -> Method {
    match mode {
        LatencyMode::Off => Method::None,
        LatencyMode::On | LatencyMode::Boost if support.nvidia => Method::NvLowLatency,
        LatencyMode::On | LatencyMode::Boost if support.amd => Method::AmdAntiLag,
        LatencyMode::On | LatencyMode::Boost => Method::Own,
    }
}

/// The state every thread of a frame reads: the main thread, the render
/// thread and the frame generation presenter.
#[derive(Default)]
struct Shared {
    /// The frame the main schedule works on. Frames count from 1.
    main_frame: AtomicU64,
    /// The frame the render thread draws, noted at extract.
    render_frame: AtomicU64,
    /// The newest frame whose commands were submitted.
    submitted: AtomicU64,
    /// The newest frame the graphics card finished.
    gpu_done: AtomicU64,
    method: AtomicU8,
    boost: AtomicBool,
    /// Frame generation made frames in the frame that ended last.
    frame_gen: AtomicBool,
    /// The frame rate limit in frames a second, or 0 for none.
    limit: AtomicU32,
    /// When the frame rate limit lets the next frame start.
    due: Mutex<Option<Instant>>,
    /// The `RenderExtractApp` schedule runs `before_input`.
    waits_before_input: AtomicBool,
    device: OnceLock<wgpu::Device>,
    frames: Mutex<stats::Frames>,
    /// kjk's own limiter's choice of 1 or 2 frames (`queue.rs`).
    queue: Mutex<queue::Queue>,
    /// The number of frames the last wait of kjk's own limiter used.
    queued: AtomicU8,
}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(Shared::default)
}

impl Shared {
    fn method(&self) -> Method {
        Method::from_u8(self.method.load(Ordering::Acquire))
    }

    fn frames(&self) -> std::sync::MutexGuard<'_, stats::Frames> {
        self.frames
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, queue::Queue> {
        self.queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// wgpu has noticed that the graphics card finished frame `frame`.
    fn gpu_finished(&self, frame: u64, at: Instant) {
        self.gpu_done.fetch_max(frame, Ordering::AcqRel);
        if measuring() {
            self.frames().mark(frame, Delay::GpuDone, at);
        }
    }

    /// Waits until the graphics card has finished frame `frame`, or a frame
    /// after it. A frame that was never submitted (no render graph ran) is
    /// not waited for.
    fn wait_for_gpu(&self, frame: u64) {
        let frame = frame.min(self.submitted.load(Ordering::Acquire));
        let finished = || self.gpu_done.load(Ordering::Acquire) >= frame;
        if frame == 0 || finished() {
            return;
        }
        let Some(device) = self.device.get() else {
            return;
        };
        let deadline = Instant::now() + LONGEST_WAIT;
        // Only non-blocking polls: `PollType::Wait` keeps wgpu-core's
        // `snatchable_lock` locked while it waits, which stalls the render
        // thread (`frame_gen::presenter::wait_gpu_done`).
        while !finished() && Instant::now() < deadline {
            let _ = device.poll(wgpu::PollType::Poll);
            if !finished() {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }
}

/// The frame rate limit's wait, when `display::pace` leaves it to this
/// module: the next frame is due at `due`. Returns false when the module
/// can't wait before input (no render thread), and `pace` must wait itself.
pub(crate) fn wait_before_input(due: Instant) -> bool {
    let shared = shared();
    if !shared.waits_before_input.load(Ordering::Acquire) {
        return false;
    }
    *shared
        .due
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(due);
    true
}

/// Maps real frame `frame` (1-based) to a strictly monotonic `VkPresentIdKHR` /
/// `VK_NV_low_latency2` present identifier: `2*N - 1` for the generated frame
/// preceding real frame `N`, and `2*N` for real frame `N` itself.
#[inline]
pub(crate) fn present_id_for(frame: u64, generated: bool) -> u64 {
    let base = frame.saturating_mul(2);
    if generated {
        base.saturating_sub(1).max(1)
    } else {
        base.max(2)
    }
}

#[cfg(all(feature = "fsr", any(windows, target_os = "linux")))]
pub(crate) use vulkan::{
    has_present_id, has_present_queue, has_present_wait, notify_out_of_band_present_queue,
    set_next_submission_present_id, set_next_surface_present_id, set_override_swapchain,
};

#[cfg(not(any(windows, target_os = "linux")))]
#[allow(dead_code)]
pub(crate) fn has_present_queue() -> bool {
    false
}

#[cfg(not(any(windows, target_os = "linux")))]
#[allow(dead_code)]
pub(crate) fn has_present_id() -> bool {
    false
}

#[cfg(not(any(windows, target_os = "linux")))]
#[allow(dead_code)]
pub(crate) fn has_present_wait() -> bool {
    false
}

#[cfg(not(any(windows, target_os = "linux")))]
#[allow(dead_code)]
pub(crate) fn set_next_submission_present_id(_present_id: Option<u64>) {}

#[cfg(not(any(windows, target_os = "linux")))]
#[allow(dead_code)]
pub(crate) fn set_next_surface_present_id(_surface: &wgpu::Surface<'static>, _present_id: u64) {}

/// The main schedule's work for this frame is done (`display::pace`).
/// `frame_gen` says whether frame generation made frames, and `limit` is
/// the frame rate limit for real frames.
pub(crate) fn simulation_end(frame_gen: bool, limit: Option<u32>) {
    let shared = shared();
    shared.frame_gen.store(frame_gen, Ordering::Release);
    shared.limit.store(limit.unwrap_or(0), Ordering::Release);
    #[cfg(any(windows, target_os = "linux"))]
    if shared.method() == Method::NvLowLatency {
        let frame = shared.main_frame.load(Ordering::Acquire);
        vulkan::marker(
            present_id_for(frame, false),
            ash::vk::LatencyMarkerNV::SIMULATION_END,
        );
    }
}

/// The frame number the render thread is drawing, for the frame generation
/// presenter to take along.
#[cfg(any(feature = "fsr", windows, target_os = "linux"))]
pub(crate) fn render_frame() -> u64 {
    shared().render_frame.load(Ordering::Acquire)
}

/// Before the frame generation presenter presents `frame`'s generated or
/// real image. It presents on its own thread while frame generation makes
/// frames. In menus, movies and other frames that frame generation skips, it
/// presents the real image on the render thread (`present_direct`). Both
/// kinds of present get NVIDIA's out-of-band present markers, inside the
/// render thread's own present markers. Both also get AMD's present call,
/// which the render thread's own present skips whenever the presenter
/// presents (`handed_off`).
#[cfg(feature = "fsr")]
pub(crate) fn presenter_present_start(frame: u64, generated: bool) {
    #[cfg(any(windows, target_os = "linux"))]
    match shared().method() {
        Method::NvLowLatency => {
            vulkan::marker(
                present_id_for(frame, generated),
                ash::vk::LatencyMarkerNV::OUT_OF_BAND_PRESENT_START,
            );
        }
        Method::AmdAntiLag if !generated => vulkan::amd_present(frame),
        _ => {}
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = (frame, generated);
}

/// After the frame generation presenter presented `frame`'s generated or
/// real image.
#[cfg(feature = "fsr")]
pub(crate) fn presenter_present_end(frame: u64, generated: bool) {
    let shared = shared();
    #[cfg(any(windows, target_os = "linux"))]
    if shared.method() == Method::NvLowLatency {
        vulkan::marker(
            present_id_for(frame, generated),
            ash::vk::LatencyMarkerNV::OUT_OF_BAND_PRESENT_END,
        );
    }
    if !generated {
        shared.frames().mark(frame, Delay::Present, Instant::now());
    }
}

/// What `performance.txt` says about low latency mode.
#[derive(Debug, Clone)]
pub struct LatencyFacts {
    pub mode: LatencyMode,
    pub method: Method,
    pub support: DriverSupport,
    /// Each delay, for frames with frame generation off and on.
    pub spreads: [(Delay, bool, Option<Spread>); 4],
    /// The driver's own times of a recent frame (NVIDIA only): from input to
    /// the end of the present, and to the end of the graphics card's work,
    /// in milliseconds.
    pub driver: Option<(f32, f32)>,
}

/// The facts for `performance.txt`.
pub fn facts(mode: LatencyMode) -> LatencyFacts {
    let shared = shared();
    LatencyFacts {
        mode,
        method: shared.method(),
        support: support(),
        spreads: shared.frames().spreads(),
        driver: driver_times(),
    }
}

fn support() -> DriverSupport {
    #[cfg(any(windows, target_os = "linux"))]
    return vulkan::support();
    #[cfg(not(any(windows, target_os = "linux")))]
    DriverSupport::default()
}

/// NVIDIA's own times, only while the game uses NVIDIA's mode. After the
/// mode is turned off, the driver's reports hold old and broken times, such
/// as several seconds from input to the end of the graphics card's work.
fn driver_times() -> Option<(f32, f32)> {
    #[cfg(any(windows, target_os = "linux"))]
    return (shared().method() == Method::NvLowLatency)
        .then(vulkan::driver_times)
        .flatten();
    #[cfg(not(any(windows, target_os = "linux")))]
    None
}

/// Registers the low latency device extensions with Bevy's raw Vulkan
/// start, before the render device is made (`runtime`).
pub fn configure_device(app: &mut App) {
    #[cfg(any(windows, target_os = "linux"))]
    vulkan::configure_device(app);
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = app;
}

/// The schedule of `RenderExtractApp`: it runs after a frame has gone to the
/// render thread and before the next frame's window events.
#[derive(ScheduleLabel, Debug, Hash, PartialEq, Eq, Clone)]
struct BeforeInput;

pub(crate) struct LatencyPlugin;

impl Plugin for LatencyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(First, frame_start)
            .add_systems(Last, (choose_method, log_delays, dump_facts));
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(ExtractSchedule, note_render_frame);
        }
    }

    fn finish(&self, app: &mut App) {
        if let Some(extract) = app.get_sub_app_mut(RenderExtractApp) {
            extract.update_schedule = Some(BeforeInput.intern());
            extract.add_systems(BeforeInput, before_input);
            // The waits must happen on the main thread itself. Bevy's
            // multithreaded executor would run `before_input` as a task of
            // the compute task pool, which has one thread in kjk (`runtime`).
            // The render thread runs that pool's tasks while it waits for its
            // own, so it could take the wait and sleep in it, and the frame
            // just handed to it was drawn after the wait.
            extract.edit_schedule(BeforeInput, |schedule| {
                schedule.set_executor(SingleThreadedExecutor::new());
            });
            shared().waits_before_input.store(true, Ordering::Release);
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let device = render_app
            .world()
            .resource::<RenderDevice>()
            .wgpu_device()
            .clone();
        #[cfg(any(windows, target_os = "linux"))]
        vulkan::start(&device);
        if measuring() {
            watch_gpu(device.clone());
        }
        let _ = shared().device.set(device);
        render_app
            .world_mut()
            .insert_resource(PrimaryWindowLatencyHooks(Some(Arc::new(Hooks))));
    }
}

/// Stamps the frame: its input is read in this frame's `PreUpdate`.
fn frame_start() {
    let shared = shared();
    let frame = shared.main_frame.fetch_add(1, Ordering::AcqRel) + 1;
    let frame_gen = shared.frame_gen.load(Ordering::Acquire);
    let now = Instant::now();
    shared.frames().input(frame, now, frame_gen);
    shared.queue().started(now);
    // NVIDIA's spec puts the simulation start right after the latency sleep,
    // and the input sample just before the game reads input.
    #[cfg(any(windows, target_os = "linux"))]
    if shared.method() == Method::NvLowLatency {
        let pid = present_id_for(frame, false);
        vulkan::marker(pid, ash::vk::LatencyMarkerNV::SIMULATION_START);
        vulkan::marker(pid, ash::vk::LatencyMarkerNV::INPUT_SAMPLE);
    }
}

/// Picks the method for the next frame from the setting and the driver.
fn choose_method(
    display: Option<Res<crate::display::Display>>,
    headless: Option<Res<crate::scene::Headless>>,
) {
    let headless = headless.as_deref().is_some_and(|headless| headless.0);
    let mode = env_override().unwrap_or(match (headless, display.as_deref()) {
        (true, _) | (_, None) => LatencyMode::Off,
        (false, Some(display)) => display.low_latency,
    });
    let shared = shared();
    shared
        .method
        .store(choose(mode, support()) as u8, Ordering::Release);
    shared
        .boost
        .store(mode == LatencyMode::Boost, Ordering::Release);
}

/// How many frames kjk's own limiter lets the graphics card have while the
/// next frame reads input: `KJK_LATENCY_QUEUE` (1 to 3) when it is set,
/// otherwise the choice of `queue.rs`.
fn own_queue(shared: &Shared) -> u64 {
    static FIXED: OnceLock<Option<u64>> = OnceLock::new();
    let fixed = FIXED.get_or_init(|| {
        std::env::var("KJK_LATENCY_QUEUE")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .map(|queue: u64| queue.clamp(1, 3))
    });
    let frames = fixed.unwrap_or_else(|| shared.queue().frames());
    shared.queued.store(frames as u8, Ordering::Release);
    frames
}

/// `KJK_LATENCY_LOG=1` asks the module to measure (see the module's notes).
fn measuring() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| std::env::var("KJK_LATENCY_LOG").is_ok_and(|value| value == "1"))
}

/// While the module measures, polls the device every 250 microseconds, so
/// wgpu notices a finished frame within that time. The thread ends with the
/// process.
fn watch_gpu(device: wgpu::Device) {
    let spawned = std::thread::Builder::new()
        .name("kjk latency watch".into())
        .spawn(move || {
            loop {
                let _ = device.poll(wgpu::PollType::Poll);
                std::thread::sleep(Duration::from_micros(250));
            }
        });
    if let Err(error) = spawned {
        warn!(target: "latency", %error, "no thread to watch the graphics card");
    }
}

/// `KJK_LATENCY_LOG=1`: the delays once a second.
fn log_delays(mut last: Local<Option<Instant>>) {
    if !measuring() {
        return;
    }
    let now = Instant::now();
    if last.is_some_and(|last| now.duration_since(last) < Duration::from_secs(1)) {
        return;
    }
    *last = Some(now);
    let shared = shared();
    let frame_gen = shared.frame_gen.load(Ordering::Acquire);
    let averages = shared.queue().averages();
    let frames = shared.frames();
    let show = |delay| {
        frames.spread(delay, frame_gen).map_or_else(
            || "none".to_string(),
            |s| {
                format!(
                    "p50 {:.2} p95 {:.2} p99 {:.2} max {:.2} ms (n {})",
                    s.p50, s.p95, s.p99, s.max, s.count
                )
            },
        )
    };
    info!(
        target: "latency",
        method = shared.method().name(),
        frame = shared.main_frame.load(Ordering::Acquire),
        queued = shared.queued.load(Ordering::Acquire),
        submit_ms = ?averages.submit_ms,
        period_ms = ?averages.period_ms,
        wait_ms = ?averages.wait_ms,
        render_ms = ?averages.render_ms,
        submitted = shared.submitted.load(Ordering::Acquire),
        gpu_finished = shared.gpu_done.load(Ordering::Acquire),
        frame_gen,
        gpu_done = %show(Delay::GpuDone),
        present = %show(Delay::Present),
        driver = ?driver_times(),
        "input delay"
    );
}

/// Publishes low-latency queue depth and delay percentiles into
/// `DumpFacts["latency"]` whenever a console dump asks for facts.
fn dump_facts(mut facts: ResMut<console::DumpFacts>) {
    if !facts.wanted() {
        return;
    }
    let shared = shared();
    let frame_gen = shared.frame_gen.load(Ordering::Acquire);
    let submitted = shared.submitted.load(Ordering::Acquire);
    let gpu_finished = shared.gpu_done.load(Ordering::Acquire);
    let spread_json = |s: Option<Spread>| {
        s.map(|s| {
            serde_json::json!({
                "p50": s.p50,
                "p95": s.p95,
                "p99": s.p99,
                "max": s.max,
                "count": s.count,
            })
        })
    };
    let frames = shared.frames();
    let present_fg_off = spread_json(frames.spread(Delay::Present, false));
    let present_fg_on = spread_json(frames.spread(Delay::Present, true));
    let gpu_fg_off = spread_json(frames.spread(Delay::GpuDone, false));
    let gpu_fg_on = spread_json(frames.spread(Delay::GpuDone, true));
    drop(frames);
    let averages = shared.queue().averages();
    facts.0.insert(
        "latency".into(),
        serde_json::json!({
            "method": shared.method().name(),
            "frame_gen": frame_gen,
            "submitted": submitted,
            "gpu_finished": gpu_finished,
            "in_flight": submitted.saturating_sub(gpu_finished),
            "queued_limit": shared.queued.load(Ordering::Acquire),
            "submit_ms": averages.submit_ms,
            "period_ms": averages.period_ms,
            "wait_ms": averages.wait_ms,
            "render_ms": averages.render_ms,
            "present_fg_off": present_fg_off,
            "present_fg_on": present_fg_on,
            "gpu_done_fg_off": gpu_fg_off,
            "gpu_done_fg_on": gpu_fg_on,
            "driver_ms": driver_times(),
        }),
    );
}

/// Whether `kjk`'s own 1-frame GPU backlog cap runs while frame generation is
/// active even when NVIDIA or AMD driver low-latency mode is selected
/// (`KJK_FG_QUEUE_CAP=0` disables it for A/B measurement; default `true`).
fn fg_queue_cap_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        !matches!(
            std::env::var("KJK_FG_QUEUE_CAP")
                .ok()
                .map(|v| v.trim().to_ascii_lowercase())
                .as_deref(),
            Some("0" | "false" | "off")
        )
    })
}

/// The render world notes which frame it draws.
fn note_render_frame() {
    let shared = shared();
    shared
        .render_frame
        .store(shared.main_frame.load(Ordering::Acquire), Ordering::Release);
}

/// The waits before the next frame reads input (see the module's notes).
fn before_input() {
    let started = Instant::now();
    let shared = shared();
    let method = shared.method();
    let frame_gen = shared.frame_gen.load(Ordering::Acquire);
    // AMD's and NVIDIA's drivers apply the frame rate limit themselves, so
    // two limits never run at once. With frame generation it is not known
    // which presents the drivers count, so kjk keeps the limit then.
    let driver_limits = matches!(method, Method::AmdAntiLag | Method::NvLowLatency) && !frame_gen;
    let due = shared
        .due
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(due) = due.filter(|_| !driver_limits) {
        let now = Instant::now();
        if due > now {
            std::thread::sleep(due - now);
        }
    }
    let handed_off = shared.main_frame.load(Ordering::Acquire);
    #[cfg(any(windows, target_os = "linux"))]
    let limit = if driver_limits {
        shared.limit.load(Ordering::Acquire)
    } else {
        0
    };
    // With frame generation active, always bound GPU backlog to at most 1
    // in-flight real frame before reading input (even when NVIDIA/AMD driver
    // sleep is active) so a driver sleep miss can never build a multi-frame
    // latency queue ahead of the presenter.
    if frame_gen && method != Method::None && fg_queue_cap_enabled() {
        shared.wait_for_gpu(handed_off.saturating_sub(1));
    }
    match method {
        Method::None => {}
        Method::Own => {
            if !frame_gen || !fg_queue_cap_enabled() {
                shared.wait_for_gpu(handed_off.saturating_sub(own_queue(shared)));
            }
        }
        #[cfg(any(windows, target_os = "linux"))]
        Method::AmdAntiLag => vulkan::amd_input(handed_off + 1, limit),
        #[cfg(any(windows, target_os = "linux"))]
        Method::NvLowLatency => {
            vulkan::nv_before_input(shared.boost.load(Ordering::Acquire), limit);
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        Method::AmdAntiLag | Method::NvLowLatency => {}
    }
    #[cfg(any(windows, target_os = "linux"))]
    vulkan::turn_off_unused(method);
    shared.queue().waited(started.elapsed());
}

/// The render thread's calls around the render graph and the present.
struct Hooks;

impl RenderLatencyHooks for Hooks {
    fn render_start(&self) {
        let shared = shared();
        shared.queue().render_started(Instant::now());
        #[cfg(any(windows, target_os = "linux"))]
        if shared.method() == Method::NvLowLatency {
            let pid = present_id_for(render_frame(), false);
            vulkan::marker(pid, ash::vk::LatencyMarkerNV::RENDERSUBMIT_START);
            vulkan::set_next_submission_present_id(Some(pid));
        }
    }

    fn render_end(&self, queue: &wgpu::Queue) {
        let shared = shared();
        let frame = shared.render_frame.load(Ordering::Acquire);
        #[cfg(any(windows, target_os = "linux"))]
        if shared.method() == Method::NvLowLatency {
            vulkan::set_next_submission_present_id(None);
            vulkan::marker(
                present_id_for(frame, false),
                ash::vk::LatencyMarkerNV::RENDERSUBMIT_END,
            );
        }
        shared.submitted.fetch_max(frame, Ordering::AcqRel);
        let input = shared.frames().input_at(frame);
        if let Some(input) = input {
            shared.queue().submitted(input.elapsed());
        }
        queue.on_submitted_work_done(move || shared.gpu_finished(frame, Instant::now()));
    }

    fn present_start(&self, handed_off: bool) {
        #[cfg(any(windows, target_os = "linux"))]
        match shared().method() {
            Method::NvLowLatency => {
                vulkan::marker(
                    present_id_for(render_frame(), false),
                    ash::vk::LatencyMarkerNV::PRESENT_START,
                );
            }
            Method::AmdAntiLag if !handed_off => vulkan::amd_present(render_frame()),
            _ => {}
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = handed_off;
    }

    fn present_end(&self, handed_off: bool) {
        let shared = shared();
        let frame = shared.render_frame.load(Ordering::Acquire);
        #[cfg(any(windows, target_os = "linux"))]
        if shared.method() == Method::NvLowLatency {
            vulkan::marker(
                present_id_for(frame, false),
                ash::vk::LatencyMarkerNV::PRESENT_END,
            );
        }
        shared.queue().presented(Instant::now());
        // A frame handed to the frame generation presenter is presented
        // later, on its thread (`presenter_present_end`).
        if !handed_off {
            shared.frames().mark(frame, Delay::Present, Instant::now());
        }
    }

    fn surface_configuring(&self, surface: &Arc<wgpu::Surface<'static>>) {
        #[cfg(any(windows, target_os = "linux"))]
        vulkan::surface_configuring(surface);
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = surface;
    }

    fn surface_configured(&self, surface: &Arc<wgpu::Surface<'static>>) {
        #[cfg(any(windows, target_os = "linux"))]
        vulkan::surface_configured(surface);
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = surface;
    }
}
