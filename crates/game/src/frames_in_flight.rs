//! A cap on the frames the GPU has not finished, for headless runs.
//!
//! A window's swapchain makes the CPU wait once 2 or 3 frames are queued.
//! A headless run draws into an image and has no such wait, so the CPU can
//! submit hundreds of frames ahead of the GPU whenever the GPU is a little
//! slower. A picture or the first frame of a new shader then waits behind
//! that whole queue: 14 to 18 s at 3840x2160 in headless Studio. Every
//! headless run of the game and of Studio gets this cap, which waits at the
//! start of a frame until fewer than `MOST` frames are unfinished.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::{Render, RenderApp, RenderSystems};

/// How many frames may be on the GPU at once in a headless run, as a
/// swapchain allows.
pub(crate) const MOST: u64 = 3;

/// The longest a frame waits for the GPU, so that a lost callback never
/// stops the program.
const LONGEST_WAIT: Duration = Duration::from_secs(2);

/// The frames the render thread submitted, and those the GPU finished.
#[derive(Resource, Clone, Default)]
pub(crate) struct InFlight(Arc<Counts>);

#[derive(Default)]
struct Counts {
    submitted: AtomicU64,
    finished: AtomicU64,
}

impl InFlight {
    /// Waits until fewer than `most` submitted frames are unfinished.
    pub(crate) fn wait_below(&self, device: &RenderDevice, most: u64) {
        let waited = Instant::now();
        while self.0.submitted.load(Ordering::Acquire)
            >= self.0.finished.load(Ordering::Acquire) + most
            && waited.elapsed() < LONGEST_WAIT
        {
            let _ = device.poll(wgpu::PollType::Poll);
            std::thread::sleep(Duration::from_micros(100));
        }
    }
}

/// Counts the frames of a headless run and of a run with the perf server,
/// which has a cap of its own, and adds the cap to a headless run. A run
/// with a window and without the perf server counts nothing.
pub(crate) struct FramesInFlightPlugin {
    pub(crate) headless: bool,
}

impl Plugin for FramesInFlightPlugin {
    fn build(&self, app: &mut App) {
        if !self.headless && crate::perf_server::folder().is_none() {
            return;
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<InFlight>()
            .add_systems(Render, mark_submitted.in_set(RenderSystems::Cleanup));
        if self.headless {
            render_app.add_systems(
                Render,
                wait.in_set(RenderSystems::ExtractCommands)
                    .in_set(InFlightWait),
            );
        }
    }
}

/// The headless run's wait for the GPU, in `RenderSystems::ExtractCommands`.
/// The perf server starts its render clock after it, so that the clock never
/// counts the wait.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct InFlightWait;

fn wait(device: Res<RenderDevice>, in_flight: Res<InFlight>) {
    in_flight.wait_below(&device, MOST);
}

/// Counts this frame as submitted, and as finished once the GPU is done
/// with it.
fn mark_submitted(queue: Res<RenderQueue>, in_flight: Res<InFlight>) {
    let frame = in_flight.0.submitted.fetch_add(1, Ordering::AcqRel) + 1;
    let in_flight = in_flight.clone();
    queue.on_submitted_work_done(move || {
        in_flight.0.finished.fetch_max(frame, Ordering::AcqRel);
    });
}
