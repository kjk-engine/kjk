//! `kjk mod audit`: every event of a recorded game, as a list or as JSON
//! (docs/modding-sdk/event-log.md).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use audit_log::LogArgs;
use kjk_game::profile::LoadedProfile;
use sim::event_log::{LogEntry, LogFilter};
use sim::{Recording, UniverseRecording};

use crate::levels::Installers;

/// The recordings, and which part of their log somebody wants.
#[derive(Debug, Clone, clap::Args)]
pub struct AuditArgs {
    /// One or more recordings (`.kjkf` or `.kjkr`), in the order in which they were made.
    #[arg(id = "path", value_name = "FILES", required = true)]
    files: Vec<PathBuf>,
    #[command(flatten)]
    log: LogArgs,
}

/// How much of the game was replayed.
#[derive(Default)]
struct Played {
    ticks: u64,
    ms: u64,
}

/// Writes the log, and answers with one sentence about it.
pub fn run(args: &AuditArgs, profile: Option<&Arc<LoadedProfile>>) -> Result<String, String> {
    let filter = args.log.filter();
    let mut log = args.log.writer()?;
    let mut played = Played::default();
    let mut replayed = Ok(());
    for file in &args.files {
        let each = &mut |entry: LogEntry| log.take(&entry);
        replayed = replay(file, profile, &filter, &mut played, each);
        if replayed.is_err() {
            break;
        }
    }
    let events = log.end()?;
    replayed?;
    Ok(format!(
        "{events} in {}.{:03} seconds of play ({} ticks).",
        played.ms / 1_000,
        played.ms % 1_000,
        played.ticks,
    ))
}

fn named(path: &Path, why: &dyn std::fmt::Display) -> String {
    format!("{}: {why}", path.display())
}

/// Replays one recording, and calls `each` with its events.
fn replay(
    file: &Path,
    profile: Option<&Arc<LoadedProfile>>,
    filter: &LogFilter,
    played: &mut Played,
    each: &mut dyn FnMut(LogEntry),
) -> Result<(), String> {
    let bytes = std::fs::read(file).map_err(|why| named(file, &why))?;
    let recording =
        Recording::from_file(&bytes).map_err(|why| match UniverseRecording::decode(&bytes) {
            Ok(_) => named(
                file,
                &"This is a recording of a server. Use the program kjk-server for it.",
            ),
            Err(_) => named(file, &why),
        })?;
    let discovery = crate::discover();
    let mut installers = Installers::with_profile(profile.cloned());
    let level =
        (installers.recording_level(&discovery, &recording)).map_err(|why| named(file, &why))?;
    let rules = profile.map_or_else(
        || Arc::new(rules::RuleBook::defaults()),
        |loaded| Arc::clone(&loaded.rules),
    );
    let end = recording.log_events(
        &level,
        &mut |announcement| {
            installers
                .get(&discovery, &announcement.game)?
                .level_for(announcement)
        },
        &rules,
        filter,
        each,
    );
    let ticks_to = |upto: u64| {
        let ticks = recording.ticks.len() as u64;
        upto.saturating_sub(recording.start.tick).min(ticks)
    };
    let ticks = ticks_to(match &end {
        Ok(last) => last.tick,
        Err(broken) => broken.tick,
    });
    let ran = &recording.ticks[..ticks as usize];
    played.ticks += ticks;
    played.ms += ran.iter().map(|tick| u64::from(tick.msec)).sum::<u64>();
    end.map(|_| ()).map_err(|broken| {
        let reason = broken
            .reason
            .map_or_else(String::new, |why| format!(" ({why})"));
        let checks = recording.checkpoints.iter().map(|(tick, _)| *tick);
        let right = checks.take_while(|tick| *tick < broken.tick).last();
        let right = right.unwrap_or(recording.start.tick);
        named(
            file,
            &format!(
                "The replay differs from the recording at tick {}{reason}. The list is right up \
                 to tick {right}. Use the version of kjk and the profile that made the \
                 recording. If you did, the file is damaged or somebody changed it.",
                broken.tick
            ),
        )
    })
}
