//! AMD FSR 3.1 Frame Generation (`display.frame_gen`), powered by the
//! MIT-licensed `sp-fidelity` port of AMD FidelityFX SDK 1.1.4 optical flow
//! and frame interpolation.
//!
//! Frame generation operates on the post-tonemapped, post-sharpened,
//! strictly HUD-less scene frame (`SceneCamera`), always running
//! `ffx_frame_interpolation_prepare` with full world-space camera basis
//! vectors so it works identically with every single-sample anti-aliasing and
//! upscaling choice (FSR 3.1, DLSS, TAA, kjk's upscaler, and native `Msaa(1)`).
//!
//! UI composition (`fg_present_compose.wgsl`, matching `ui_over.wesl`) runs
//! synchronously on the render thread into immutable per-slot textures before
//! handing both the interpolated frame (`N - 0.5`) and real frame (`N`) to a
//! paced presentation thread (`presenter`), eliminating any race with
//! `ScreensCamera` redrawing `screens` on frame `N + 1`.
//!
//! Environment overrides and diagnostics:
//! - `KJK_FG=off|fsr3` overrides the saved `display.frame_gen` setting.
//! - `KJK_FG_OUTGOING=0|1` disables or enables `sp-fidelity`'s SDK-P34
//!   outgoing-geometry reconstruction (default `1`).
//! - `KJK_FG_DEBUG=tear,pacing,reset,view,only_gen` enables AMD's diagnostic
//!   overlays and generated-only presentation.
//! - `KJK_FG_FAIL=1` forces context creation to fail, to verify automatic
//!   fallback to normal 1x presentation.
//! - `KJK_FG_DUMP_DIR=<dir>` writes paired `frame_NNNN_real.png` and
//!   `frame_NNNN_gen.png` captures for visual verification.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bevy::prelude::*;

pub mod gate;

#[cfg(feature = "fsr")]
mod compose;
#[cfg(feature = "fsr")]
pub mod pacing;
#[cfg(feature = "fsr")]
mod presenter;
#[cfg(feature = "fsr")]
mod render;
#[cfg(feature = "fsr")]
mod tell;
#[cfg(all(feature = "fsr", any(windows, target_os = "linux")))]
mod vk_present;
#[cfg(feature = "fsr")]
pub mod worker;

pub use gate::{FgFrameAction, GateInputs, evaluate_gate};

#[cfg(feature = "fsr")]
pub(crate) use compose::{ComposeUiInputs, FgComposeSnapshot, FgDeferredNoise};
#[cfg(feature = "fsr")]
pub use render::FrameGenPlugin;

#[cfg(not(feature = "fsr"))]
pub struct FrameGenPlugin;

#[cfg(not(feature = "fsr"))]
impl Plugin for FrameGenPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FrameGenStatus>()
            .init_resource::<ActiveFrameGen>();
    }
}

/// Player choice for frame generation (`display.frame_gen`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FrameGenMode {
    #[default]
    Off,
    Fsr3,
}

impl FrameGenMode {
    pub fn named(value: &str) -> FrameGenMode {
        match value.trim().to_ascii_lowercase().as_str() {
            "fsr3" | "fsr" | "on" | "1" | "true" => FrameGenMode::Fsr3,
            _ => FrameGenMode::Off,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            FrameGenMode::Off => "off",
            FrameGenMode::Fsr3 => "fsr3",
        }
    }

    pub fn enabled(self) -> bool {
        matches!(self, FrameGenMode::Fsr3)
    }
}

/// Optional env override (`KJK_FG=off|fsr3`).
pub fn env_override() -> Option<FrameGenMode> {
    static OVERRIDE: OnceLock<Option<FrameGenMode>> = OnceLock::new();
    *OVERRIDE.get_or_init(|| {
        let raw = std::env::var("KJK_FG").ok()?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        Some(FrameGenMode::named(trimmed))
    })
}

/// Diagnostic flags parsed from `KJK_FG_DEBUG` (comma-separated:
/// `tear`, `pacing`, `reset`, `view`, `only_gen`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FgDebugFlags {
    pub tear_lines: bool,
    pub pacing_lines: bool,
    pub reset_indicators: bool,
    pub debug_view: bool,
    pub only_generated: bool,
}

