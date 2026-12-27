//! The bug report's `performance.txt`. It says how fast the frames were in
//! the last seconds before F12, how long the main thread, the render thread
//! and the GPU took for each frame, how much memory the graphics card has,
//! whether ReShade draws effects, and how the game paces and anti-aliases its
//! frames.
//!
//! Every number comes from something the game already keeps: the console's
//! vitals (`console::recent_frames`), the GPU load check's timestamps
//! (`prepasses::LoadCheck`), wgpu's allocator, ReShade's add-on events
//! (`reshade::effects_seen`), the pacer (`crate::display::paced_rates`) and the
//! anti-aliasing in use (`temporal::Temporal`). They are read once, when F12
//! is pressed, or when a report is made without F12. A frame that makes no
//! report runs nothing here.
//!
//! The facts are taken at F12 rather than when the report is made, because
//! the report box is a screen, and while a screen is open the pacer lets the
//! game draw at most 60 frames a second. Frames taken while the box is open
//! would not show the play the player reported.

use std::fmt::Write as _;

use bevy::camera::MainPassResolutionOverride;
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use bevy::render::renderer::{RenderAdapterInfo, RenderDevice};
use bevy::window::{Monitor, OnMonitor, PrimaryMonitor, PrimaryWindow};
use console::{RecentFrames, Spread};

use crate::reshade::{EffectsSeen, ExternalUpscalers, Reshade};
use crate::temporal::{Antialias, Temporal};

/// How many seconds of frames before F12 the report sums up.
const SECONDS: f32 = 5.0;

const MIB: u64 = 1024 * 1024;

/// What `performance.txt` says, gathered from the world (`gather`).
#[derive(Debug, Clone)]
pub struct Facts {
    /// Whether F12 asked for the report. A report made by the console's `ui`
    /// commands has no F12, and its facts are of the moment it was made.
    pub f12: bool,
    pub frames: Option<RecentFrames>,
    /// The GPU load check's last reading in milliseconds: the GPU's median
    /// time for a frame and the mean render frame. Otherwise why there is
    /// none.
    pub gpu_ms: Result<(f64, f64), String>,
    /// Unfiltered GPU frame times over the last 5 seconds (median, p95, max).
    pub gpu_recent: Option<Spread>,
    pub adapter: Option<Adapter>,
    /// The bytes of GPU memory wgpu has allocated and reserved, where its
    /// backend reports them (Vulkan and DirectX 12, not Metal).
    pub allocated: Option<(u64, u64)>,
    /// The card's video memory as Windows reports it.
    pub video_memory: Option<VideoMemory>,
    pub reshade: Reshade,
    pub effects: EffectsSeen,
    pub upscalers: ExternalUpscalers,
    /// None in a run without a window.
    pub window: Option<WindowFacts>,
    pub vsync: bool,
    pub frame_limit: Option<u32>,
    /// The most frames a second the pacer lets the game draw, in play and while resting
    /// (`crate::display::paced_rates`).
    pub paced: (Option<u32>, Option<u32>),
    pub temporal: Option<Temporal>,
    pub prepasses: Option<PrepassFacts>,
    pub frame_gen: Option<FrameGenFacts>,
    /// Low latency mode and the measured input delay (`latency`).
    pub latency: Option<crate::latency::LatencyFacts>,
}

/// FSR 3.1 frame generation facts for `performance.txt`.
#[derive(Debug, Clone)]
pub struct FrameGenFacts {
    pub mode: crate::frame_gen::FrameGenMode,
    pub state: &'static str,
    pub telemetry: crate::frame_gen::FrameGenTelemetry,
}

/// The graphics card as wgpu names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub name: String,
    pub backend: String,
    pub kind: wgpu::DeviceType,
}

/// The card's memory as DXGI reports it, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoMemory {
    pub dedicated: u64,
    pub shared: u64,
    /// The share of the card's own memory Windows lets kjk use now, and
    /// how much of it kjk uses.
    pub budget: Option<(u64, u64)>,
}

