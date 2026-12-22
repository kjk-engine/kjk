//! Deterministic per-frame state machine deciding whether FSR 3.1 Frame
//! Generation should be disabled, bypassed (1x real frame), reset (prime
//! history on a cut without interpolating), or actively generating (2x).

/// Per-frame decision for the frame generation pipeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FgFrameAction {
    /// FG is off in settings, unsupported on this device/AA mode, or faulted.
    #[default]
    Disabled,
    /// Present 1x real frame directly (draining any queued interpolated frame)
    /// and mark the next eligible frame for a history reset.
    Bypass(&'static str),
    /// Dispatch prepare + optical flow + interpolation with `reset = true` so
    /// history is primed cleanly without interpolating across a discontinuity.
    Reset(&'static str),
    /// Normal 2x frame generation: synthesize frame `N - 0.5` and present
    /// paced `(N - 0.5, N)`.
    Generate,
}

/// All inputs considered by [`evaluate_gate`]. Pure data so approved unit tests
/// can exercise every edge case deterministically without a GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GateInputs {
    pub enabled_in_settings: bool,
    pub device_supported: bool,
    pub worker_failed: bool,
    pub msaa_samples: u32,
    pub headless: bool,
    pub external_fg_conflict: bool,
    pub loading_active: bool,
    pub movie_or_splash_active: bool,
    pub fade_alpha: f32,
    pub ui_open: bool,
    pub world_still_active: bool,
    pub window_focused: bool,
    pub window_width: u32,
    pub window_height: u32,
    pub photo_mode_stopped: bool,
    pub bare_capture: bool,
    pub screenshot_pending: bool,
    pub reshade_depth_debug: bool,
    pub has_scene_camera: bool,
    pub temporal_cut: bool,
    pub config_or_size_changed: bool,
    pub frame_dt_ms: f32,
    pub previous_was_generating_or_reset: bool,
}

/// Minimum physical dimensions for frame generation (matches `crate::display::SMALLEST_WINDOW`).
pub const MIN_FG_WIDTH: u32 = 320;
pub const MIN_FG_HEIGHT: u32 = 240;

/// Frame time delta above which AMD's pacer & optical flow should reset (100 ms).
pub const STALL_RESET_MS: f32 = 100.0;

/// Fade alpha threshold above which `FadeCamera` is visible and FG bypasses so
/// `VideoGrade`-over-fade matches non-FG rendering exactly.
pub const FADE_BYPASS_ALPHA: f32 = 1e-4;

/// Evaluates the frame-generation gate in strict priority order.
pub fn evaluate_gate(input: &GateInputs) -> FgFrameAction {
    if !input.enabled_in_settings
        || !input.device_supported
        || input.worker_failed
        || input.msaa_samples > 1
        || input.headless
        || input.external_fg_conflict
    {
        return FgFrameAction::Disabled;
    }

    if !input.has_scene_camera {
        return FgFrameAction::Bypass("no_scene_camera");
    }
    if input.loading_active {
        return FgFrameAction::Bypass("loading");
    }
    if input.movie_or_splash_active {
        return FgFrameAction::Bypass("movie_or_splash");
    }
    if input.fade_alpha > FADE_BYPASS_ALPHA {
        return FgFrameAction::Bypass("fade");
    }
    if input.world_still_active {
        return FgFrameAction::Bypass("docked_still");
    }
    if input.ui_open {
        return FgFrameAction::Bypass("ui_open");
    }
    if !input.window_focused {
        return FgFrameAction::Bypass("unfocused");
    }
    if input.window_width < MIN_FG_WIDTH || input.window_height < MIN_FG_HEIGHT {
        return FgFrameAction::Bypass("small_window");
    }
    if input.photo_mode_stopped {
        return FgFrameAction::Bypass("photo_paused");
    }
    if input.bare_capture {
        return FgFrameAction::Bypass("bare_capture");
    }
    if input.screenshot_pending {
        return FgFrameAction::Bypass("screenshot");
    }
    if input.reshade_depth_debug {
        return FgFrameAction::Bypass("reshade_depth_debug");
    }

    if !input.previous_was_generating_or_reset {
        return FgFrameAction::Reset("resume");
    }
    if input.config_or_size_changed {
        return FgFrameAction::Reset("resize_or_mode");
    }
    if input.temporal_cut {
        return FgFrameAction::Reset("camera_cut");
    }
    if input.frame_dt_ms > STALL_RESET_MS {
        return FgFrameAction::Reset("stall");
    }

    FgFrameAction::Generate
}