impl FgDebugFlags {
    pub fn from_env() -> FgDebugFlags {
        static FLAGS: OnceLock<FgDebugFlags> = OnceLock::new();
        *FLAGS.get_or_init(|| {
            let Ok(raw) = std::env::var("KJK_FG_DEBUG") else {
                return FgDebugFlags::default();
            };
            let mut flags = FgDebugFlags::default();
            for token in raw.split([',', ' ', ';']) {
                match token.trim().to_ascii_lowercase().as_str() {
                    "tear" | "tear_lines" => flags.tear_lines = true,
                    "pacing" | "pacing_lines" => flags.pacing_lines = true,
                    "reset" | "reset_indicators" => flags.reset_indicators = true,
                    "view" | "debug_view" => flags.debug_view = true,
                    "only_gen" | "only_generated" | "only" => flags.only_generated = true,
                    _ => {}
                }
            }
            flags
        })
    }
}

/// Whether `sp-fidelity`'s SDK-P34 outgoing-geometry reconstruction is enabled
/// (`KJK_FG_OUTGOING=0` disables it for A/B testing; default `true`).
pub fn outgoing_reconstruction_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        !matches!(
            std::env::var("KJK_FG_OUTGOING")
                .ok()
                .map(|v| v.trim().to_ascii_lowercase())
                .as_deref(),
            Some("0" | "false" | "off")
        )
    })
}

/// Optional directory for saving real + generated PNG pairs (`KJK_FG_DUMP_DIR`).
pub fn dump_dir() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let raw = std::env::var("KJK_FG_DUMP_DIR").ok()?;
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
    })
    .as_ref()
}

/// Number of generated frames to skip before writing `KJK_FG_DUMP_DIR` pairs
/// (`KJK_FG_DUMP_SKIP`, default `0`).
pub fn dump_skip() -> u64 {
    static SKIP: OnceLock<u64> = OnceLock::new();
    *SKIP.get_or_init(|| {
        std::env::var("KJK_FG_DUMP_SKIP")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    })
}

/// Current lifecycle state of frame generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameGenNow {
    Disabled,
    Unsupported,
    Starting,
    Ready,
    Failed,
}

/// Why frame generation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameGenFailure {
    pub at_start: bool,
    pub reason: String,
}

/// Rolling telemetry snapshot for `report_perf.rs` and `DumpFacts`.
#[derive(Clone, Debug, Default)]
pub struct FrameGenTelemetry {
    pub presented_fps: Option<f64>,
    pub present_p50_ms: Option<f64>,
    pub present_p95_ms: Option<f64>,
    pub present_p99_ms: Option<f64>,
    pub present_max_ms: Option<f64>,
    pub fg_gpu_p50_ms: Option<f64>,
    pub fg_gpu_p95_ms: Option<f64>,
    pub fg_gpu_max_ms: Option<f64>,
    pub pacer_interval_ms: Option<f64>,
    pub pacer_resets: u64,
    pub generated_frames: u64,
    pub bypass_frames: u64,
    pub reset_frames: u64,
    pub last_action: &'static str,
}

/// Shared main/render/presenter status for frame generation.
#[derive(Resource, Clone, Default)]
pub struct FrameGenStatus(Arc<Shared>);

struct Shared {
    supported: AtomicBool,
    ready: AtomicBool,
    active_generating: AtomicBool,
    /// Detected VRR state on `Q_pres`: 0 = unknown, 1 = fixed refresh, 2 = VRR active.
    vrr_state: std::sync::atomic::AtomicU8,
    /// Active real-frame limit in FPS from `display::pace` (`0` = uncapped).
    real_frame_limit_fps: AtomicU32,
    /// Latest measured scene GPU time in microseconds (`0` = unknown).
    scene_gpu_us: AtomicU64,
    /// Latest measured FG GPU time in microseconds (`0` = unknown).
    fg_gpu_us: AtomicU64,
    /// Latest pacer half-interval in microseconds (`0` = unpaced).
    pacer_interval_us: AtomicU64,
    pacer_resets: AtomicU64,
    failure: Mutex<Option<FrameGenFailure>>,
    failures: AtomicU32,
    attempt: AtomicU32,
    generated_frames: AtomicU64,
    bypass_frames: AtomicU64,
    reset_frames: AtomicU64,
    last_action: Mutex<&'static str>,
    present_intervals_ms: Mutex<VecDeque<f64>>,
    fg_gpu_samples_ms: Mutex<VecDeque<f64>>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            supported: AtomicBool::new(cfg!(feature = "fsr")),
            ready: AtomicBool::new(false),
            active_generating: AtomicBool::new(false),
            vrr_state: std::sync::atomic::AtomicU8::new(0),
            real_frame_limit_fps: AtomicU32::new(0),
            scene_gpu_us: AtomicU64::new(0),
            fg_gpu_us: AtomicU64::new(0),
            pacer_interval_us: AtomicU64::new(0),
            pacer_resets: AtomicU64::new(0),
            failure: Mutex::new(None),
            failures: AtomicU32::new(0),
            attempt: AtomicU32::new(0),
            generated_frames: AtomicU64::new(0),
            bypass_frames: AtomicU64::new(0),
            reset_frames: AtomicU64::new(0),
            last_action: Mutex::new("disabled"),
            present_intervals_ms: Mutex::new(VecDeque::with_capacity(600)),
            fg_gpu_samples_ms: Mutex::new(VecDeque::with_capacity(300)),
        }
    }
}