/// The window, its screen and the scene's size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowFacts {
    /// The present mode the window asks for.
    pub present: String,
    pub size: UVec2,
    pub focused: bool,
    /// A screen (a menu, the report box) was open.
    pub screen_open: bool,
    /// The refresh rate of the screen the window is on.
    pub refresh_mhz: Option<u32>,
    /// The size the scene is drawn at, before an upscaler.
    pub scene: Option<UVec2>,
}

/// The scene camera's prepasses and why they are as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrepassFacts {
    pub depth: &'static str,
    pub normals: bool,
    pub motion: bool,
    pub why: String,
}

/// The facts of the world now. `f12` says whether F12 asked for them.
pub fn gather(world: &mut World, f12: bool) -> Facts {
    // A run without the display plugin paces as the default display does.
    let display = world
        .get_resource::<crate::display::Display>()
        .cloned()
        .unwrap_or_else(crate::display::Display::default);
    let window = window_facts(world);
    let adapter_info = world.get_resource::<RenderAdapterInfo>().map(|info| {
        let adapter = Adapter {
            name: info.name.clone(),
            backend: format!("{:?}", info.backend),
            kind: info.device_type,
        };
        (adapter, info.vendor, info.device)
    });
    let allocated = world
        .get_resource::<RenderDevice>()
        .filter(|_| crate::crash::device_lost().is_none())
        .and_then(|device| device.wgpu_device().generate_allocator_report())
        .map(|report| (report.total_allocated_bytes, report.total_reserved_bytes));
    let prepasses = world
        .get_resource::<crate::prepasses::Prepasses>()
        .zip(world.get_resource::<crate::prepasses::LoadCheck>())
        .map(|(prepasses, check)| PrepassFacts {
            depth: prepasses.depth.name(),
            normals: prepasses.normals,
            motion: prepasses.motion,
            why: prepasses.why(check),
        });
    Facts {
        f12,
        frames: console::recent_frames(world, SECONDS),
        gpu_ms: world
            .get_resource::<crate::prepasses::LoadCheck>()
            .map_or(Err("the GPU is not timed in this run".into()), |check| {
                check.reading().map_err(str::to_string)
            }),
        gpu_recent: world
            .get_resource::<crate::gpu_load::GpuLoad>()
            .and_then(|load| load.recent_spread(SECONDS)),
        video_memory: adapter_info
            .as_ref()
            .and_then(|(_, vendor, device)| video_memory(*vendor, *device)),
        adapter: adapter_info.map(|(adapter, ..)| adapter),
        allocated,
        // A run without the ReShade plugin neither looked for ReShade nor
        // found it.
        reshade: world
            .get_resource::<Reshade>()
            .copied()
            .unwrap_or(Reshade::default()),
        effects: crate::reshade::effects_seen(),
        upscalers: world
            .get_resource::<ExternalUpscalers>()
            .copied()
            .unwrap_or(ExternalUpscalers::default()),
        paced: crate::display::paced_rates(&display, window.is_some()),
        window,
        vsync: display.vsync,
        frame_limit: display.frame_limit,
        temporal: world.get_resource::<Temporal>().copied(),
        prepasses,
        frame_gen: world
            .get_resource::<crate::frame_gen::FrameGenStatus>()
            .map(|status| {
                let state = match status.now(display.frame_gen.enabled()) {
                    crate::frame_gen::FrameGenNow::Disabled => "off",
                    crate::frame_gen::FrameGenNow::Unsupported => "unsupported",
                    crate::frame_gen::FrameGenNow::Starting => "starting",
                    crate::frame_gen::FrameGenNow::Ready => "ready",
                    crate::frame_gen::FrameGenNow::Failed => "failed",
                };
                FrameGenFacts {
                    mode: display.frame_gen,
                    state,
                    telemetry: status.telemetry(),
                }
            }),
        latency: Some(crate::latency::facts(display.low_latency)),
    }
}

