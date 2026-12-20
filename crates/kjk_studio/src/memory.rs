//! kjk Studio's memory after each step that can make it grow: a drawing of
//! the area, a placement of the plants, a redo, and a change the watcher
//! applied. `SETTLE` after a step, the log says the footprint then, how it
//! changed since the step before, and the highest it reached in between.
//! `live.json` gives the footprint now and the highest since Studio started.
//! On macOS the footprint counts the graphics card's allocations.
//!
//! The highest figures come from the system's own count of the highest
//! footprint (`console::Memory::highest`), not only from readings taken
//! once a frame. A drawing's peak comes in the frame that hands the new
//! scene to the graphics card and lasts less than a second, so a reading
//! once a frame missed it: on 2026-12-20 Studio said 20,827 MB in 402dxn
//! while the kernel saw 28,286 MB.

use std::time::{Duration, Instant};

use bevy::prelude::*;

use crate::state::EditorState;

/// How long after a step its footprint is noted, so that what the step
/// replaced has been freed.
const SETTLE: Duration = Duration::from_secs(3);

const MB: u64 = 1024 * 1024;

/// The steps counted so far, and the footprint noted after the last one.
#[derive(Default)]
pub(crate) struct Noted {
    steps: Steps,
    /// The steps that happened since the last note, and when the last of
    /// them happened.
    pending: Option<(Vec<&'static str>, Instant)>,
    last_mb: Option<u64>,
    peak_since_mb: u64,
    /// The system's highest footprint at the last note.
    highest_at_note_mb: u64,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Steps {
    drawings: u32,
    flora: u64,
    redos: u32,
    watched: u32,
}

/// Keeps `live.json`'s memory up to date and logs the footprint after each
/// step.
pub(crate) fn note(
    mut state: ResMut<EditorState>,
    flora: Option<Res<kjk_game::grass_load::FloraRedraw>>,
    redos: Option<Res<kjk_game::redo::Redos>>,
    mut noted: Local<Noted>,
) {
    let Some(memory) = console::memory() else {
        return;
    };
    let now_mb = memory.footprint / MB;
    let highest_mb = memory.highest / MB;
    let peak_mb = state.memory_mb.1.max(now_mb).max(highest_mb);
    if state.memory_mb != (now_mb, peak_mb) {
        state.memory_mb = (now_mb, peak_mb);
    }
    noted.peak_since_mb = noted.peak_since_mb.max(now_mb);
    // The system's highest rose since the last note: its new value was
    // reached in between.
    if highest_mb > noted.highest_at_note_mb {
        noted.peak_since_mb = noted.peak_since_mb.max(highest_mb);
    }
    let steps = Steps {
        drawings: state.drawings(),
        flora: flora.map_or(0, |flora| flora.0),
        redos: redos.map_or(0, |redos| redos.finished_all()),
        watched: state.watched,
    };
    let before = noted.steps;
    if steps != before {
        let mut names = Vec::new();
        if steps.drawings != before.drawings {
            names.push("a drawing of the area");
        }
        if steps.flora != before.flora {
            names.push("a placement of the plants");
        }
        if steps.redos != before.redos {
            names.push("a redo");
        }
        if steps.watched != before.watched {
            names.push("a change of the area's files");
        }
        noted.steps = steps;
        let pending = noted.pending.get_or_insert_with(|| (Vec::new(), Instant::now()));
        for name in names {
            if !pending.0.contains(&name) {
                pending.0.push(name);
            }
        }
        pending.1 = Instant::now();
    }
    let Some((names, at)) = noted.pending.as_ref() else {
        return;
    };
    if at.elapsed() < SETTLE {
        return;
    }
    let change = noted.last_mb.map_or_else(String::new, |last| {
        let delta = now_mb as i64 - last as i64;
        format!(", {}{} MB since the step before", if delta >= 0 { "+" } else { "" }, delta)
    });
    info!(
        target: "studio",
        "memory: {now_mb} MB after {}{change}, at most {} MB in between, at most {peak_mb} MB since Studio started",
        names.join(" and "),
        noted.peak_since_mb,
    );
    noted.last_mb = Some(now_mb);
    noted.peak_since_mb = now_mb;
    noted.highest_at_note_mb = highest_mb;
    noted.pending = None;
}
