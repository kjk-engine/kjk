use std::collections::VecDeque;
use std::sync::Arc;

use sim::{Presented, Snapshot, TickRate};

pub(crate) const VIEW_HISTORY_MAX: usize = 32;
const VIEW_FRAME_MIN_MS: f64 = 4.0;
const VIEW_FRAME_MAX_MS: f64 = 64.0;
const VIEW_CADENCE_FRAMES: usize = 16;
const VIEW_JITTER_TICKS: f64 = 1.5;
const VIEW_RATE_ALPHA: f64 = 0.25;
const VIEW_RATE_MIN: f64 = 0.1;
const VIEW_ERR_GAIN: f64 = 0.25;
const VIEW_SLEW_SLOW: f64 = 0.15;
const VIEW_SLEW_FAST: f64 = 0.20;
const VIEW_SNAP_BEHIND_MS: f64 = 64.0;

pub fn view_ms(presented: &Presented) -> f64 {
    let (previous, current) = (presented.previous(), presented.current());
    previous.time_ms as f64
        + (current.time_ms as f64 - previous.time_ms as f64) * f64::from(presented.alpha())
}

/// Pending simulation time (ms) between `last` and `issued_tick` + `clock_alpha`.
///
/// Computed as a relative duration rather than an absolute `rate.time_ms(issued_tick)`
/// so `ViewClock` stays strictly in `Snapshot::time_ms` coordinates even when
/// `Snapshot::time_ms` diverges from `rate.time_ms(tick)` (reloaded saves or
/// tactical breaks `Action::Break`..`Action::Resume`).
pub(crate) fn in_flight_ms(
    rate: TickRate,
    last: &Snapshot,
    issued_tick: u64,
    clock_alpha: f32,
    paused: bool,
) -> f64 {
    if paused || last.paused_by.is_some() {
        return 0.0;
    }
    let issued_tick = issued_tick.max(last.tick);
    let pending_ms = rate
        .time_ms(issued_tick)
        .saturating_sub(rate.time_ms(last.tick));
    let next_tick_ms = f64::from(rate.msec(issued_tick + 1));
    pending_ms as f64 + f64::from(clock_alpha.clamp(0.0, 1.0)) * next_tick_ms
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewMode {
    Sync,
    Async,
    CatchUp,
}

pub(crate) struct FrameIn<'a> {
    pub dt_ms: f64,
    pub scale: f32,
    pub tick_ms: f64,
    pub in_flight_ms: f64,
    pub newest_landed: &'a Arc<Snapshot>,
    pub queued: bool,
    pub saturated: bool,
    pub paused: bool,
    pub snap_to_sync: bool,
    pub caught_up: bool,
    pub current_view_ms: f64,
}

pub(crate) struct PresentedFrame {
    pub presented: Option<Presented>,
    pub held: bool,
}

/// Monotonic presentation clock for `KJK_STEP_ASYNC`. A frame whose issued
/// ticks all landed (`FrameIn::caught_up`) is drawn one tick behind issued
/// time, as sync mode draws it. Otherwise the clock trails issued time by the
/// recent frame cadence plus a jitter margin (or follows the measured landing
/// rate behind the newest landed tick when saturated), so views advance in
/// lockstep with real frame deltas without extrapolating past landed ticks.
///
/// The cadence is the second longest of the last `VIEW_CADENCE_FRAMES` frame
/// times: a steady uneven cadence (VSync, ProMotion) is covered, while a single
/// hitch is ignored and stops counting 16 frames later.
pub(crate) struct ViewClock {
    history: VecDeque<Arc<Snapshot>>,
    mode: ViewMode,
    render_ms: f64,
    recent_frames: VecDeque<f64>,
    landing_rate: f64,
    last_newest_ms: f64,
}

impl ViewClock {
    pub(crate) fn new(initial: Arc<Snapshot>) -> Self {
        let start_ms = initial.time_ms as f64;
        Self {
            history: VecDeque::from([initial]),
            mode: ViewMode::Sync,
            render_ms: start_ms,
            recent_frames: VecDeque::with_capacity(VIEW_CADENCE_FRAMES),
            landing_rate: 1.0,
            last_newest_ms: start_ms,
        }
    }

    pub(crate) fn reset(&mut self, initial: Arc<Snapshot>) {
        let start_ms = initial.time_ms as f64;
        self.history.clear();
        self.history.push_back(initial);
        self.mode = ViewMode::Sync;
        self.render_ms = start_ms;
        self.recent_frames.clear();
        self.landing_rate = 1.0;
        self.last_newest_ms = start_ms;
    }

    pub(crate) fn push(&mut self, snapshot: Arc<Snapshot>) {
        if self
            .history
            .back()
            .is_some_and(|back| back.tick >= snapshot.tick)
        {
            return;
        }
        self.history.push_back(snapshot);
        while self.history.len() > VIEW_HISTORY_MAX {
            self.history.pop_front();
        }
    }

    fn seed(&mut self, current_view_ms: f64, dt_ms: f64, newest_ms: f64) {
        self.render_ms = self.render_ms.max(current_view_ms);
        self.recent_frames.clear();
        self.note_frame(dt_ms);
        self.landing_rate = 1.0;
        self.last_newest_ms = newest_ms;
        self.mode = ViewMode::Async;
    }

