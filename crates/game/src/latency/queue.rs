//! How many frames kjk's own limiter lets the graphics card have while the
//! next frame reads input.
//!
//! With 1 frame, the next frame starts when the graphics card has finished
//! the frame before the one just handed off. The input is then as new as it
//! can be. With 2 frames, the graphics card always has the next frame
//! waiting, and the input is one frame older.
//!
//! Measured on an M-series Mac with the graphics card as the bottleneck,
//! 1 frame added about 1.2 ms to every frame, at any frame size, even though
//! the processor always submitted the next frame before the graphics card
//! needed it:
//!
//! | Frame size | Frames | Frames a second | Median delay |
//! |---|---|---|---|
//! | 2560×1440 | 1 | 109.7 | 17.6 ms |
//! | 2560×1440 | 2 | 125.1 | 23.0 ms |
//! | 3840×2160 | 1 | 54.5 | 35.6 ms |
//! | 3840×2160 | 2 | 58.2 | 49.9 ms |
//!
//! The fixed cost matters most when frames are short, and the delay that
//! 1 frame saves is one frame long. So the limiter uses 2 frames once the
//! frame period falls below 10 ms (above 100 frames a second), and 1 frame
//! again once it rises above 12 ms (below about 83 frames a second). The gap
//! between the two thresholds is larger than the 1.2 ms that the change
//! itself makes, so the limiter does not switch back and forth.

use std::time::{Duration, Instant};

/// How much each new frame moves the running averages.
const WEIGHT: f32 = 0.05;
/// With 1 frame queued, the limiter moves to 2 frames below this period.
const TO_TWO_MS: f32 = 10.0;
/// With 2 frames queued, the limiter moves back to 1 frame above this period.
const TO_ONE_MS: f32 = 12.0;

#[derive(Debug, Default)]
pub(crate) struct Queue {
    /// The running average of the time between two frames' starts, in ms.
    period_ms: Option<f32>,
    /// The running average of the time from a frame's input to the submit
    /// of its commands, in ms. Only the log shows it.
    submit_ms: Option<f32>,
    last_start: Option<Instant>,
    two: bool,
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

    /// The running averages of the time from input to submit and of the
    /// frame period, in ms, for the log.
    pub(crate) fn averages(&self) -> (Option<f32>, Option<f32>) {
        (self.submit_ms, self.period_ms)
    }

    /// The number of frames for the next wait.
    pub(crate) fn frames(&mut self) -> u64 {
        if let Some(period) = self.period_ms {
            self.two = next_is_two(self.two, period);
        }
        if self.two { 2 } else { 1 }
    }
}

/// Whether the next wait uses 2 frames, after one that did (`two`) or not.
fn next_is_two(two: bool, period_ms: f32) -> bool {
    if two {
        period_ms <= TO_ONE_MS
    } else {
        period_ms < TO_TWO_MS
    }
}