/// The low latency lines of `performance.txt`.
fn latency_text(out: &mut String, latency: &crate::latency::LatencyFacts) {
    let yes = |yes: bool| if yes { "offers" } else { "does not offer" };
    let _ = writeln!(
        out,
        "Low latency mode is set to {}, and the game uses {}. The graphics driver {} AMD Anti-Lag and {} NVIDIA's low latency mode.",
        latency.mode.name(),
        latency.method.name(),
        yes(latency.support.amd),
        yes(latency.support.nvidia),
    );
    for (delay, frame_gen, spread) in &latency.spreads {
        let Some(spread) = spread else {
            continue;
        };
        let until = match delay {
            crate::latency::Delay::GpuDone => "the graphics card finished it",
            crate::latency::Delay::Present => "it was presented",
        };
        let frames = if *frame_gen {
            "with frame generation"
        } else {
            "without frame generation"
        };
        let _ = writeln!(
            out,
            "In the last {} frames {frames}, the time from reading input until {until} was {:.2} ms at the median, {:.2} ms at the 95th percentile, {:.2} ms at the 99th percentile and {:.2} ms at most.",
            spread.count, spread.p50, spread.p95, spread.p99, spread.max,
        );
    }
    if let Some((present, gpu)) = latency.driver {
        let _ = writeln!(
            out,
            "NVIDIA's driver timed a recent frame at {present:.2} ms from reading input to the end of its present, and {gpu:.2} ms to the end of the graphics card's work.",
        );
    }
}

type WindowQueries<'w, 's> = (
    Query<'w, 's, (&'static Window, Option<&'static OnMonitor>), With<PrimaryWindow>>,
    Query<'w, 's, (Entity, &'static Monitor, Has<PrimaryMonitor>)>,
    Query<
        'w,
        's,
        (&'static Camera, Option<&'static MainPassResolutionOverride>),
        With<crate::scene::FlyCamera>,
    >,
);

/// The window's facts, or none in a run without a window.
fn window_facts(world: &mut World) -> Option<WindowFacts> {
    let screen_open = world
        .get_resource::<crate::ui_view::UiOpen>()
        .is_some_and(|open| open.is_open);
    let temporal = world.get_resource::<Temporal>().copied();
    let mut state = SystemState::<WindowQueries>::new(world);
    let (windows, monitors, cameras) = state.get(world).ok()?;
    let (window, on) = windows.single().ok()?;
    let scene = cameras
        .iter()
        .find(|(camera, _)| camera.is_active)
        .and_then(|(camera, main_pass)| {
            main_pass.map(|main_pass| main_pass.0).or_else(|| {
                let target = camera.physical_target_size()?;
                if let Some(Antialias::Upscale(_, scale)) = temporal.map(|t| t.used) {
                    Some(crate::upscale::drawn(target, scale.share()))
                } else {
                    Some(target)
                }
            })
        });
    Some(WindowFacts {
        present: format!("{:?}", window.present_mode),
        size: UVec2::new(
            window.resolution.physical_width(),
            window.resolution.physical_height(),
        ),
        focused: window.focused,
        screen_open,
        refresh_mhz: crate::display::screen_entity(on, &monitors)
            .and_then(|(_, monitor)| monitor.refresh_rate_millihertz),
        scene,
    })
}

/// The video memory of the card with these PCI vendor and device numbers,
/// as DXGI reports it. Windows reports it for a card that kjk draws with
/// through Vulkan as well as through DirectX.
#[cfg(windows)]
pub(crate) fn video_memory(vendor: u32, device: u32) -> Option<VideoMemory> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
        IDXGIAdapter3, IDXGIFactory1,
    };
    use windows::core::Interface as _;

    // SAFETY: DXGI's functions, called as its documentation says. Each
    // interface is released when it is dropped.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    (0..)
        .map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok())
        .find_map(|adapter| {
            let desc = unsafe { adapter.GetDesc1() }.ok()?;
            if desc.VendorId != vendor || desc.DeviceId != device {
                return None;
            }
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            let budget = adapter
                .cast::<IDXGIAdapter3>()
                .ok()
                .and_then(|adapter| {
                    unsafe {
                        adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
                    }
                    .ok()
                })
                .map(|()| (info.Budget, info.CurrentUsage));
            Some(VideoMemory {
                dedicated: desc.DedicatedVideoMemory as u64,
                shared: desc.SharedSystemMemory as u64,
                budget,
            })
        })
}

