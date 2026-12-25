//! Times the frames of a session with several cells, for the run's report
//! (`net_cells`). Each time that another cell came in, the report has the frames
//! of the second after it, and those between the crossing before and this one.

use std::time::{Duration, Instant};

use serde::Serialize;

use crate::graphics_guard::median;
use crate::perf::thread_cpu_ms;

/// For so long the frames count as those after a cell came in.
const AFTER_ENTERING: Duration = Duration::from_secs(1);

/// The median is that of so many frames at most.
const MOST_FRAMES: usize = 3600;

/// The times of one frame, or of several, in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Times {
    /// From the frame's first system to its last.
    pub main_ms: f32,
    /// The processor time of the main thread in it.
    pub processor_ms: f32,
    /// From its first system to the first system of the frame after it.
    pub whole_ms: f32,
}

impl Times {
    fn of(one: impl Fn(fn(&Times) -> f32) -> f32) -> Times {
        Times {
            main_ms: one(|times| times.main_ms),
            processor_ms: one(|times| times.processor_ms),
            whole_ms: one(|times| times.whole_ms),
        }
    }
}

/// Frames that follow each other.
#[derive(Debug, Clone, Default)]
struct Stretch {
    longest: Times,
    frames: Vec<Times>,
}

impl Stretch {
    fn push(&mut self, frame: Times) {
        let longest = self.longest;
        self.longest = Times::of(|time| time(&longest).max(time(&frame)));
        if self.frames.len() < MOST_FRAMES {
            self.frames.push(frame);
        }
    }

    fn finish(self) -> Frames {
        let median =
            |time: fn(&Times) -> f32| median(&self.frames.iter().map(time).collect::<Vec<f32>>());
        Frames {
            longest: self.longest,
            median: Times::of(median),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Frames {
    pub longest: Times,
    pub median: Times,
}

/// The frames around one crossing.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Crossing {
    /// The cell that came in.
    pub cell: u32,
    /// Those since the crossing before, without its first second.
    pub before: Frames,
    /// Those since the crossing before in which a scene got its entities.
    pub spawns: Frames,
    /// The one that shows the cell.
    pub shows: Times,
    /// Those of the second after the cell came in, with the frame that shows it.
    pub after: Frames,
}

/// Collects the frames of a run.
#[derive(Default)]
pub(crate) struct CellFrames {
    /// When the frame began, and the thread's processor time then.
    began: Option<(Instant, f64)>,
    /// A scene waited for its entities when the last frame ended.
    spawns: bool,
    /// The frame that ended, until the next one begins, and whether a scene got
    /// entities in it.
    ended: Option<(Instant, Times, bool)>,
    stretch: Stretch,
    /// The frames in which a scene got its entities.
    spawning: Stretch,
    /// When the last cell came in, and its crossing, while the first second
    /// after it lasts.
    entered: Option<(Instant, Crossing)>,
    crossings: Vec<Crossing>,
}

impl CellFrames {
    /// A frame begins on this thread.
    pub(crate) fn begin(&mut self) {
        let at = Instant::now();
        if let Some((began, mut frame, spawns)) = self.ended.take() {
            frame.whole_ms = at.duration_since(began).as_secs_f32() * 1e3;
            if let Some((_, crossing)) = &mut self.entered
                && self.stretch.frames.is_empty()
            {
                crossing.shows = frame;
            }
            if spawns {
                self.spawning.push(frame);
            }
            self.stretch.push(frame);
        }
        let is_over =
            |(entered, _): &mut (Instant, Crossing)| at.duration_since(*entered) >= AFTER_ENTERING;
        if let Some((_, crossing)) = self.entered.take_if(is_over) {
            let after = std::mem::take(&mut self.stretch).finish();
            self.crossings.push(Crossing { after, ..crossing });
        }
        self.began = Some((at, thread_cpu_ms().unwrap_or(0.0)));
    }

    /// The frame ends that [`CellFrames::begin`] began. It is counted if
    /// `counts`. A scene waits for its entities if `spawns`.
    pub(crate) fn end(&mut self, counts: bool, spawns: bool) {
        let spawned = std::mem::replace(&mut self.spawns, spawns) || spawns;
        let Some((at, processor_ms)) = self.began.take().filter(|_| counts) else {
            return;
        };
        let frame = Times {
            main_ms: at.elapsed().as_secs_f32() * 1e3,
            processor_ms: (thread_cpu_ms().unwrap_or(0.0) - processor_ms) as f32,
            whole_ms: 0.0,
        };
        self.ended = Some((at, frame, spawned));
    }

    /// `cell` came in, in this frame. When the second after the crossing before
    /// is not over, that one gets the frames so far.
    pub(crate) fn enter(&mut self, cell: u32) {
        let frames = std::mem::take(&mut self.stretch).finish();
        let mut next = Crossing {
            cell,
            spawns: std::mem::take(&mut self.spawning).finish(),
            ..Crossing::default()
        };
        match self.entered.take() {
            Some((_, crossing)) => self.crossings.push(Crossing {
                after: frames,
                ..crossing
            }),
            None => next.before = frames,
        }
        self.entered = Some((Instant::now(), next));
    }

    /// The crossings whose first second is over.
    pub(crate) fn crossings(&self) -> &[Crossing] {
        &self.crossings
    }
}
