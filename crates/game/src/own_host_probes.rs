//! Checks of the host in the program of a player (`own_host`).

use std::time::Duration;

use bevy::prelude::World;
use sim::probe::check;
use sim::{Level, Snapshot, UniverseRecording};
use universe_host::recorder::recordings;

use crate::net_join::{Joined, Joining, install};
use crate::own_host::{PAD, RECORDINGS};
use crate::sim_host::Driver;

/// A stage plays for this long before and after somebody looks into its universe.
const PLAYS: Duration = Duration::from_millis(600);

/// The session of `joining`, whose host is in the same program, leaves recordings of its stage in
/// the run folder. They can be played again, and the world is the same after each tick. `level`
/// and `start` are the place where the session begins.
pub fn leaves_recordings(
    joining: Joining,
    level: Level,
    start: Snapshot,
) -> Result<String, String> {
    let folder = std::env::temp_dir().join(format!("kjk-recordings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|why| why.to_string())?;
    let mut world = World::new();
    world.insert_resource(console::RunFolder(folder.clone()));
    let pad = level.clone();
    install(
        &mut world,
        joining,
        level,
        start,
        Driver::Player(None),
        None,
    );
    std::thread::sleep(PLAYS);
    let tick = |world: &World| {
        let host = world.resource::<Joined>().joining.own_host.as_ref()?;
        host.look(|universe| universe.cell_mut(PAD).map(|pad| pad.snapshot().tick))?
    };
    // A recording ends when the game looks into the universe, and the next one begins.
    let looked = tick(&world).ok_or("the host does not answer")?;
    std::thread::sleep(PLAYS);
    // The host ends with the session.
    drop(world);
    let played = again(&folder.join(RECORDINGS), &pad);
    let _ = std::fs::remove_dir_all(&folder);
    let played = played?;
    let ends = played.last().map_or(0, |(_, last)| *last);
    check(
        played.len() == 2 && played[0].1 == looked && played[1].0 == looked + 1 && ends > looked,
        format!(
            "the game looked at the tick {looked}, and the first and the last tick of each recording are {played:?}"
        ),
    )
}

/// Plays all recordings in `folder` again. The answer is the first and the last tick of each one.
fn again(folder: &std::path::Path, pad: &Level) -> Result<Vec<(u64, u64)>, String> {
    let files = recordings(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    let mut played = Vec::new();
    for file in files {
        let bytes = std::fs::read(&file).map_err(|why| why.to_string())?;
        let recording = UniverseRecording::decode(&bytes).map_err(|why| why.to_string())?;
        recording.replay(|_| pad.clone())?;
        let ticks = &recording.ticks;
        if let (Some(first), Some(last)) = (ticks.first(), ticks.last()) {
            played.push((first.tick, last.tick));
        }
    }
    Ok(played)
}