#[cfg(not(windows))]
fn video_memory(_vendor: u32, _device: u32) -> Option<VideoMemory> {
    None
}

/// `performance.txt`, the facts as text.
pub fn text(facts: &Facts) -> String {
    let when = if facts.f12 {
        "F12 was pressed"
    } else {
        "the report was made"
    };
    let mut out = format!("kjk's performance when {when}\n\n");
    frames(&mut out, facts, when);
    out.push('\n');
    card(&mut out, facts);
    out.push('\n');
    reshade(&mut out, facts, when);
    out.push('\n');
    pacing(&mut out, facts, when);
    out
}

/// A sentence of a spread of times: `who` took its median, its 95th
/// percentile and its slowest.
fn spread_line(out: &mut String, who: &str, spread: Option<Spread>) {
    let _ = match spread {
        Some(spread) => writeln!(
            out,
            "{who} took {:.2} ms at the median, {:.2} ms at the 95th percentile, and {:.2} ms at the slowest.",
            spread.p50, spread.p95, spread.max
        ),
        None => writeln!(out, "No times were kept for {}.", who.to_lowercase()),
    };
}

fn frames(out: &mut String, facts: &Facts, when: &str) {
    out.push_str("Frames\n");
    match facts.frames {
        Some(frames) => {
            let _ = writeln!(
                out,
                "In the last {:.1} seconds before {when}, kjk drew {} frames. \
                 That is {:.1} frames a second on average.",
                frames.seconds,
                frames.frame_ms.n,
                frames.frame_ms.n as f32 / frames.seconds.max(1e-3),
            );
            spread_line(out, "A frame", Some(frames.frame_ms));
            spread_line(out, "The main thread", frames.main_ms);
            spread_line(out, "The render thread", frames.render_ms);
        }
        None => out.push_str("No frame times were kept.\n"),
    }
    let _ = match &facts.gpu_ms {
        Ok((gpu, render)) => writeln!(
            out,
            "The GPU took {gpu:.2} ms per frame at the median, in render frames that took {render:.2} ms on average."
        ),
        Err(why) => writeln!(
            out,
            "How long the GPU took is unknown, for this reason: {why}."
        ),
    };
    if let Some(gpu_recent) = facts.gpu_recent {
        spread_line(out, "Over the last 5 seconds, the GPU", Some(gpu_recent));
    }
    out.push_str(
        "A frame's time runs from the start of one frame to the start of the next. \
         It includes the time the frame rate limit makes the frame wait.\n\
         The main thread's time is the CPU time of the game's own work in a frame. \
         It does not include the time the frame rate limit makes the frame wait.\n\
         The render thread's time is the time the render thread took to prepare, submit and present a frame. \
         It includes the time the render thread was blocked waiting for the GPU and for v-sync. \
         So a long render thread time alone does not show that the CPU is slow.\n\
         The GPU's time is measured with timestamps on the GPU, over the last quarter of a second to one second of play. \
         It covers kjk's own drawing. It does not cover ReShade's effects, which ReShade draws after kjk.\n\
         When the GPU's time is close to the frame's time, the GPU is the slow side. \
         When the main thread's time is close to the frame's time and the GPU's time is well below it, \
         the CPU is the slow side.\n",
    );
}

