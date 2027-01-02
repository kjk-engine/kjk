//! Precision frame-pacing helpers for FSR 3.1 Frame Generation:
//! - Windows high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`)
//!   with short final spin for sub-0.1 ms present precision,
//! - Windows DWM VBlank period & phase query (`DwmGetCompositionTimingInfo`),
//! - 12-sample trimmed-mean real-frame period estimator (resists single-frame spikes),
//! - VRR (`R - R^2 / 3600`) and Fixed-Refresh (`R / 2k`) pacing regimes with
//!   empirical `VK_KHR_present_wait` VRR detection and `KJK_VRR=auto|on|off`.

#[cfg(any(windows, target_os = "linux"))]
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Player/env override for VRR pacing detection (`KJK_VRR=auto|on|off`).
#[cfg(any(windows, target_os = "linux"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VrrOverride {
    Auto,
    On,
    Off,
}

#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn vrr_override() -> VrrOverride {
    static OVERRIDE: OnceLock<VrrOverride> = OnceLock::new();
    *OVERRIDE.get_or_init(|| {
        match std::env::var("KJK_VRR")
            .ok()
            .map(|v| v.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("1" | "on" | "true") => VrrOverride::On,
            Some("0" | "off" | "false") => VrrOverride::Off,
            _ => VrrOverride::Auto,
        }
    })
}

/// NVIDIA Reflex VRR ceiling formula: `floor(R - R^2 / 3600)`.
/// Keeps presented output strictly inside the VRR window so presents never
/// hit the VSync wall (e.g. 171 on 180 Hz, 157 on 165 Hz, 138 on 144 Hz,
/// 116 on 120 Hz).
pub(crate) fn vrr_cap_fps(refresh_hz: f64) -> u32 {
    if !refresh_hz.is_finite() || refresh_hz <= 1.0 {
        return 60;
    }
    let cap = refresh_hz - (refresh_hz * refresh_hz) / 3600.0;
    cap.floor().max(1.0) as u32
}

/// Inputs for one real+FG frame pair fed into [`TrimmedPacer::sample_paced`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct PacerSample {
    /// Wall clock when the pacer observed the GPU submission complete.
    pub completed: Instant,
    /// True when the GPU timeline semaphore had already reached its target
    /// value before the pacer finished presenting the previous job, meaning
    /// the pacer's own sleeps masked the true GPU completion time.
    pub already_done: bool,
    /// Measured CPU/render real-frame period excluding presenter handoff and
    /// slot-retire waits, when available.
    pub unthrottled_period: Option<Duration>,
    /// Latest measured total GPU work time (scene + FG), when available.
    pub gpu_period: Option<Duration>,
    /// Active real-frame limit period (e.g. `1 / real_cap_fps`), when set.
    pub frame_limit_period: Option<Duration>,
    pub reset: bool,
    pub safety_margin_ms: f64,
    pub variance_factor: f64,
}

/// Twelve-sample trimmed-mean estimator for the real-frame GPU completion
/// period. Drops the single smallest and single largest samples once at least
/// 4 samples exist so an isolated spike never stretches the next 10 pacing
/// intervals.
pub(crate) struct TrimmedPacer {
    previous: Option<Instant>,
    prev_already_done: bool,
    history: [f64; 12],
    len: usize,
    cursor: usize,
    resets: u64,
}

impl TrimmedPacer {
    pub(crate) fn new() -> Self {
        Self {
            previous: None,
            prev_already_done: false,
            history: [0.0; 12],
            len: 0,
            cursor: 0,
            resets: 0,
        }
    }

    /// Starts the measuring over. `resets` counts it when there was
    /// something measured to throw away, so a run of frames without
    /// generation counts once.
    pub(crate) fn reset(&mut self) {
        if self.previous.is_some() || self.len > 0 {
            self.resets = self.resets.saturating_add(1);
        }
        self.previous = None;
        self.prev_already_done = false;
        self.len = 0;
        self.cursor = 0;
    }

    pub(crate) fn resets(&self) -> u64 {
        self.resets
    }