const TELEMETRY_WINDOW: usize = 600;

impl FrameGenStatus {
    fn failure_slot(&self) -> std::sync::MutexGuard<'_, Option<FrameGenFailure>> {
        self.0
            .failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn supported(&self) -> bool {
        self.0.supported.load(Ordering::Acquire)
    }

    pub fn set_supported(&self, supported: bool) {
        self.0.supported.store(supported, Ordering::Release);
    }

    pub fn now(&self, wanted: bool) -> FrameGenNow {
        if !self.supported() {
            FrameGenNow::Unsupported
        } else if self.failure_slot().is_some() {
            FrameGenNow::Failed
        } else if !wanted {
            FrameGenNow::Disabled
        } else if self.0.ready.load(Ordering::Acquire) {
            FrameGenNow::Ready
        } else {
            FrameGenNow::Starting
        }
    }

    pub fn failure(&self) -> Option<FrameGenFailure> {
        self.failure_slot().clone()
    }

    pub fn failures(&self) -> u32 {
        self.0.failures.load(Ordering::Acquire)
    }

    pub fn fail(&self, at_start: bool, reason: String) {
        let mut slot = self.failure_slot();
        if slot.is_none() {
            *slot = Some(FrameGenFailure { at_start, reason });
            self.0.ready.store(false, Ordering::Release);
            self.0.active_generating.store(false, Ordering::Release);
            self.0.failures.fetch_add(1, Ordering::AcqRel);
        }
    }

    pub fn retry(&self) {
        let mut slot = self.failure_slot();
        if slot.take().is_some() {
            self.0.attempt.fetch_add(1, Ordering::AcqRel);
        }
    }

    pub fn is_actively_generating(&self) -> bool {
        self.0.active_generating.load(Ordering::Acquire)
    }