fn card(out: &mut String, facts: &Facts) {
    out.push_str("Graphics card\n");
    let backend = facts
        .adapter
        .as_ref()
        .map_or("its backend", |adapter| adapter.backend.as_str());
    let _ = match &facts.adapter {
        Some(adapter) => writeln!(
            out,
            "kjk draws with {} through {}. It is {}.",
            adapter.name,
            adapter.backend,
            kind(adapter.kind)
        ),
        None => writeln!(out, "The graphics card kjk draws with is unknown."),
    };
    let _ = match facts.allocated {
        Some((allocated, reserved)) => writeln!(
            out,
            "wgpu has allocated {} MiB of GPU memory, out of {} MiB that it reserved from the driver.",
            allocated / MIB,
            reserved / MIB
        ),
        None => writeln!(
            out,
            "wgpu does not report its GPU memory through {backend}, so the GPU memory kjk uses is unknown."
        ),
    };
    match facts.video_memory {
        Some(memory) => {
            let _ = writeln!(
                out,
                "The card has {} MiB of dedicated video memory, and it can also use {} MiB of shared system memory.",
                memory.dedicated / MIB,
                memory.shared / MIB
            );
            let _ = match memory.budget {
                Some((budget, usage)) => writeln!(
                    out,
                    "Windows lets kjk use {} MiB of the card's own memory now, and kjk uses {} MiB of it.",
                    budget / MIB,
                    usage / MIB
                ),
                None => writeln!(
                    out,
                    "How much of the card's own memory Windows lets kjk use is unknown."
                ),
            };
        }
        None => out.push_str(
            "The card's dedicated video memory is unknown, because only Windows reports it to kjk.\n",
        ),
    }
}

fn kind(kind: wgpu::DeviceType) -> &'static str {
    match kind {
        wgpu::DeviceType::DiscreteGpu => "a discrete graphics card",
        wgpu::DeviceType::IntegratedGpu => "a graphics chip built into the processor",
        wgpu::DeviceType::VirtualGpu => "a virtual graphics card",
        wgpu::DeviceType::Cpu => "a software renderer that draws on the CPU",
        wgpu::DeviceType::Other => "a graphics device of an unknown kind",
    }
}

fn reshade(out: &mut String, facts: &Facts, when: &str) {
    out.push_str("ReShade\n");
    let reshade = facts.reshade;
    if !reshade.window {
        out.push_str("This run has no window, so kjk did not look for ReShade.\n");
    } else if !reshade.loaded {
        out.push_str("ReShade is not loaded.\n");
    } else if !reshade.registered {
        out.push_str(
            "ReShade is loaded, but it did not accept kjk as an add-on. \
             ReShade 6.0 or newer accepts kjk. \
             So kjk cannot tell whether ReShade's effects are on.\n",
        );
    } else {
        out.push_str("ReShade is loaded, and kjk is registered with it as an add-on.\n");
        let effects = facts.effects;
        let _ = match effects.since_last {
            Some(since) => writeln!(
                out,
                "ReShade has drawn its effects over {} frames. \
                 The last time was {:.1} seconds before {when}, and ReShade drew {} techniques then.",
                effects.passes,
                since.as_secs_f32(),
                effects.last_techniques
            ),
            None => writeln!(
                out,
                "ReShade has drawn no effects since kjk started. \
                 Its effects are turned off, or no effect is turned on."
            ),
        };
    }
    let upscalers = facts.upscalers;
    let loaded: Vec<&str> = [
        (upscalers.optiscaler, "OptiScaler"),
        (upscalers.dlss_nr, "DLSS ray reconstruction"),
        (upscalers.dlss_fg, "DLSS frame generation"),
    ]
    .into_iter()
    .filter_map(|(loaded, name)| loaded.then_some(name))
    .collect();
    let _ = match loaded.as_slice() {
        [] => writeln!(
            out,
            "No OptiScaler, DLSS ray reconstruction or DLSS frame generation module is loaded."
        ),
        names => writeln!(
            out,
            "These modules from outside kjk are loaded: {}.",
            names.join(", ")
        ),
    };
}

/// A frame rate the pacer keeps frames to, as the end of a sentence.
fn rate(rate: Option<u32>) -> String {
    rate.map_or("does not limit its frame rate".into(), |fps| {
        format!("draws at most {fps} frames a second")
    })
}