    fn note_frame(&mut self, dt_ms: f64) {
        if dt_ms <= 0.0 {
            return;
        }
        if self.recent_frames.len() == VIEW_CADENCE_FRAMES {
            self.recent_frames.pop_front();
        }
        self.recent_frames
            .push_back(dt_ms.clamp(VIEW_FRAME_MIN_MS, VIEW_FRAME_MAX_MS));
    }

    fn cadence_ms(&self) -> f64 {
        let (mut longest, mut second) = (0.0f64, 0.0f64);
        for &frame_ms in &self.recent_frames {
            if frame_ms > longest {
                second = longest;
                longest = frame_ms;
            } else if frame_ms > second {
                second = frame_ms;
            }
        }
        if self.recent_frames.len() < 2 {
            longest
        } else {
            second
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn advance_async(
        &mut self,
        dt_ms: f64,
        scale: f32,
        tick_ms: f64,
        issued_ms: f64,
        newest_ms: f64,
        saturated: bool,
        caught_up: bool,
        paused: bool,
    ) -> bool {
        self.note_frame(dt_ms);
        if paused || dt_ms <= 0.0 || scale <= 0.0 {
            self.last_newest_ms = newest_ms;
            return false;
        }
        let requested_dt_ms = dt_ms * f64::from(scale);
        if saturated {
            let measured = ((newest_ms - self.last_newest_ms).max(0.0) / requested_dt_ms)
                .clamp(VIEW_RATE_MIN, 1.0);
            self.landing_rate += (measured - self.landing_rate) * VIEW_RATE_ALPHA;
        } else {
            self.landing_rate += (1.0 - self.landing_rate) * VIEW_RATE_ALPHA;
        }
        self.last_newest_ms = newest_ms;

        let step_ms = requested_dt_ms * self.landing_rate;
        if caught_up && !saturated {
            // Behind after a missed wait: catch up no faster than the fallback
            // does, so the miss is not followed by a lurch.
            let target_ms = (issued_ms - tick_ms).min(newest_ms);
            let next_ms = if target_ms - (self.render_ms + step_ms) > VIEW_SNAP_BEHIND_MS {
                target_ms
            } else {
                target_ms.min(self.render_ms + step_ms * (1.0 + VIEW_SLEW_FAST))
            };
            self.render_ms = self.render_ms.max(next_ms);
            return false;
        }
        let target_lag_ms = if saturated {
            // Under saturation `target_ref_ms` is already `newest_ms` (behind
            // `issued_ms` by the in-flight queue), so we only need a small
            // jitter buffer for ±1 tick landing quantization rather than a full
            // extra frame of lag.
            1.5 * tick_ms
        } else {
            self.cadence_ms() + VIEW_JITTER_TICKS * tick_ms
        };
        let target_ref_ms = if saturated { newest_ms } else { issued_ms };
        let ideal_ms = target_ref_ms - target_lag_ms;
        let base_ms = self.render_ms + step_ms;
        let err = ideal_ms - base_ms;
        let next_ms = if err > VIEW_SNAP_BEHIND_MS {
            ideal_ms.max(self.render_ms)
        } else {
            let correction =
                (err * VIEW_ERR_GAIN).clamp(-VIEW_SLEW_SLOW * step_ms, VIEW_SLEW_FAST * step_ms);
            base_ms + correction
        };
        let held = next_ms > newest_ms;
        self.render_ms = next_ms.clamp(self.render_ms, newest_ms);
        held
    }

    fn advance_catchup(&mut self, dt_ms: f64, settled_ms: f64) -> bool {
        if self.render_ms + 1e-3 >= settled_ms {
            self.render_ms = self.render_ms.max(settled_ms);
            self.mode = ViewMode::Sync;
            return false;
        }
        if settled_ms - self.render_ms > VIEW_SNAP_BEHIND_MS {
            self.render_ms = settled_ms;
            self.mode = ViewMode::Sync;
            return false;
        }
        let step = dt_ms.max(0.0) * (1.0 + VIEW_SLEW_FAST);
        self.render_ms = (self.render_ms + step).min(settled_ms);
        if self.render_ms + 1e-3 >= settled_ms {
            self.render_ms = settled_ms;
            self.mode = ViewMode::Sync;
            false
        } else {
            true
        }
    }

    pub(crate) fn present(&mut self, frame: &FrameIn<'_>) -> PresentedFrame {
        let newest_ms = frame.newest_landed.time_ms as f64;
        if frame.queued && !frame.snap_to_sync {
            if self.mode != ViewMode::Async {
                self.seed(frame.current_view_ms, frame.dt_ms, newest_ms);
            }
            let issued_ms = newest_ms + frame.in_flight_ms.max(0.0);
            let held = self.advance_async(
                frame.dt_ms,
                frame.scale,
                frame.tick_ms,
                issued_ms,
                newest_ms,
                frame.saturated,
                frame.caught_up,
                frame.paused,
            );
            return PresentedFrame {
                presented: Self::bracket(&self.history, self.render_ms),
                held,
            };
        }

        if self.mode != ViewMode::Sync {
            self.last_newest_ms = newest_ms;
            if frame.snap_to_sync {
                self.render_ms = self.render_ms.max(newest_ms);
                self.mode = ViewMode::Sync;
                return PresentedFrame {
                    presented: None,
                    held: false,
                };
            }
            self.mode = ViewMode::CatchUp;
            let catching_up = self.advance_catchup(frame.dt_ms, newest_ms);
            let target_ms = if catching_up {
                self.render_ms
            } else {
                newest_ms
            };
            return PresentedFrame {
                presented: Self::bracket(&self.history, target_ms),
                held: false,
            };
        }

        self.last_newest_ms = newest_ms;
        PresentedFrame {
            presented: None,
            held: false,
        }
    }

    pub(crate) fn bracket(history: &VecDeque<Arc<Snapshot>>, render_ms: f64) -> Option<Presented> {
        let len = history.len();
        if len == 0 {
            return None;
        }
        if len == 1 {
            return Some(Presented::shared(history[0].clone()));
        }
        let hi = history.partition_point(|s| (s.time_ms as f64) <= render_ms);
        if hi == 0 {
            return Some(Presented::shared(history[0].clone()));
        }
        if hi >= len {
            return Some(Presented::between(
                history[len - 2].clone(),
                history[len - 1].clone(),
                1.0,
            ));
        }
        let prev = &history[hi - 1];
        let curr = &history[hi];
        let from = prev.time_ms as f64;
        let to = curr.time_ms as f64;
        if (render_ms - from).abs() <= 1e-9 {
            return Some(if hi >= 2 {
                Presented::between(history[hi - 2].clone(), prev.clone(), 1.0)
            } else {
                Presented::shared(prev.clone())
            });
        }
        let alpha = if to > from {
            ((render_ms - from) / (to - from)).clamp(0.0, 1.0) as f32
        } else {
            1.0
        };
        Some(Presented::between(prev.clone(), curr.clone(), alpha))
    }
}

/// Probes for `ViewClock` presentation timing (`kjk sim probes --only "view clock"`).
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::action::Action;
    use sim::{Level, Seat, SimWorld, StepReason, TickInput, step};

    let mut world = SimWorld::new(sim::WorldConfig::one_seat(), Level::arena()).expect("arena");
    let mut snaps = vec![Arc::new(world.snapshot())];
    for tick in 1..=35u64 {
        let mut input = TickInput::default();
        if tick == 10 {
            input.act(Seat(0), Action::Break);
        } else if tick == 13 {
            input.act(Seat(0), Action::Resume);
        }
        let s = step(&mut world, tick, &input, 8, StepReason::Authority);
        snaps.push(Arc::new(s));
    }

    let mut burst_clock = ViewClock::new(snaps[0].clone());
    burst_clock.seed(0.0, 4.0, 0.0);
    let mut landed_idx = 0usize;
    let mut prev_ms = 0.0f64;
    let mut mono_ok = true;
    let mut fractional_count = 0usize;
    for frame in 1..=30usize {
        if frame % 3 == 0 && landed_idx + 2 <= 9 {
            for _ in 0..2 {
                landed_idx += 1;
                burst_clock.push(snaps[landed_idx].clone());
            }
        }
        let issued_ms = (frame as f64) * 2.5;
        let newest_ms = snaps[landed_idx].time_ms as f64;
        burst_clock.advance_async(4.0, 1.0, 8.0, issued_ms, newest_ms, false, false, false);
        let p = ViewClock::bracket(&burst_clock.history, burst_clock.render_ms).expect("bracketed");
        let ms = view_ms(&p);
        if ms + 1e-6 < prev_ms || ms > newest_ms + 1e-6 {
            mono_ok = false;
        }
        if p.alpha() > 0.0 && p.alpha() < 1.0 {
            fractional_count += 1;
        }
        prev_ms = ms;
    }
    let burst_pass = mono_ok && fractional_count > 0 && prev_ms > 0.0;

    let mut hold_clock = ViewClock::new(snaps[0].clone());
    hold_clock.push(snaps[1].clone());
    hold_clock.seed(0.0, 8.0, snaps[1].time_ms as f64);
    let newest_ms = snaps[1].time_ms as f64;
    let mut held_hits = 0usize;
    let mut clamp_ok = true;
    for frame in 1..=10 {
        let held = hold_clock.advance_async(
            8.0,
            1.0,
            8.0,
            (frame as f64) * 12.0,
            newest_ms,
            false,
            false,
            false,
        );
        if held {
            held_hits += 1;
        }
        let p = ViewClock::bracket(&hold_clock.history, hold_clock.render_ms).expect("bracketed");
        if hold_clock.render_ms > newest_ms + 1e-9 || view_ms(&p) > newest_ms + 1e-9 {
            clamp_ok = false;
        }
    }
    let hold_pass = clamp_ok && held_hits > 0;

    let paused_hist: VecDeque<Arc<Snapshot>> = snaps[8..=15].iter().cloned().collect();
    let paused_ms = snaps[10].time_ms as f64;
    let resume_ms = snaps[14].time_ms as f64;
    let mid_before = (snaps[9].time_ms as f64 + paused_ms) * 0.5;
    let mid_after = (paused_ms + resume_ms) * 0.5;
    let mut paused_ok = true;
    for probe_ms in [mid_before, paused_ms, mid_after, resume_ms] {
        let p = ViewClock::bracket(&paused_hist, probe_ms).expect("paused bracket");
        let a = p.alpha();
        let vm = view_ms(&p);
        if a.is_nan() || !(0.0..=1.0).contains(&a) || vm.is_nan() {
            paused_ok = false;
        }
    }
    let at_paused = ViewClock::bracket(&paused_hist, paused_ms).expect("at paused");
    let paused_pass = paused_ok && (view_ms(&at_paused) - paused_ms).abs() < 1e-6;

    let mut pause_clock = ViewClock::new(snaps[2].clone());
    pause_clock.seed(16.0, 8.0, 56.0);
    let paused_held = pause_clock.advance_async(16.0, 1.0, 8.0, 64.0, 56.0, false, false, true);
    let mut full_clock = ViewClock::new(snaps[2].clone());
    full_clock.seed(16.0, 8.0, 56.0);
    full_clock.advance_async(8.0, 1.0, 8.0, 64.0, 56.0, false, false, false);
    let mut slow_clock = ViewClock::new(snaps[2].clone());
    slow_clock.seed(16.0, 8.0, 56.0);
    slow_clock.advance_async(8.0, 0.25, 8.0, 64.0, 56.0, false, false, false);
    let scale_pass = !paused_held
        && (pause_clock.render_ms - 16.0).abs() < 1e-9
        && slow_clock.render_ms > 16.0
        && full_clock.render_ms - 16.0 > (slow_clock.render_ms - 16.0) * 3.0;

    let mut catchup_clock = ViewClock::new(snaps[5].clone());
    catchup_clock.seed(40.0, 8.0, 64.0);
    let mut steps = Vec::new();
    for _ in 0..10 {
        let still = catchup_clock.advance_catchup(8.0, 64.0);
        steps.push(catchup_clock.render_ms);
        if !still {
            break;
        }
    }
    let catchup_mono =
        steps.windows(2).all(|w| w[1] >= w[0]) && catchup_clock.mode == ViewMode::Sync;
    let reached = (catchup_clock.render_ms - 64.0).abs() < 1e-6 && steps.len() >= 2;
    catchup_clock.seed(48.0, 8.0, 64.0);
    let no_rewind = catchup_clock.render_ms >= 64.0 && catchup_clock.mode == ViewMode::Async;
    let continuity_pass = catchup_mono && reached && no_rewind;

    // Simulates a CPU limited to ~75 tps at 19 ms/frame (alternating 1 and 2 ticks/frame).
    let mut sat_world = SimWorld::new(sim::WorldConfig::one_seat(), Level::arena()).expect("sat");
    let mut sat_snaps = vec![Arc::new(sat_world.snapshot())];
    for tick in 1..=60u64 {
        sat_snaps.push(Arc::new(step(
            &mut sat_world,
            tick,
            &TickInput::default(),
            8,
            StepReason::Authority,
        )));
    }
    let mut sat_clock = ViewClock::new(sat_snaps[0].clone());
    let mut sat_idx = 0usize;
    let mut sat_prev = 0.0f64;
    let mut sat_mono = true;
    let mut sat_fractional = 0usize;
    let mut sat_held_after_warmup = 0usize;
    for frame in 1..=32usize {
        let add = if frame % 2 == 0 { 2 } else { 1 };
        for _ in 0..add {
            sat_idx += 1;
            sat_clock.push(sat_snaps[sat_idx].clone());
        }
        let newest = &sat_snaps[sat_idx];
        let out = sat_clock.present(&FrameIn {
            dt_ms: 19.0,
            scale: 1.0,
            tick_ms: 8.0,
            in_flight_ms: 16.0,
            newest_landed: newest,
            queued: true,
            saturated: frame >= 3,
            paused: false,
            snap_to_sync: false,
            caught_up: false,
            current_view_ms: sat_prev,
        });
        let p = out.presented.expect("sat presented");
        let ms = view_ms(&p);
        if ms + 1e-6 < sat_prev || ms > newest.time_ms as f64 + 1e-6 {
            sat_mono = false;
        }
        if frame >= 10 {
            if out.held {
                sat_held_after_warmup += 1;
            }
            if p.alpha() > 0.0 && p.alpha() < 1.0 {
                sat_fractional += 1;
            }
        }
        sat_prev = ms;
    }
    let sat_pass = sat_mono
        && sat_clock.landing_rate < 0.9
        && sat_fractional >= 10
        && sat_held_after_warmup <= 2;

    // Simulates a 30 fps (34 ms/frame) big area where the sim runs near 125 Hz
    // (~110 tps, alternating 3 and 4 ticks/frame) under saturation. Lag behind
    // `newest_ms` must stay tight (~1.5 ticks) instead of double-counting a
    // full 33 ms render frame.
    let mut low_fps_world =
        SimWorld::new(sim::WorldConfig::one_seat(), Level::arena()).expect("low_fps");
    let mut low_fps_snaps = vec![Arc::new(low_fps_world.snapshot())];
    for tick in 1..=140u64 {
        low_fps_snaps.push(Arc::new(step(
            &mut low_fps_world,
            tick,
            &TickInput::default(),
            8,
            StepReason::Authority,
        )));
    }
    let mut low_fps_clock = ViewClock::new(low_fps_snaps[0].clone());
    let mut low_fps_idx = 0usize;
    let mut low_fps_prev = 0.0f64;
    let mut low_fps_mono = true;
    let mut low_fps_held = 0usize;
    let mut low_fps_max_lag = 0.0f64;
    for frame in 1..=36usize {
        let add = if frame % 2 == 0 { 4 } else { 3 };
        for _ in 0..add {
            low_fps_idx += 1;
            low_fps_clock.push(low_fps_snaps[low_fps_idx].clone());
        }
        let newest = &low_fps_snaps[low_fps_idx];
        let out = low_fps_clock.present(&FrameIn {
            dt_ms: 34.0,
            scale: 1.0,
            tick_ms: 8.0,
            in_flight_ms: 32.0,
            newest_landed: newest,
            queued: true,
            saturated: frame >= 3,
            paused: false,
            snap_to_sync: false,
            caught_up: false,
            current_view_ms: low_fps_prev,
        });
        let p = out.presented.expect("low_fps presented");
        let ms = view_ms(&p);
        let newest_ms = newest.time_ms as f64;
        if ms + 1e-6 < low_fps_prev || ms > newest_ms + 1e-6 {
            low_fps_mono = false;
        }
        if frame >= 15 {
            if out.held {
                low_fps_held += 1;
            }
            low_fps_max_lag = low_fps_max_lag.max(newest_ms - ms);
        }
        low_fps_prev = ms;
    }
    let low_fps_pass = low_fps_mono && low_fps_held <= 2 && low_fps_max_lag <= 16.5;

    let mut trans_clock = ViewClock::new(snaps[0].clone());
    let sync_out = trans_clock.present(&FrameIn {
        dt_ms: 8.0,
        scale: 1.0,
        tick_ms: 8.0,
        in_flight_ms: 0.0,
        newest_landed: &snaps[1],
        queued: false,
        saturated: false,
        paused: false,
        snap_to_sync: false,
        caught_up: false,
        current_view_ms: 0.0,
    });
    trans_clock.push(snaps[1].clone());
    trans_clock.push(snaps[2].clone());
    trans_clock.push(snaps[3].clone());
    let async_out = trans_clock.present(&FrameIn {
        dt_ms: 8.0,
        scale: 1.0,
        tick_ms: 8.0,
        in_flight_ms: 16.0,
        newest_landed: &snaps[3],
        queued: true,
        saturated: false,
        paused: false,
        snap_to_sync: false,
        caught_up: false,
        current_view_ms: 0.0,
    });
    let catchup_out = trans_clock.present(&FrameIn {
        dt_ms: 8.0,
        scale: 1.0,
        tick_ms: 8.0,
        in_flight_ms: 0.0,
        newest_landed: &snaps[3],
        queued: false,
        saturated: false,
        paused: false,
        snap_to_sync: false,
        caught_up: false,
        current_view_ms: 0.0,
    });
    let snap_out = trans_clock.present(&FrameIn {
        dt_ms: 8.0,
        scale: 1.0,
        tick_ms: 8.0,
        in_flight_ms: 0.0,
        newest_landed: &snaps[3],
        queued: false,
        saturated: false,
        paused: false,
        snap_to_sync: true,
        caught_up: false,
        current_view_ms: 0.0,
    });
    let transitions_pass = sync_out.presented.is_none()
        && async_out.presented.is_some()
        && catchup_out.presented.is_some()
        && snap_out.presented.is_none()
        && trans_clock.mode == ViewMode::Sync
        && trans_clock.render_ms >= snaps[3].time_ms as f64 - 1e-6;

    let run_cadence = |frame_dts: &[f64], warmup: usize| -> (usize, f64, f64, bool) {
        let rate = TickRate::default();
        let mut w = SimWorld::new(sim::WorldConfig::one_seat(), Level::arena()).expect("cadence");
        let initial = Arc::new(w.snapshot());
        let mut clock = ViewClock::new(initial.clone());
        let mut acc = sim::Accumulator::new(rate, 0);
        let mut landed = initial;
        let mut in_flight: Vec<(u64, u32)> = Vec::new();
        let mut prev_view = 0.0f64;
        let mut held_after = 0usize;
        let mut min_ratio = f64::INFINITY;
        let mut max_ratio = 0.0f64;
        let mut mono = true;
        for (idx, &dt_ms) in frame_dts.iter().enumerate() {
            for (tick, msec) in in_flight.drain(..) {
                let s = Arc::new(step(
                    &mut w,
                    tick,
                    &TickInput::default(),
                    msec,
                    StepReason::Authority,
                ));
                clock.push(s.clone());
                landed = s;
            }
            in_flight = acc.advance_budget(
                std::time::Duration::from_secs_f64(dt_ms / 1000.0),
                sim::MAX_CATCH_UP,
                sim::MAX_CATCH_UP,
            );
            let in_flight_ms = in_flight_ms(rate, &landed, acc.tick(), acc.alpha(), false);
            let out = clock.present(&FrameIn {
                dt_ms,
                scale: 1.0,
                tick_ms: 1000.0 / f64::from(rate.hz()),
                in_flight_ms,
                newest_landed: &landed,
                queued: true,
                saturated: false,
                paused: false,
                snap_to_sync: false,
                caught_up: false,
                current_view_ms: prev_view,
            });
            let p = out.presented.expect("cadence presented");
            let vm = view_ms(&p);
            if vm + 1e-6 < prev_view || vm > landed.time_ms as f64 + 1e-6 {
                mono = false;
            }
            if idx >= warmup {
                if out.held {
                    held_after += 1;
                }
                let ratio = (vm - prev_view) / dt_ms;
                min_ratio = min_ratio.min(ratio);
                max_ratio = max_ratio.max(ratio);
            }
            prev_view = vm;
        }
        (held_after, min_ratio, max_ratio, mono)
    };

    let promotion_dts: Vec<f64> = [16.67, 25.0, 16.67, 25.0, 33.33]
        .into_iter()
        .cycle()
        .take(90)
        .collect();
    let (promo_held, promo_min, promo_max, promo_mono) = run_cadence(&promotion_dts, 15);
    let promo_pass = promo_mono && promo_held == 0 && promo_min >= 0.96 && promo_max <= 1.04;

    let heavy_dts: Vec<f64> = [33.33, 41.67].into_iter().cycle().take(60).collect();
    let (heavy_held, heavy_min, heavy_max, heavy_mono) = run_cadence(&heavy_dts, 12);
    let heavy_pass = heavy_mono && heavy_held == 0 && heavy_min >= 0.96 && heavy_max <= 1.04;

    // `waits(idx, hitch)` says whether a frame's ticks land within the host's
    // wait (`caught_up`); otherwise they land as the next frame begins. The
    // trail is how far the picture is behind the newest landed tick, which is
    // how far it is behind the newest input beyond the frame still in flight.
    // It is checked from 15 frames after each hitch and each missed wait.
    struct WaitRun {
        held: usize,
        missed: usize,
        worst_trail_ms: f64,
        pace: (f64, f64),
        mono: bool,
    }
    let run_waits = |frame_dts: &[f64], waits: &dyn Fn(usize, bool) -> bool| -> WaitRun {
        let rate = TickRate::default();
        let tick_ms = 1000.0 / f64::from(rate.hz());
        let mut w = SimWorld::new(sim::WorldConfig::one_seat(), Level::arena()).expect("waits");
        let initial = Arc::new(w.snapshot());
        let mut clock = ViewClock::new(initial.clone());
        let mut acc = sim::Accumulator::new(rate, 0);
        let mut landed = initial;
        let mut late: Vec<(u64, u32)> = Vec::new();
        let mut prev_view = 0.0f64;
        let mut last_miss: Option<usize> = None;
        let mut prev_caught_up = true;
        let mut run = WaitRun {
            held: 0,
            missed: 0,
            worst_trail_ms: 0.0,
            pace: (f64::INFINITY, 0.0),
            mono: true,
        };
        let mut land =
            |ticks: Vec<(u64, u32)>, clock: &mut ViewClock, landed: &mut Arc<Snapshot>| {
                for (tick, msec) in ticks {
                    let s = Arc::new(step(
                        &mut w,
                        tick,
                        &TickInput::default(),
                        msec,
                        StepReason::Authority,
                    ));
                    clock.push(s.clone());
                    *landed = s;
                }
            };
        for (idx, &dt_ms) in frame_dts.iter().enumerate() {
            land(std::mem::take(&mut late), &mut clock, &mut landed);
            let issued = acc.advance_budget(
                std::time::Duration::from_secs_f64(dt_ms / 1000.0),
                sim::MAX_CATCH_UP,
                1,
            );
            let hitch = dt_ms > 50.0;
            let caught_up = waits(idx, hitch);
            if hitch || (!caught_up && prev_caught_up) {
                last_miss = Some(idx);
            }
            prev_caught_up = caught_up;
            if caught_up {
                land(issued, &mut clock, &mut landed);
            } else {
                late = issued;
            }
            let in_flight_ms = in_flight_ms(rate, &landed, acc.tick(), acc.alpha(), false);
            let out = clock.present(&FrameIn {
                dt_ms,
                scale: 1.0,
                tick_ms,
                in_flight_ms,
                newest_landed: &landed,
                queued: true,
                saturated: false,
                paused: false,
                snap_to_sync: false,
                caught_up,
                current_view_ms: prev_view,
            });
            let vm = view_ms(&out.presented.expect("waits presented"));
            if vm + 1e-6 < prev_view || vm > landed.time_ms as f64 + 1e-6 {
                run.mono = false;
            }
            if idx >= 20 {
                run.held += usize::from(out.held);
                run.missed += usize::from(!caught_up);
                let pace = (vm - prev_view) / dt_ms;
                run.pace = (run.pace.0.min(pace), run.pace.1.max(pace));
                if last_miss.is_none_or(|at| idx >= at + 15) {
                    run.worst_trail_ms = run.worst_trail_ms.max(landed.time_ms as f64 - vm);
                }
            }
            prev_view = vm;
        }
        run
    };
    let wait_tick_ms = 1000.0 / f64::from(TickRate::default().hz());
    let hitch_dts: Vec<f64> = (0..130)
        .map(|idx| match idx {
            40 => 55.0,
            70 => 60.0,
            100 => 58.0,
            _ => 16.67,
        })
        .collect();
    // Three hitches over 50 ms among 16.7 ms frames, each frame's ticks landing
    // within the wait; then with the hitches' waits and every twentieth
    // frame's wait missed; then with no frame waiting. A hitch that leaves the
    // picture more than `VIEW_SNAP_BEHIND_MS` behind snaps it forward instead.
    let waited = run_waits(&hitch_dts, &|_, _| true);
    let missed = run_waits(&hitch_dts, &|idx, hitch| !hitch && idx % 20 != 10);
    let unwaited = run_waits(&hitch_dts, &|_, _| false);
    let hitch_pass = waited.mono
        && missed.mono
        && unwaited.mono
        && waited.held == 0
        && waited.worst_trail_ms <= VIEW_JITTER_TICKS * wait_tick_ms + 1e-6
        && waited.pace.1 <= 1.0 + VIEW_SLEW_FAST + 1e-6
        && missed.held <= missed.missed
        && missed.worst_trail_ms <= VIEW_JITTER_TICKS * wait_tick_ms + 1e-6
        && missed.pace.1 <= 1.0 + VIEW_SLEW_FAST + 1e-6
        && unwaited.held <= 3
        && unwaited.worst_trail_ms <= 2.0 * wait_tick_ms;
    // The pacing of `promotion_and_vsync_jitter_smooth_pace` and
    // `sub_30fps_heavy_frames_do_not_starve` with every frame's ticks landing
    // within the wait.
    let caught_promo = run_waits(&promotion_dts, &|_, _| true);
    let caught_heavy = run_waits(&heavy_dts, &|_, _| true);
    let caught_pace_pass = [&caught_promo, &caught_heavy]
        .iter()
        .all(|run| run.mono && run.held == 0 && run.pace.0 >= 0.96 && run.pace.1 <= 1.04);

    // Campaign history with tactical breaks > VIEW_SNAP_BEHIND_MS (20 paused ticks = 160 ms skew
    // between `rate.time_ms(tick)` and `snapshot.time_ms`).
    let rate = TickRate::default();
    let mut camp_world = SimWorld::new(sim::WorldConfig::one_seat(), Level::arena()).expect("camp");
    let mut camp_last = Arc::new(camp_world.snapshot());
    for tick in 1..=25u64 {
        let mut input = TickInput::default();
        if tick == 2 {
            input.act(Seat(0), Action::Break);
        } else if tick == 22 {
            input.act(Seat(0), Action::Resume);
        }
        camp_last = Arc::new(step(
            &mut camp_world,
            tick,
            &input,
            rate.msec(tick),
            StepReason::Authority,
        ));
    }
    let skew_ms = rate.time_ms(camp_last.tick) as i64 - camp_last.time_ms as i64;
    let mut camp_clock = ViewClock::new(camp_last.clone());
    let mut camp_acc = sim::Accumulator::new(rate, camp_last.tick);
    let mut camp_in_flight: Vec<(u64, u32)> = Vec::new();
    let mut camp_prev = camp_last.time_ms as f64;
    let mut camp_held_after = 0usize;
    let mut camp_fractional = 0usize;
    let mut camp_age_ok = true;
    for idx in 0..45usize {
        let dt_ms = if idx % 3 == 0 { 25.0 } else { 16.67 };
        for (tick, msec) in camp_in_flight.drain(..) {
            let s = Arc::new(step(
                &mut camp_world,
                tick,
                &TickInput::default(),
                msec,
                StepReason::Authority,
            ));
            camp_clock.push(s.clone());
            camp_last = s;
        }
        camp_in_flight = camp_acc.advance_budget(
            std::time::Duration::from_secs_f64(dt_ms / 1000.0),
            sim::MAX_CATCH_UP,
            sim::MAX_CATCH_UP,
        );
        let in_flight_ms = in_flight_ms(rate, &camp_last, camp_acc.tick(), camp_acc.alpha(), false);
        let age_ms = in_flight_ms;
        if !(0.0..=64.0).contains(&age_ms) {
            camp_age_ok = false;
        }
        let out = camp_clock.present(&FrameIn {
            dt_ms,
            scale: 1.0,
            tick_ms: 1000.0 / f64::from(rate.hz()),
            in_flight_ms,
            newest_landed: &camp_last,
            queued: true,
            saturated: false,
            paused: false,
            snap_to_sync: false,
            caught_up: false,
            current_view_ms: camp_prev,
        });
        let p = out.presented.expect("camp presented");
        let vm = view_ms(&p);
        if idx >= 12 {
            if out.held {
                camp_held_after += 1;
            }
            if p.alpha() > 0.0 && p.alpha() < 1.0 {
                camp_fractional += 1;
            }
        }
        camp_prev = vm;
    }
    let camp_pass = skew_ms >= 150 && camp_age_ok && camp_held_after == 0 && camp_fractional >= 25;

    let rate_125 = TickRate::new(125).expect("125 Hz");
    let rate_60 = TickRate::new(60).expect("60 Hz");
    let snap_at = |tick: u64, paused_by: Option<Seat>| {
        let mut s = (*snaps[0]).clone();
        s.tick = tick;
        s.paused_by = paused_by;
        s
    };
    let f125 = in_flight_ms(rate_125, &snap_at(2_763_970, None), 2_763_972, 0.5, false);
    let f60_0 = in_flight_ms(rate_60, &snap_at(0, None), 0, 0.0, false);
    let f60_1 = in_flight_ms(rate_60, &snap_at(0, None), 1, 0.0, false);
    let f60_2_from_0 = in_flight_ms(rate_60, &snap_at(0, None), 2, 0.0, false);
    let f60_2_from_1 = in_flight_ms(rate_60, &snap_at(1, None), 3, 0.0, false);
    let f60_3 = in_flight_ms(rate_60, &snap_at(0, None), 3, 0.0, false);
    let clamped_low = in_flight_ms(rate_125, &snap_at(100, None), 90, -0.5, false);
    let clamped_high = in_flight_ms(rate_125, &snap_at(100, None), 101, 1.5, false);
    let paused_flag = in_flight_ms(rate_125, &snap_at(100, None), 102, 0.5, true);
    let paused_world = in_flight_ms(rate_125, &snap_at(100, Some(Seat(0))), 102, 0.5, false);
    let rate_pass = (f125 - 20.0).abs() < 1e-6
        && f60_0.abs() < 1e-6
        && (f60_1 - 16.0).abs() < 1e-6
        && (f60_2_from_0 - 33.0).abs() < 1e-6
        && (f60_2_from_1 - 34.0).abs() < 1e-6
        && (f60_3 - 50.0).abs() < 1e-6
        && clamped_low.abs() < 1e-6
        && (clamped_high - 16.0).abs() < 1e-6
        && paused_flag == 0.0
        && paused_world == 0.0;

    vec![
        (
            "monotonic_under_slow_ticks_and_bursts",
            sim::probe::check(
                burst_pass,
                format!("mono_ok {mono_ok}, fractional {fractional_count}, end {prev_ms}"),
            ),
        ),
        (
            "never_extrapolates_and_counts_holds",
            sim::probe::check(
                hold_pass,
                format!(
                    "clamp_ok {clamp_ok}, held_hits {held_hits}, render_ms {}",
                    hold_clock.render_ms
                ),
            ),
        ),
        (
            "equal_time_ms_paused_ticks_no_nan",
            sim::probe::check(
                paused_pass,
                format!(
                    "paused_ok {paused_ok}, paused_view_ms {}",
                    view_ms(&at_paused)
                ),
            ),
        ),
        (
            "slow_motion_and_pause_invariance",
            sim::probe::check(
                scale_pass,
                format!(
                    "pause {}, slow {}, full {}",
                    pause_clock.render_ms, slow_clock.render_ms, full_clock.render_ms
                ),
            ),
        ),
        (
            "leave_and_reenter_queue_mode_continuity",
            sim::probe::check(
                continuity_pass,
                format!(
                    "mono {catchup_mono}, reached {reached}, no_rewind {no_rewind}, end {}",
                    catchup_clock.render_ms
                ),
            ),
        ),
        (
            "saturated_slow_sim_interpolates_smoothly",
            sim::probe::check(
                sat_pass,
                format!(
                    "mono {sat_mono}, rate {:.2}, fractional {sat_fractional}, held_after_warmup {sat_held_after_warmup}",
                    sat_clock.landing_rate
                ),
            ),
        ),
        (
            "saturated_30fps_stays_low_latency",
            sim::probe::check(
                low_fps_pass,
                format!(
                    "mono {low_fps_mono}, held_after_warmup {low_fps_held}, max_lag_behind_newest {low_fps_max_lag:.2}ms"
                ),
            ),
        ),
        (
            "mode_transitions_sync_async_catchup",
            sim::probe::check(
                transitions_pass,
                format!(
                    "mode {:?}, render_ms {}",
                    trans_clock.mode, trans_clock.render_ms
                ),
            ),
        ),
        (
            "promotion_and_vsync_jitter_smooth_pace",
            sim::probe::check(
                promo_pass,
                format!(
                    "mono {promo_mono}, held_after {promo_held}, ratio [{promo_min:.3}, {promo_max:.3}]"
                ),
            ),
        ),
        (
            "sub_30fps_heavy_frames_do_not_starve",
            sim::probe::check(
                heavy_pass,
                format!(
                    "mono {heavy_mono}, held_after {heavy_held}, ratio [{heavy_min:.3}, {heavy_max:.3}]"
                ),
            ),
        ),
        (
            "hitches_do_not_hold_the_picture_back",
            sim::probe::check(
                hitch_pass,
                format!(
                    "waited: held {}, trail {:.2}ms, pace max {:.3}; missed {}: held {}, trail {:.2}ms, pace max {:.3}; unwaited: held {}, trail {:.2}ms (mono {} {} {})",
                    waited.held,
                    waited.worst_trail_ms,
                    waited.pace.1,
                    missed.missed,
                    missed.held,
                    missed.worst_trail_ms,
                    missed.pace.1,
                    unwaited.held,
                    unwaited.worst_trail_ms,
                    waited.mono,
                    missed.mono,
                    unwaited.mono
                ),
            ),
        ),
        (
            "caught_up_frames_pace_like_sync",
            sim::probe::check(
                caught_pace_pass,
                format!(
                    "promotion: held {}, ratio [{:.3}, {:.3}]; heavy: held {}, ratio [{:.3}, {:.3}]",
                    caught_promo.held,
                    caught_promo.pace.0,
                    caught_promo.pace.1,
                    caught_heavy.held,
                    caught_heavy.pace.0,
                    caught_heavy.pace.1
                ),
            ),
        ),
        (
            "paused_campaign_history_does_not_skew_issued_ms",
            sim::probe::check(
                camp_pass,
                format!(
                    "skew_ms {skew_ms}, age_ok {camp_age_ok}, held_after {camp_held_after}, fractional {camp_fractional}"
                ),
            ),
        ),
        (
            "in_flight_ms_exact_across_rates",
            sim::probe::check(
                rate_pass,
                format!(
                    "125Hz {f125:.2}, 60Hz [0:{f60_0:.1} 1:{f60_1:.1} 2a:{f60_2_from_0:.1} 2b:{f60_2_from_1:.1} 3:{f60_3:.1}], clamp [{clamped_low:.1} {clamped_high:.1}], paused [{paused_flag:.1} {paused_world:.1}]"
                ),
            ),
        ),
    ]
}