    /// Records the completion of a real+FG frame pair and returns the target
    /// half-period `(interval, mean_real_period)` for pacing the interpolated
    /// and real presents evenly without locking onto the pacer's own sleeps.
    pub(crate) fn sample_paced(&mut self, input: PacerSample) -> (Duration, Duration) {
        if input.reset {
            self.reset();
            self.previous = Some(input.completed);
            self.prev_already_done = input.already_done;
            return (Duration::ZERO, Duration::ZERO);
        }
        let Some(prev) = self.previous.replace(input.completed) else {
            self.prev_already_done = input.already_done;
            return (Duration::ZERO, Duration::ZERO);
        };
        let prev_already = self.prev_already_done;
        self.prev_already_done = input.already_done;

        let raw_ms = input
            .completed
            .saturating_duration_since(prev)
            .as_secs_f64()
            * 1000.0;
        let work_ms = match (input.unthrottled_period, input.gpu_period) {
            (Some(u), Some(g)) => Some(u.max(g).as_secs_f64() * 1000.0),
            (Some(u), None) => Some(u.as_secs_f64() * 1000.0),
            (None, Some(g)) => Some(g.as_secs_f64() * 1000.0),
            (None, None) => None,
        };

        // When the GPU had already finished before the pacer finished its
        // previous sleeps (`already_done`), `raw_ms` measures our own pacing
        // sleeps instead of engine/GPU work. Feed the unthrottled engine/GPU
        // work period instead so a transient spike cannot lock the pacer into
        // a self-sustaining low framerate.
        let sample_ms = if input.already_done {
            work_ms.map(|w| w.min(raw_ms))
        } else if prev_already {
            Some(work_ms.map_or(raw_ms, |w| raw_ms.max(w)))
        } else {
            Some(raw_ms)
        };

        if let Some(dt_ms) = sample_ms {
            if !dt_ms.is_finite() || dt_ms <= 0.1 || dt_ms > 100.0 {
                self.len = 0;
                self.cursor = 0;
                self.resets = self.resets.saturating_add(1);
                return (Duration::ZERO, Duration::ZERO);
            }
            self.history[self.cursor] = dt_ms;
            self.cursor = (self.cursor + 1) % self.history.len();
            self.len = (self.len + 1).min(self.history.len());
        }
        if self.len == 0 {
            return (Duration::ZERO, Duration::ZERO);
        }

        let mut buf = [0.0f64; 12];
        buf[..self.len].copy_from_slice(&self.history[..self.len]);
        buf[..self.len].sort_by(f64::total_cmp);
        let slice = if self.len >= 4 {
            &buf[1..self.len - 1]
        } else {
            &buf[..self.len]
        };
        let n = slice.len() as f64;
        let mean_ms = slice.iter().sum::<f64>() / n;
        let stddev_ms = if slice.len() >= 2 {
            (slice
                .iter()
                .map(|x| {
                    let d = *x - mean_ms;
                    d * d
                })
                .sum::<f64>()
                / n)
                .sqrt()
        } else {
            0.0
        };
        let mut half_ms =
            (mean_ms * 0.5 - stddev_ms * input.variance_factor - input.safety_margin_ms).max(0.0);
        // Ceiling: when the GPU was already done before our sleeps finished,
        // never hold the interval above half of the slowest actual engine/GPU
        // work so recovery after a transient stall is immediate.
        if input.already_done
            && let Some(work_ms) = work_ms
            && work_ms.is_finite()
            && work_ms > 0.0
        {
            half_ms = half_ms.min(work_ms * 0.5);
        }
        // Floor: never pace faster than half of the active real-frame limit.
        if let Some(limit) = input.frame_limit_period {
            let floor_ms = (limit.as_secs_f64() * 500.0 - input.safety_margin_ms).max(0.0);
            if floor_ms.is_finite() {
                half_ms = half_ms.max(floor_ms);
            }
        }
        (
            Duration::from_secs_f64(half_ms / 1000.0),
            Duration::from_secs_f64(mean_ms / 1000.0),
        )
    }
}

/// Empirical VRR detector driven by `VK_KHR_present_wait` completion intervals.
/// On a fixed-refresh `Fifo` display, consecutive present completions quantize
/// onto integer multiples of `T_vblank` (`±0.45 ms`). On a VRR display
/// (G-Sync / FreeSync), completions land continuously off the fixed grid.
#[cfg(any(windows, target_os = "linux"))]
pub(crate) struct VrrDetector {
    override_mode: VrrOverride,
    last_completed: Option<Instant>,
    probes: u32,
    off_grid: u32,
    on_grid: u32,
    detected: Option<bool>,
}