fn antialias(choice: Antialias) -> String {
    use crate::temporal::{Scale, Upscaler};
    let scale = |scale: Scale| match scale {
        Scale::Full => "at the window's full size",
        Scale::Quality => "at the Quality scale",
        Scale::Balanced => "at the Balanced scale",
        Scale::Performance => "at the Performance scale",
        Scale::UltraPerformance => "at the Ultra Performance scale",
    };
    match choice {
        Antialias::Msaa(1) => "no anti-aliasing".into(),
        Antialias::Msaa(samples) => format!("multisampling with {samples} samples"),
        Antialias::Taa => "TAA".into(),
        Antialias::Upscale(Upscaler::Taa, size) => format!("kjk's TAA upscaler {}", scale(size)),
        Antialias::Upscale(Upscaler::Dlss, size) => format!("DLSS {}", scale(size)),
        Antialias::Upscale(Upscaler::Fsr, size) => format!("FSR 3.1 {}", scale(size)),
    }
}

fn pacing(out: &mut String, facts: &Facts, when: &str) {
    out.push_str("Frame pacing and anti-aliasing\n");
    let _ = match &facts.window {
        Some(window) => writeln!(
            out,
            "V-sync is {}. The window asks for the {} present mode.",
            if facts.vsync { "on" } else { "off" },
            window.present
        ),
        None => writeln!(
            out,
            "This run has no window. A run without a window draws at most 60 frames a second, \
             or as many as it can when KJK_UNCAPPED=1 is set."
        ),
    };
    let _ = match facts.frame_limit {
        Some(fps) => writeln!(out, "The frame rate limit is {fps} frames a second."),
        None => writeln!(out, "There is no frame rate limit."),
    };
    let (play, resting) = facts.paced;
    let _ = writeln!(out, "In play, kjk {}.", rate(play));
    let _ = writeln!(
        out,
        "While a screen is open or the window is in the background, kjk {}.",
        rate(resting)
    );
    if let Some(window) = &facts.window {
        let _ = writeln!(
            out,
            "When {when}, the window {} focus, and {}.",
            if window.focused {
                "had"
            } else {
                "did not have"
            },
            if window.screen_open {
                "a screen was open"
            } else {
                "no screen was open"
            }
        );
        let _ = match window.refresh_mhz {
            Some(mhz) => writeln!(
                out,
                "The screen refreshes {:.1} times a second.",
                mhz as f32 / 1000.0
            ),
            None => writeln!(out, "The screen's refresh rate is unknown."),
        };
        let _ = write!(
            out,
            "The window is {} x {} pixels.",
            window.size.x, window.size.y
        );
        let _ = match window.scene {
            Some(scene) => writeln!(
                out,
                " The scene is drawn at {} x {} pixels.",
                scene.x, scene.y
            ),
            None => writeln!(out, " No scene is drawn."),
        };
    }
    let _ = match facts.temporal {
        Some(temporal) if temporal.fsr_starting.is_some() => writeln!(
            out,
            "The anti-aliasing setting asks for {}. FSR is still starting, so kjk uses {} until it is ready.",
            antialias(temporal.asked),
            antialias(temporal.used)
        ),
        Some(temporal) => writeln!(
            out,
            "The anti-aliasing setting asks for {}, and kjk uses {}.",
            antialias(temporal.asked),
            antialias(temporal.used)
        ),
        None => writeln!(out, "The anti-aliasing in use is unknown."),
    };
    if let Some(fg) = &facts.frame_gen {
        let _ = writeln!(
            out,
            "Frame generation is set to {} ({}; last action: {}; generated {}, bypassed {}, reset {}).",
            fg.mode.name(),
            fg.state,
            fg.telemetry.last_action,
            fg.telemetry.generated_frames,
            fg.telemetry.bypass_frames,
            fg.telemetry.reset_frames,
        );
        if let (Some(fps), Some(p50), Some(p95), Some(p99), Some(max)) = (
            fg.telemetry.presented_fps,
            fg.telemetry.present_p50_ms,
            fg.telemetry.present_p95_ms,
            fg.telemetry.present_p99_ms,
            fg.telemetry.present_max_ms,
        ) {
            let _ = writeln!(
                out,
                "Presented frames averaged {:.1} FPS (present interval p50 {:.2} ms, p95 {:.2} ms, p99 {:.2} ms, max {:.2} ms).",
                fps, p50, p95, p99, max,
            );
        }
        if let (Some(p50), Some(p95), Some(max)) = (
            fg.telemetry.fg_gpu_p50_ms,
            fg.telemetry.fg_gpu_p95_ms,
            fg.telemetry.fg_gpu_max_ms,
        ) {
            let _ = writeln!(
                out,
                "Frame generation GPU passes took {:.2} ms at the median, {:.2} ms at the 95th percentile, and {:.2} ms at most.",
                p50, p95, max,
            );
        }
        if let Some(pacer_ms) = fg.telemetry.pacer_interval_ms {
            let _ = writeln!(
                out,
                "The frame generation pacer targeted a {:.2} ms half-frame interval and reset {} times.",
                pacer_ms, fg.telemetry.pacer_resets,
            );
        }
    }
    if let Some(latency) = &facts.latency {
        latency_text(out, latency);
    }
    let on = |on: bool| if on { "on" } else { "off" };
    let _ = match &facts.prepasses {
        Some(prepasses) => writeln!(
            out,
            "The depth prepass is {}. The normal prepass is {}, and the motion vector prepass is {}. \
             kjk chose these prepasses for this reason: {}.",
            match prepasses.depth {
                "full" => "drawn for the whole scene",
                _ => "not drawn",
            },
            on(prepasses.normals),
            on(prepasses.motion),
            if prepasses.why.is_empty() {
                "no scene is drawn"
            } else {
                &prepasses.why
            }
        ),
        None => writeln!(out, "The prepasses are unknown."),
    };
}

