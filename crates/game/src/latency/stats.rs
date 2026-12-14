//! The times of recent frames, and the spread of their delays.
//!
//! Every frame is stamped when the main schedule starts, which is when its
//! input has been read into the world. Later events of the same frame (the
//! graphics card finishing it, its present) are matched to that stamp by
//! frame number, and the delay goes into a window of recent delays. Frames
//! drawn with frame generation on are kept apart from the others.

use std::collections::VecDeque;
use std::time::Instant;

/// How many frames can be in flight at once and still be matched. A window's
/// swapchain lets only 2 or 3 frames wait. A headless run has no swapchain,
/// and with low latency mode off its main thread was measured 165 frames
/// ahead of the graphics card on an M-series Mac.
const RING: usize = 1024;

/// How many delays a window keeps: about 10 seconds at 120 frames a second.
const KEPT: usize = 1200;

/// A delay the module measures, from the moment a frame read its input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delay {
    /// Until the graphics card finished the frame's commands.
    GpuDone,
    /// Until the frame's present call returned. For frame generation, this
    /// is the real frame's present on the presenter thread.
    Present,
}

impl Delay {
    const ALL: [Delay; 2] = [Delay::GpuDone, Delay::Present];

    fn index(self) -> usize {
        match self {
            Delay::GpuDone => 0,
            Delay::Present => 1,
        }
    }
}

/// The spread of a window's delays, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spread {
    pub count: usize,
    pub p50: f32,
    pub p95: f32,
    pub p99: f32,
    pub max: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Slot {
    frame: u64,
    input: Option<Instant>,
    frame_gen: bool,
}

#[derive(Debug)]
pub(crate) struct Frames {
    slots: Vec<Slot>,
    /// Indexed by `Delay::index`, then by frame generation off (0) or on (1).
    windows: [[VecDeque<f32>; 2]; 2],
}

impl Default for Frames {
    fn default() -> Frames {
        Frames {
            slots: vec![Slot::default(); RING],
            windows: Default::default(),
        }
    }
}

impl Frames {
    /// Frame `frame` read its input at `at`.
    pub(crate) fn input(&mut self, frame: u64, at: Instant, frame_gen: bool) {
        self.slots[slot_index(frame)] = Slot {
            frame,
            input: Some(at),
            frame_gen,
        };
    }

    /// When frame `frame` read its input, while the ring still has it.
    pub(crate) fn input_at(&self, frame: u64) -> Option<Instant> {
        let slot = self.slots[slot_index(frame)];
        slot.input.filter(|_| slot.frame == frame)
    }

    /// `delay` ended for frame `frame` at `at`. A frame that is no longer in
    /// the ring, or that has no input stamp, is ignored.
    pub(crate) fn mark(&mut self, frame: u64, delay: Delay, at: Instant) {
        let Some(input) = self.input_at(frame) else {
            return;
        };
        let frame_gen = self.slots[slot_index(frame)].frame_gen;
        let window = &mut self.windows[delay.index()][usize::from(frame_gen)];
        if window.len() == KEPT {
            window.pop_front();
        }
        window.push_back(at.saturating_duration_since(input).as_secs_f32() * 1000.0);
    }

    /// The spread of `delay` for frames with frame generation on or off.
    pub(crate) fn spread(&self, delay: Delay, frame_gen: bool) -> Option<Spread> {
        spread(&self.windows[delay.index()][usize::from(frame_gen)])
    }

    /// Every delay, for frames with frame generation off and then on.
    pub(crate) fn spreads(&self) -> [(Delay, bool, Option<Spread>); 4] {
        let mut out = [(Delay::GpuDone, false, None); 4];
        for (index, (delay, frame_gen)) in Delay::ALL
            .into_iter()
            .flat_map(|delay| [(delay, false), (delay, true)])
            .enumerate()
        {
            out[index] = (delay, frame_gen, self.spread(delay, frame_gen));
        }
        out
    }
}

fn slot_index(frame: u64) -> usize {
    (frame % RING as u64) as usize
}

/// The 50th, 95th and 99th percentile and the maximum of `values`, or none
/// for no values. A percentile is the value at that fraction of the sorted
/// values, rounded to the nearest one.
pub(crate) fn spread(values: &VecDeque<f32>) -> Option<Spread> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: Vec<f32> = values.iter().copied().collect();
    sorted.sort_by(f32::total_cmp);
    let at = |fraction: f32| {
        let index = (fraction * (sorted.len() - 1) as f32).round() as usize;
        sorted[index.min(sorted.len() - 1)]
    };
    Some(Spread {
        count: sorted.len(),
        p50: at(0.50),
        p95: at(0.95),
        p99: at(0.99),
        max: sorted[sorted.len() - 1],
    })
}
