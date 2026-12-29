//! The limit on what one frame uploads (`UPLOAD_PER_FRAME`), and the memory
//! each load takes: one line in the log when the loading screen
//! lifts and one more `SETTLED` later, so that a load that starts to need
//! much more memory than the area needs in play shows in every log.
//!
//! The peak is read by a thread of its own, every `EVERY`, because one frame
//! of a load can take seconds and allocate gigabytes that are free again
//! before the next frame. On Windows the numbers are the private bytes the
//! system has committed for the process, which the PC's page file must be
//! able to hold as well (`console::vitals::memory`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bevy::prelude::*;

use crate::sim_host::{Loading, SceneSwap};

const MIB: u64 = 1024 * 1024;

/// How often the thread reads the memory during a load.
const EVERY: Duration = Duration::from_millis(50);

/// How long after the loading screen the memory in play is read. The textures
/// and the meshes of the load are freed by then.
const SETTLED: Duration = Duration::from_secs(5);

/// How many bytes of meshes and textures one frame uploads to the graphics
/// card before the rest waits for the next frame. Each upload goes through a
/// copy in main memory that lives until the card has read it. Without a
/// limit, a new area is uploaded in two or three frames, and the copies of
/// all of its meshes and textures exist at once. A frame in play uploads far
/// less than this.
const UPLOAD_PER_FRAME: usize = 256 * 1024 * 1024;

/// The highest memory seen while its thread runs, which is until it is
/// dropped.
struct Watch {
    peak: Arc<AtomicU64>,
    done: Arc<AtomicBool>,
    before: u64,
}

impl Watch {
    fn start() -> Option<Watch> {
        let before = console::memory()?.footprint;
        let peak = Arc::new(AtomicU64::new(before));
        let done = Arc::new(AtomicBool::new(false));
        let (seen, stop) = (peak.clone(), done.clone());
        std::thread::Builder::new()
            .name("load memory".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    if let Some(memory) = console::memory() {
                        seen.fetch_max(memory.footprint, Ordering::Relaxed);
                    }
                    std::thread::sleep(EVERY);
                }
            })
            .ok()?;
        Some(Watch { peak, done, before })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
    }
}

/// The load being watched, and the area whose memory in play is still to be
/// read.
#[derive(Default)]
struct Loads {
    watch: Option<Watch>,
    lifted: Option<(String, Instant)>,
}

/// The graphics card's memory in use, for the end of a line, where the card
/// reports it.
fn card() -> String {
    crate::video_memory::latest().map_or_else(String::new, |(_, used)| {
        format!(", and {used} MiB of the graphics card")
    })
}

fn watch(loading: Option<Res<Loading>>, swap: Option<Res<SceneSwap>>, mut loads: Local<Loads>) {
    let Some(loading) = loading else {
        return;
    };
    if loading.active && loads.watch.is_none() {
        loads.watch = Watch::start();
        loads.lifted = None;
    }
    if !loading.active
        && let Some(watch) = loads.watch.take()
        && let Some(now) = console::memory()
    {
        // A session's first area loads under a screen that has no name.
        let module = match swap {
            Some(swap) if loading.module.is_empty() => swap.level.name().to_string(),
            _ => loading.module.clone(),
        };
        info!(
            target: "memory",
            "loading {module} took {} MiB at the peak, from {} MiB before to {} MiB after{}",
            watch.peak.load(Ordering::Relaxed).max(now.footprint) / MIB,
            watch.before / MIB,
            now.footprint / MIB,
            card(),
        );
        loads.lifted = Some((module, Instant::now()));
    }
    if let Some((module, _)) = loads.lifted.take_if(|(_, at)| at.elapsed() >= SETTLED)
        && let Some(now) = console::memory()
    {
        info!(target: "memory", "{module} takes {} MiB in play{}", now.footprint / MIB, card());
    }
}

pub struct LoadMemoryPlugin;

impl Plugin for LoadMemoryPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(bevy::render::render_asset::RenderAssetBytesPerFrame::new(
            UPLOAD_PER_FRAME,
        ))
        .add_systems(Last, watch);
    }
}