#[cfg(any(windows, target_os = "linux"))]
impl VrrDetector {
    pub(crate) fn new() -> Self {
        let override_mode = vrr_override();
        let detected = match override_mode {
            VrrOverride::On => Some(true),
            VrrOverride::Off => Some(false),
            VrrOverride::Auto => None,
        };
        Self {
            override_mode,
            last_completed: None,
            probes: 0,
            off_grid: 0,
            on_grid: 0,
            detected,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.last_completed = None;
        if self.override_mode == VrrOverride::Auto {
            self.probes = 0;
            self.off_grid = 0;
            self.on_grid = 0;
            self.detected = None;
        }
    }

    pub(crate) fn is_vrr(&self) -> Option<bool> {
        self.detected
    }

    /// Observes a hardware-completed present timestamp from `vkWaitForPresentKHR`.
    /// Finalizes after at most 24 probes so `vkWaitForPresentKHR` never runs in
    /// steady-state (including when running at the display's refresh ceiling).
    pub(crate) fn observe(&mut self, completed: Instant, vblank_period: Option<Duration>) {
        if self.override_mode != VrrOverride::Auto || self.detected.is_some() {
            return;
        }
        let Some(prev) = self.last_completed.replace(completed) else {
            return;
        };
        self.probes = self.probes.saturating_add(1);
        let Some(vblank) = vblank_period else {
            if self.probes >= 24 {
                self.detected = Some(false);
            }
            return;
        };
        let vb_ms = vblank.as_secs_f64() * 1000.0;
        if !(2.0..=25.0).contains(&vb_ms) {
            if self.probes >= 24 {
                self.detected = Some(false);
            }
            return;
        }
        let dt_ms = completed.saturating_duration_since(prev).as_secs_f64() * 1000.0;
        if dt_ms >= vb_ms * 1.15 && dt_ms <= 60.0 {
            let nearest = (dt_ms / vb_ms).round() * vb_ms;
            let err_ms = (dt_ms - nearest).abs();
            if err_ms > 0.55 {
                self.off_grid = self.off_grid.saturating_add(1);
                self.on_grid = self.on_grid.saturating_sub(1);
            } else {
                self.on_grid = self.on_grid.saturating_add(1);
                self.off_grid = self.off_grid.saturating_sub(1);
            }
        }
        if self.off_grid >= 8 {
            self.detected = Some(true);
        } else if self.on_grid >= 16 || self.probes >= 24 {
            self.detected = Some(false);
        }
    }
}

/// Queries the desktop compositor's exact VBlank period (including fractional
/// refresh rates like 179.98 Hz / 119.98 Hz) on Windows via
/// `DwmGetCompositionTimingInfo`. Returns `None` if unavailable.
#[cfg(target_os = "windows")]
pub(crate) fn dwm_vblank_period() -> Option<Duration> {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct UnsignedRatio {
        numerator: u32,
        denominator: u32,
    }

    // Exact layout of Win32 `DWM_TIMING_INFO` (292 bytes on x86_64 with
    // `#pragma pack(1)` on Windows SDK `dwmapi.h`).
    #[repr(C, packed(1))]
    struct DwmTimingInfo {
        cb_size: u32,
        rate_refresh: UnsignedRatio,
        qpc_refresh_period: u64,
        rate_compose: UnsignedRatio,
        qpc_vblank: u64,
        c_refresh: u64,
        c_dx_refresh: u32,
        qpc_compose: u64,
        c_frame: u64,
        c_dx_present: u32,
        c_refresh_frame: u64,
        c_frame_submitted: u64,
        c_dx_present_submitted: u32,
        c_frame_confirmed: u64,
        c_dx_present_confirmed: u32,
        c_refresh_confirmed: u64,
        c_dx_refresh_confirmed: u32,
        c_frames_late: u64,
        c_frames_outstanding: u32,
        c_frame_displayed: u64,
        qpc_frame_displayed: u64,
        c_refresh_frame_displayed: u64,
        c_frame_complete: u64,
        qpc_frame_complete: u64,
        c_frame_pending: u64,
        qpc_frame_pending: u64,
        c_frames_displayed: u64,
        c_frames_complete: u64,
        c_frames_pending: u64,
        c_frames_available: u64,
        c_frames_dropped: u64,
        c_frames_missed: u64,
        c_refresh_next_displayed: u64,
        c_refresh_next_presented: u64,
        c_refreshes_displayed: u64,
        c_refreshes_presented: u64,
        c_refresh_started: u64,
        c_pixels_received: u64,
        c_pixels_drawn: u64,
        c_buffers_empty: u64,
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmGetCompositionTimingInfo(
            hwnd: *mut core::ffi::c_void,
            timing_info: *mut DwmTimingInfo,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryPerformanceFrequency(freq: *mut i64) -> i32;
    }

    let mut freq = 0i64;
    if unsafe { QueryPerformanceFrequency(&mut freq) } == 0 || freq <= 0 {
        return None;
    }
    let mut info: DwmTimingInfo = unsafe { core::mem::zeroed() };
    info.cb_size = core::mem::size_of::<DwmTimingInfo>() as u32;
    let hr = unsafe { DwmGetCompositionTimingInfo(core::ptr::null_mut(), &mut info) };
    if hr < 0 {
        return None;
    }
    let period_ticks = info.qpc_refresh_period;
    if period_ticks == 0 {
        return None;
    }
    let secs = period_ticks as f64 / freq as f64;
    if !(0.001..=0.05).contains(&secs) {
        return None;
    }
    Some(Duration::from_secs_f64(secs))
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn dwm_vblank_period() -> Option<Duration> {
    None
}

/// Reusable high-resolution sleep/spin waiter. On Windows 10 1803+, uses
/// `CreateWaitableTimerExW(..., CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, ...)`
/// to achieve ~0.05 ms wakeups before a short 500 us spin.
pub(crate) struct HighResWaiter {
    #[cfg(target_os = "windows")]
    timer: Option<*mut core::ffi::c_void>,
}

// SAFETY: The Win32 waitable timer handle is owned exclusively by the single
// `fg_presenter` thread after construction.
unsafe impl Send for HighResWaiter {}

impl HighResWaiter {
    pub(crate) fn new() -> Self {
        #[cfg(target_os = "windows")]
        let timer = {
            const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x0000_0002;
            const TIMER_ALL_ACCESS: u32 = 0x001F_0003;
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn CreateWaitableTimerExW(
                    attrs: *const core::ffi::c_void,
                    name: *const u16,
                    flags: u32,
                    desired_access: u32,
                ) -> *mut core::ffi::c_void;
            }
            let h = unsafe {
                CreateWaitableTimerExW(
                    core::ptr::null(),
                    core::ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            };
            (!h.is_null()).then_some(h)
        };
        Self {
            #[cfg(target_os = "windows")]
            timer,
        }
    }

    pub(crate) fn wait_until(&self, target: Instant, stop: &AtomicBool) {
        let spin_window = Duration::from_micros(600);
        while let Some(remaining) = target.checked_duration_since(Instant::now()) {
            if stop.load(Ordering::Acquire) {
                break;
            }
            if remaining > spin_window {
                let sleep_for = (remaining - spin_window).min(Duration::from_millis(8));
                #[cfg(target_os = "windows")]
                if let Some(handle) = self.timer {
                    sleep_waitable_timer(handle, sleep_for);
                    continue;
                }
                std::thread::sleep(sleep_for.min(Duration::from_millis(1)));
            } else {
                std::hint::spin_loop();
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn sleep_waitable_timer(handle: *mut core::ffi::c_void, dur: Duration) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetWaitableTimer(
            h_timer: *mut core::ffi::c_void,
            due_time: *const i64,
            period: i32,
            completion: *const core::ffi::c_void,
            arg: *const core::ffi::c_void,
            resume: i32,
        ) -> i32;
        fn WaitForSingleObject(handle: *mut core::ffi::c_void, ms: u32) -> u32;
    }
    // Negative 100-nanosecond units = relative wait.
    let ticks_100ns = -((dur.as_nanos() / 100).max(1) as i64);
    unsafe {
        if SetWaitableTimer(
            handle,
            &ticks_100ns,
            0,
            core::ptr::null(),
            core::ptr::null(),
            0,
        ) != 0
        {
            WaitForSingleObject(handle, 50);
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for HighResWaiter {
    fn drop(&mut self) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
        }
        if let Some(handle) = self.timer.take() {
            unsafe {
                CloseHandle(handle);
            }
        }
    }
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    let stall_recovery = || {
        let mut pacer = TrimmedPacer::new();
        let mut t = Instant::now();
        let normal_real = Duration::from_secs_f64(1.0 / 82.5);
        let gpu = Duration::from_millis(2);
        let limit = Some(normal_real);
        for i in 0..12 {
            t += normal_real;
            let _ = pacer.sample_paced(PacerSample {
                completed: t,
                already_done: false,
                unthrottled_period: Some(normal_real),
                gpu_period: Some(gpu),
                frame_limit_period: limit,
                reset: i == 0,
                safety_margin_ms: 0.1,
                variance_factor: 0.1,
            });
        }
        let resets_before = pacer.resets();
        let stall = Duration::from_millis(60);
        let mut interval = Duration::ZERO;
        for _ in 0..4 {
            t += stall;
            (interval, _) = pacer.sample_paced(PacerSample {
                completed: t,
                already_done: false,
                unthrottled_period: Some(stall),
                gpu_period: Some(stall),
                frame_limit_period: limit,
                reset: false,
                safety_margin_ms: 0.1,
                variance_factor: 0.1,
            });
        }
        let peak_ms = interval.as_secs_f64() * 1000.0;
        for _ in 0..15 {
            let sleep_pair = interval * 2;
            let elapsed = sleep_pair.max(normal_real);
            let already_done = sleep_pair > normal_real;
            t += elapsed;
            (interval, _) = pacer.sample_paced(PacerSample {
                completed: t,
                already_done,
                unthrottled_period: Some(normal_real),
                gpu_period: Some(gpu),
                frame_limit_period: limit,
                reset: false,
                safety_margin_ms: 0.1,
                variance_factor: 0.1,
            });
        }
        let recovered_ms = interval.as_secs_f64() * 1000.0;
        let resets_after = pacer.resets();
        check(
            peak_ms > 10.0 && (5.7..=6.2).contains(&recovered_ms) && resets_after == resets_before,
            format!(
                "peak {peak_ms:.2} ms -> recovered {recovered_ms:.2} ms, resets {resets_before} -> {resets_after}"
            ),
        )
    };

    let gpu_bottleneck = || {
        let mut pacer = TrimmedPacer::new();
        let mut t = Instant::now();
        let slow_gpu = Duration::from_millis(25);
        let fast_cpu = Duration::from_millis(6);
        let limit = Some(Duration::from_secs_f64(1.0 / 82.5));
        let mut interval = Duration::ZERO;
        for i in 0..16 {
            t += slow_gpu;
            (interval, _) = pacer.sample_paced(PacerSample {
                completed: t,
                already_done: false,
                unthrottled_period: Some(fast_cpu),
                gpu_period: Some(slow_gpu),
                frame_limit_period: limit,
                reset: i == 0,
                safety_margin_ms: 0.1,
                variance_factor: 0.1,
            });
        }
        let interval_ms = interval.as_secs_f64() * 1000.0;
        check(
            (12.0..=12.6).contains(&interval_ms),
            format!("25 ms GPU bottleneck paced at {interval_ms:.2} ms half-frame"),
        )
    };

    let counted_resets = || {
        let mut pacer = TrimmedPacer::new();
        let mut t = Instant::now();
        let mut frame = |pacer: &mut TrimmedPacer, reset| {
            t += Duration::from_millis(12);
            let _ = pacer.sample_paced(PacerSample {
                completed: t,
                already_done: false,
                unthrottled_period: None,
                gpu_period: None,
                frame_limit_period: None,
                reset,
                safety_margin_ms: 0.1,
                variance_factor: 0.1,
            });
        };
        frame(&mut pacer, true);
        frame(&mut pacer, false);
        let first = pacer.resets();
        // Ten frames shown without generation, as in a menu.
        for _ in 0..10 {
            pacer.reset();
        }
        let menu = pacer.resets();
        frame(&mut pacer, false);
        // A camera cut: the presenter resets, and the sample says so too.
        pacer.reset();
        frame(&mut pacer, true);
        let cut = pacer.resets();
        check(
            [first, menu, cut] == [0, 1, 2],
            format!("{first} resets at the start, {menu} after a menu, {cut} after a camera cut"),
        )
    };

    vec![
        ("pacer counts each reset once", counted_resets()),
        (
            "pacer recovers from 60 ms stall without reset or self-sleep lock",
            stall_recovery(),
        ),
        (
            "pacer tracks sustained 25 ms GPU bottleneck accurately",
            gpu_bottleneck(),
        ),
    ]
}