    /// Returns `Some(true)` if VRR is detected/forced, `Some(false)` for fixed
    /// refresh, or `None` if unknown.
    pub fn vrr_active(&self) -> Option<bool> {
        match self.0.vrr_state.load(Ordering::Acquire) {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        }
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn set_vrr_active(&self, vrr: Option<bool>) {
        let code = match vrr {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        self.0.vrr_state.store(code, Ordering::Release);
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn set_actively_generating(&self, active: bool) {
        self.0.active_generating.store(active, Ordering::Release);
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn set_ready(&self, ready: bool) {
        self.0.ready.store(ready, Ordering::Release);
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn attempt(&self) -> u32 {
        self.0.attempt.load(Ordering::Acquire)
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn record_action(&self, action: FgFrameAction) {
        let label = match action {
            FgFrameAction::Disabled => "disabled",
            FgFrameAction::Bypass(why) => {
                self.0.bypass_frames.fetch_add(1, Ordering::Relaxed);
                why
            }
            FgFrameAction::Reset(why) => {
                self.0.reset_frames.fetch_add(1, Ordering::Relaxed);
                why
            }
            FgFrameAction::Generate => {
                self.0.generated_frames.fetch_add(1, Ordering::Relaxed);
                "generate"
            }
        };
        *self
            .0
            .last_action
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = label;
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn record_present_interval_ms(&self, ms: f64) {
        if !ms.is_finite() || ms <= 0.0 || ms > 500.0 {
            return;
        }
        let mut ring = self
            .0
            .present_intervals_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if ring.len() >= TELEMETRY_WINDOW {
            ring.pop_front();
        }
        ring.push_back(ms);
    }

    pub(crate) fn set_real_frame_limit_fps(&self, fps: Option<u32>) {
        self.0
            .real_frame_limit_fps
            .store(fps.unwrap_or(0), Ordering::Release);
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn real_frame_limit_period(&self) -> Option<std::time::Duration> {
        let fps = self.0.real_frame_limit_fps.load(Ordering::Acquire);
        (fps > 0).then(|| std::time::Duration::from_secs_f64(1.0 / f64::from(fps)))
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn set_scene_gpu_ms(&self, ms: Option<f64>) {
        let us = ms
            .filter(|v| v.is_finite() && *v > 0.0 && *v < 500.0)
            .map_or(0, |v| (v * 1000.0).round() as u64);
        self.0.scene_gpu_us.store(us, Ordering::Release);
    }

    /// Total recent GPU work time (scene render graph + FG/compose passes).
    /// `GpuLoad` ends its timestamp query before `FgPresenter::present` submits
    /// `fg_cmd + compose`, so the two spans do not overlap on the GPU timeline.
    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn total_gpu_period(&self) -> Option<std::time::Duration> {
        let scene = self.0.scene_gpu_us.load(Ordering::Acquire);
        let fg = self.0.fg_gpu_us.load(Ordering::Acquire);
        let total = scene.saturating_add(fg);
        (total > 0).then(|| std::time::Duration::from_micros(total))
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn record_pacer(&self, interval: std::time::Duration, resets: u64) {
        self.0
            .pacer_interval_us
            .store(interval.as_micros() as u64, Ordering::Release);
        self.0.pacer_resets.store(resets, Ordering::Release);
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn record_fg_gpu_ms(&self, ms: f64) {
        if !ms.is_finite() || ms <= 0.0 || ms > 500.0 {
            return;
        }
        self.0
            .fg_gpu_us
            .store((ms * 1000.0).round() as u64, Ordering::Release);
        let mut ring = self
            .0
            .fg_gpu_samples_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if ring.len() >= 300 {
            ring.pop_front();
        }
        ring.push_back(ms);
    }

    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub(crate) fn clear_present_intervals(&self) {
        self.0
            .present_intervals_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    pub fn telemetry(&self) -> FrameGenTelemetry {
        let ring = self
            .0
            .present_intervals_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut samples: Vec<f64> = ring.iter().copied().collect();
        drop(ring);
        let (presented_fps, p50, p95, p99, max) = if samples.len() >= 4 {
            let sum: f64 = samples.iter().sum();
            let mean = sum / samples.len() as f64;
            samples.sort_by(f64::total_cmp);
            let pct = |p: f64| -> f64 {
                let idx = ((samples.len() - 1) as f64 * p).round() as usize;
                samples[idx.min(samples.len() - 1)]
            };
            (
                (mean > 0.0).then_some(1000.0 / mean),
                Some(pct(0.50)),
                Some(pct(0.95)),
                Some(pct(0.99)),
                samples.last().copied(),
            )
        } else {
            (None, None, None, None, None)
        };
        let fg_ring = self
            .0
            .fg_gpu_samples_ms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut fg_samples: Vec<f64> = fg_ring.iter().copied().collect();
        drop(fg_ring);
        let (fg_p50, fg_p95, fg_max) = if fg_samples.len() >= 4 {
            fg_samples.sort_by(f64::total_cmp);
            let pct = |p: f64| -> f64 {
                let idx = ((fg_samples.len() - 1) as f64 * p).round() as usize;
                fg_samples[idx.min(fg_samples.len() - 1)]
            };
            (Some(pct(0.50)), Some(pct(0.95)), fg_samples.last().copied())
        } else {
            (None, None, None)
        };
        let pacer_us = self.0.pacer_interval_us.load(Ordering::Acquire);
        FrameGenTelemetry {
            presented_fps,
            present_p50_ms: p50,
            present_p95_ms: p95,
            present_p99_ms: p99,
            present_max_ms: max,
            fg_gpu_p50_ms: fg_p50,
            fg_gpu_p95_ms: fg_p95,
            fg_gpu_max_ms: fg_max,
            pacer_interval_ms: (pacer_us > 0).then(|| pacer_us as f64 / 1000.0),
            pacer_resets: self.0.pacer_resets.load(Ordering::Acquire),
            generated_frames: self.0.generated_frames.load(Ordering::Relaxed),
            bypass_frames: self.0.bypass_frames.load(Ordering::Relaxed),
            reset_frames: self.0.reset_frames.load(Ordering::Relaxed),
            last_action: *self
                .0
                .last_action
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        }
    }
}

/// Main-world and render-world summary of whether frame generation wants the
/// current frame to stay HUD-less (`Generate` or `Reset`).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveFrameGen {
    pub action: FgFrameAction,
    /// True when FG is enabled & healthy on this window (even if this single
    /// frame is bypassed for a menu or fade).
    pub presenter_attached: bool,
}

impl ActiveFrameGen {
    /// True when `SceneCamera` must stay HUD-less and defer UI/noise into
    /// `fg_present_compose`.
    pub fn hudless(&self) -> bool {
        matches!(
            self.action,
            FgFrameAction::Generate | FgFrameAction::Reset(_)
        )
    }

    /// True when this frame will produce an interpolated frame (2x presented rate).
    pub fn generating(&self) -> bool {
        matches!(self.action, FgFrameAction::Generate)
    }
}
