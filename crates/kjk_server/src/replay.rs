//! Replays the recordings of a server (docs/SERVER.md).

use std::path::{Path, PathBuf};

use sim::event_log::{LogEntry, LogFilter};
use sim::{CellId, UniverseRecording};

use crate::{SavedLevels, Settings, World};

/// The folder with the recordings of the universe `nth`.
pub fn folder(settings: &Settings, nth: u16) -> PathBuf {
    let all = settings.folder.join("recordings");
    all.join(format!("universe-{nth}"))
}

fn read(file: &Path) -> Result<UniverseRecording, String> {
    let named = |why: String| format!("{}: {why}", file.display());
    let bytes = std::fs::read(file).map_err(|why| named(why.to_string()))?;
    UniverseRecording::decode(&bytes).map_err(|why| named(why.to_string()))
}

/// Replays a recording of the universe `nth`. The answer is how many ticks it has. It is an
/// error when the universe is not the same after each of them.
pub fn whole(world: &dyn World, nth: u16, file: &Path) -> Result<usize, String> {
    let recording = read(file)?.with_rules(world.rules());
    let levels = SavedLevels::of_recording(world, nth, &recording);
    levels.end(recording.replay(|cell| levels.of(cell, "")))?;
    Ok(recording.ticks.len())
}

/// Replays a recording of the universe `nth`, and gives every event in it that `filter` wants to
/// `each` (docs/modding-sdk/event-log.md). The answer is how many ticks it has.
pub fn audit(
    world: &dyn World,
    nth: u16,
    file: &Path,
    filter: &LogFilter,
    each: &mut dyn FnMut(LogEntry),
) -> Result<usize, String> {
    let recording = read(file)?.with_rules(world.rules());
    let levels = SavedLevels::of_recording(world, nth, &recording);
    levels.end(recording.log_events(|cell| levels.of(cell, ""), filter, each))?;
    Ok(recording.ticks.len())
}

/// The cells in a recording, each with the number of its ticks.
pub fn cells(file: &Path) -> Result<Vec<(CellId, usize)>, String> {
    let recording = read(file)?;
    let mut all = std::collections::BTreeMap::new();
    for cell in recording
        .ticks
        .iter()
        .flat_map(|tick| tick.step3_deltas.keys())
    {
        *all.entry(*cell).or_insert(0) += 1;
    }
    Ok(all.into_iter().collect())
}

/// What [`cell`] wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cut {
    pub files: Vec<PathBuf>,
    pub ticks: usize,
    /// The ticks of the cell that no file has.
    pub missing: Vec<u64>,
}

/// Makes recordings of `cell` alone from a recording of the universe `nth`, and writes them
/// into the folder `into`. Each one replays with [`whole`].
pub fn cell(
    world: &dyn World,
    nth: u16,
    file: &Path,
    cell: CellId,
    into: &Path,
) -> Result<Cut, String> {
    let recording = read(file)?.with_rules(world.rules());
    let levels = SavedLevels::of_recording(world, nth, &recording);
    let alone = levels.end(recording.alone(cell, |cell| levels.of(cell, "")))?;
    let failed = |why: std::io::Error| format!("{}: {why}", into.display());
    std::fs::create_dir_all(into).map_err(failed)?;
    let mut files = Vec::new();
    for part in &alone.parts {
        let name = format!("cell-{}-{:012}.kjkr", cell.0, part.ticks[0].tick);
        std::fs::write(into.join(&name), part.encode()).map_err(failed)?;
        files.push(into.join(name));
    }
    Ok(Cut {
        files,
        ticks: alone.ticks(),
        missing: alone.missing,
    })
}
