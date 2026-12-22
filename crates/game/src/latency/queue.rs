//! How many frames kjk's own limiter lets the graphics card have while the
//! next frame reads input.
//!
//! With 1 frame, the next frame starts when the graphics card has finished
//! the frame before the one just handed off. The input is then as new as it
//! can be. With 2 frames, the graphics card always has the next frame
//! waiting, and the input is one frame older.
//!
//! 1 frame lowers the frame rate only when the processor's part of a frame,
//! from reading input to submitting the frame's commands, takes about as
//! long as a whole frame. The main thread and the render thread must then
//! work on two frames at once, and 1 frame does not let them. Measured on an
//! M-series Mac, headless, with no frame rate limit:
//!
//! | Frame size | Frames | Frames a second | Input to submit | Frame period | Median delay |
//! |---|---|---|---|---|---|
//! | 1280×720 | 1 | 244 to 261 | 3.7 ms | 3.7 ms | 7.5 to 7.9 ms |
//! | 1280×720 | 2 | 352 to 360 | 3.6 to 3.9 ms | 2.7 to 2.9 ms | 7.9 to 8.5 ms |
//! | 1920×1080 | 1 | 181 to 186 | 4.0 to 4.1 ms | 5.1 to 5.4 ms | 10.3 to 10.6 ms |
//! | 1920×1080 | 2 | 176 to 191 | 4.1 to 4.2 ms | 5.1 ms | 15.4 to 15.9 ms |
//! | 2560×1440 | 1 | 119 | 4.3 to 4.4 ms | 8.1 to 8.3 ms | 15.9 to 16.4 ms |
//! | 2560×1440 | 2 | 116 to 120 | 4.4 ms | 8.0 to 8.1 ms | 24.2 to 25.5 ms |
//!
//! So the limiter uses 2 frames once the time from input to submit is at
//! least 90% of the frame period, and 1 frame again once it is below 85%.
//! With 2 frames the period is never longer than with 1, so a switch never
//! makes the next switch back come true, and the limiter does not switch
//! back and forth.
//!
//! The same running averages, and two more, go into the log that
//! `KJK_LATENCY_LOG=1` writes. The two more are the main thread's wait
//! before each frame reads input, and the render thread's time from the
//! start of a frame's render graph to the end of its present.

use std::time::{Duration, Instant};

/// How much each new frame moves the running averages.
const WEIGHT: f32 = 0.05;
/// With 1 frame queued, the limiter moves to 2 frames once the time from
/// input to submit is at least this part of the frame period.
const TO_TWO: f32 = 0.9;
/// With 2 frames queued, the limiter moves back to 1 frame once the time
/// from input to submit is below this part of the frame period.
const TO_ONE: f32 = 0.85;

#[derive(Debug, Default)]
pub(crate) struct Queue {
    /// The running average of the time between two frames' starts, in ms.
    period_ms: Option<f32>,
    /// The running average of the time from a frame's input to the submit
    /// of its commands, in ms.
    submit_ms: Option<f32>,
    /// The running average of the main thread's wait before a frame reads
    /// input, in ms.
    wait_ms: Option<f32>,
    /// The running average of the render thread's time from the start of a
    /// frame's render graph to the end of its present, in ms.
    render_ms: Option<f32>,
    last_start: Option<Instant>,
    render_start: Option<Instant>,
    two: bool,
}

/// The running averages for the log, in ms (see the fields of `Queue`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Averages {
    pub(crate) submit_ms: Option<f32>,
    pub(crate) period_ms: Option<f32>,
    pub(crate) wait_ms: Option<f32>,
    pub(crate) render_ms: Option<f32>,
}

fn average(old: Option<f32>, new: Duration) -> Option<f32> {
    let new = new.as_secs_f32() * 1000.0;
    Some(old.map_or(new, |old| old + (new - old) * WEIGHT))
}

impl Queue {
    /// A frame started at `at`.
    pub(crate) fn started(&mut self, at: Instant) {
        if let Some(last) = self.last_start {
            self.period_ms = average(self.period_ms, at.saturating_duration_since(last));
        }
        self.last_start = Some(at);
    }

    /// A frame's commands were submitted `since_input` after it read input.
    pub(crate) fn submitted(&mut self, since_input: Duration) {
        self.submit_ms = average(self.submit_ms, since_input);
    }

    /// The main thread waited `waited` before the next frame read input.
    pub(crate) fn waited(&mut self, waited: Duration) {
        self.wait_ms = average(self.wait_ms, waited);
    }

    /// The render thread started a frame's render graph at `at`.
    pub(crate) fn render_started(&mut self, at: Instant) {
        self.render_start = Some(at);
    }

    /// The render thread finished presenting the frame it started last, at
    /// `at`.
    pub(crate) fn presented(&mut self, at: Instant) {
        if let Some(start) = self.render_start.take() {
            self.render_ms = average(self.render_ms, at.saturating_duration_since(start));
        }
    }

    /// The running averages for the log.
    pub(crate) fn averages(&self) -> Averages {
        Averages {
            submit_ms: self.submit_ms,
            period_ms: self.period_ms,
            wait_ms: self.wait_ms,
            render_ms: self.render_ms,
        }
    }

    /// The number of frames for the next wait.
    pub(crate) fn frames(&mut self) -> u64 {
        if let (Some(submit), Some(period)) = (self.submit_ms, self.period_ms)
            && period > 0.0
        {
            self.two = next_is_two(self.two, submit / period);
        }
        if self.two { 2 } else { 1 }
    }
}

/// Whether the next wait uses 2 frames, after one that did (`two`) or not.
/// `submit_per_period` is the time from input to submit divided by the
/// frame period.
fn next_is_two(two: bool, submit_per_period: f32) -> bool {
    submit_per_period >= if two { TO_ONE } else { TO_TWO }
}