/// The probes of `performance.txt` (`kjk sim probes`, group "report
/// performance"): the frames a few seconds span, and the text of a Windows
/// laptop with ReShade and of a run without a window.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    let spanned = [
        console::frames_spanning([10.0; 1000].into_iter(), SECONDS),
        console::frames_spanning([10.0; 30].into_iter(), SECONDS),
        console::frames_spanning(std::iter::empty(), SECONDS),
    ];
    let spread = |median: f32| Spread {
        mean: median,
        p50: median,
        p95: median * 1.2,
        p99: median * 1.5,
        max: median * 2.0,
        n: 330,
    };
    let laptop = Facts {
        f12: true,
        frames: Some(RecentFrames {
            seconds: 5.0,
            frame_ms: spread(15.2),
            main_ms: Some(spread(4.1)),
            render_ms: Some(spread(14.8)),
        }),
        gpu_ms: Ok((13.9, 15.1)),
        gpu_recent: Some(spread(13.9)),
        adapter: Some(Adapter {
            name: "NVIDIA GeForce GTX 960M".into(),
            backend: "Vulkan".into(),
            kind: wgpu::DeviceType::DiscreteGpu,
        }),
        allocated: Some((812 * MIB, 1024 * MIB)),
        video_memory: Some(VideoMemory {
            dedicated: 2048 * MIB,
            shared: 8100 * MIB,
            budget: Some((1900 * MIB, 1300 * MIB)),
        }),
        reshade: Reshade {
            window: true,
            loaded: true,
            registered: true,
            fake_overlay: false,
        },
        effects: EffectsSeen {
            passes: 9000,
            last_techniques: 7,
            since_last: Some(std::time::Duration::from_millis(16)),
        },
        upscalers: ExternalUpscalers::default(),
        window: Some(WindowFacts {
            present: "AutoVsync".into(),
            size: UVec2::new(1920, 1080),
            focused: true,
            screen_open: false,
            refresh_mhz: Some(60_000),
            scene: Some(UVec2::new(1280, 720)),
        }),
        vsync: true,
        frame_limit: Some(60),
        paced: (Some(60), Some(60)),
        temporal: Some(Temporal {
            asked: Antialias::Taa,
            used: Antialias::Taa,
            dlss: false,
            fsr_starting: None,
        }),
        prepasses: Some(PrepassFacts {
            depth: "full",
            normals: false,
            motion: true,
            why: "temporal".into(),
        }),
        frame_gen: None,
        latency: None,
    };
    let headless = Facts {
        f12: false,
        frames: None,
        gpu_ms: Err("no GPU reading yet".into()),
        gpu_recent: None,
        allocated: None,
        video_memory: None,
        reshade: Reshade::default(),
        window: None,
        ..laptop.clone()
    };
    let laptop_text = text(&laptop);
    let headless_text = text(&headless);
    let has = |text: &str, lines: &[&str]| lines.iter().all(|line| text.contains(line));
    vec![
        (
            "report performance spans the last seconds of frames",
            check(spanned == [500, 30, 0], format!("{spanned:?}")),
        ),
        (
            "report performance tells the frames, the card and the pacing",
            check(
                has(
                    &laptop_text,
                    &[
                        "In the last 5.0 seconds before F12 was pressed, kjk drew 330 frames. That is 66.0 frames a second on average.",
                        "A frame took 15.20 ms at the median, 18.24 ms at the 95th percentile, and 30.40 ms at the slowest.",
                        "The render thread took 14.80 ms at the median",
                        "The GPU took 13.90 ms per frame at the median, in render frames that took 15.10 ms on average.",
                        "blocked waiting for the GPU",
                        "kjk draws with NVIDIA GeForce GTX 960M through Vulkan. It is a discrete graphics card.",
                        "wgpu has allocated 812 MiB of GPU memory, out of 1024 MiB",
                        "The card has 2048 MiB of dedicated video memory",
                        "Windows lets kjk use 1900 MiB of the card's own memory now, and kjk uses 1300 MiB of it.",
                        "ReShade drew 7 techniques then.",
                        "V-sync is on. The window asks for the AutoVsync present mode.",
                        "The frame rate limit is 60 frames a second.",
                        "In play, kjk draws at most 60 frames a second.",
                        "The screen refreshes 60.0 times a second.",
                        "The window is 1920 x 1080 pixels. The scene is drawn at 1280 x 720 pixels.",
                        "The anti-aliasing setting asks for TAA, and kjk uses TAA.",
                        "The depth prepass is drawn for the whole scene.",
                    ],
                ),
                laptop_text.clone(),
            ),
        ),
        (
            "report performance says what it cannot know",
            check(
                has(
                    &headless_text,
                    &[
                        "No frame times were kept.",
                        "How long the GPU took is unknown, for this reason: no GPU reading yet.",
                        "wgpu does not report its GPU memory through Vulkan",
                        "The card's dedicated video memory is unknown",
                        "This run has no window, so kjk did not look for ReShade.",
                        "This run has no window. A run without a window draws at most 60 frames a second",
                    ],
                ) && !headless_text.contains("The window is"),
                headless_text.clone(),
            ),
        ),
        (
            "report performance counts ReShade's techniques",
            reshade_counts(),
        ),
    ]
}

/// Two passes of ReShade's effects, of three techniques and then of one:
/// the report tells the last pass.
#[cfg(feature = "probes")]
fn reshade_counts() -> Result<String, String> {
    let before = crate::reshade::effects_seen();
    for techniques in [3, 1] {
        crate::reshade::effects_began();
        for _ in 0..techniques {
            crate::reshade::technique_drawn();
        }
        crate::reshade::effects_finished();
    }
    let after = crate::reshade::effects_seen();
    sim::probe::check(
        after.passes == before.passes + 2
            && after.last_techniques == 1
            && after.since_last.is_some_and(|since| since.as_secs() < 5),
        format!("{after:?}"),
    )
}
