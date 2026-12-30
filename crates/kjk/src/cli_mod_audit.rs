//! `kjk mod audit`: every event of a recorded game, as a list or as JSON
//! (docs/modding-sdk/event-log.md).

use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kjk_game::profile::LoadedProfile;
use sim::event_log::{LogEntry, LogFilter, count_json, count_line};
use sim::{Recording, UniverseRecording};

use crate::levels::Installers;

/// Which part of the log somebody wants, and how.
#[derive(Debug, Clone, clap::Args)]
pub struct AuditArgs {
    /// One or more recordings (`.kjkf` or `.kjkr`), in the order in which they were made.
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// Only events with this topic, such as `character.died`. `faction.*` means every topic that
    /// begins with `faction.`. The option can stand more than once.
    #[arg(long = "topic")]
    topics: Vec<String>,
    /// Only events about this character, ship or object. It is a tag, the name of a vehicle
    /// record, `player 1` for the first player, or the number behind the `#` in the list.
    #[arg(long)]
    actor: Option<String>,
    /// Only events from this mod, by its ID. `engine` means the game itself.
    #[arg(long = "from")]
    sender: Option<String>,
    /// Only events from this tick on. The game has 125 ticks in a second.
    #[arg(long, default_value_t = 0)]
    from_tick: u64,
    /// Only events up to this tick.
    #[arg(long, default_value_t = u64::MAX, hide_default_value = true)]
    to_tick: u64,
    /// Print how many events of each topic there are, and not the events.
    #[arg(long)]
    count: bool,
    /// Write each event as one line of JSON.
    #[arg(long)]
    json: bool,
    /// Write the log into this file, and not to the screen.
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
}

/// What the command counts while it writes.
#[derive(Default)]
struct Counted {
    topics: BTreeMap<String, u64>,
    ticks: u64,
    play_ms: u64,
}

/// Writes the log, and answers with one sentence about it.
pub fn run(args: &AuditArgs, profile: Option<&Arc<LoadedProfile>>) -> Result<String, String> {
    let filter = LogFilter {
        topics: args.topics.clone(),
        actor: args.actor.clone(),
        sender: args.sender.clone(),
        ticks: args.from_tick..=args.to_tick,
    };
    let mut out: Box<dyn Write> = match &args.out {
        Some(path) => {
            let file = std::fs::File::create(path).map_err(|why| named(path, &why))?;
            Box::new(BufWriter::new(file))
        }
        None => Box::new(BufWriter::new(std::io::stdout().lock())),
    };
    let mut counted = Counted::default();
    let mut failed = None;
    let mut each = |topics: &mut BTreeMap<String, u64>, entry: LogEntry| {
        *topics.entry(entry.topic.clone()).or_insert(0) += 1;
        if args.count || failed.is_some() {
            return;
        }
        let written = match args.json {
            true => writeln!(out, "{}", entry.json()),
            false => writeln!(out, "{entry}"),
        };
        failed = written.err();
    };
    let mut replayed = Ok(());
    for file in &args.files {
        replayed = replay(file, profile, &filter, &mut counted, &mut each);
        if replayed.is_err() {
            break;
        }
    }
    if args.count {
        for (topic, count) in &counted.topics {
            let written = match args.json {
                true => writeln!(out, "{}", count_json(topic, *count)),
                false => writeln!(out, "{}", count_line(topic, *count)),
            };
            failed = failed.or(written.err());
        }
    }
    failed = failed.or(out.flush().err());
    if let Some(why) = failed {
        // Somebody who reads only the first lines closes the pipe.
        if why.kind() != std::io::ErrorKind::BrokenPipe {
            return Err(format!("The log could not be written: {why}"));
        }
    }
    replayed?;
    let events: u64 = counted.topics.values().sum();
    Ok(format!(
        "{events} events of {} topics in {}.{:03} seconds of play ({} ticks).",
        counted.topics.len(),
        counted.play_ms / 1_000,
        counted.play_ms % 1_000,
        counted.ticks,
    ))
}

fn named(path: &Path, why: &dyn std::fmt::Display) -> String {
    format!("{}: {why}", path.display())
}

/// Replays one recording, and gives its events to `each`.
fn replay(
    file: &Path,
    profile: Option<&Arc<LoadedProfile>>,
    filter: &LogFilter,
    counted: &mut Counted,
    each: &mut dyn FnMut(&mut BTreeMap<String, u64>, LogEntry),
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
        &mut |entry| each(&mut counted.topics, entry),
    );
    let played = |upto: u64| {
        let ticks = recording.ticks.len() as u64;
        upto.saturating_sub(recording.start.tick).min(ticks)
    };
    let ticks = played(match &end {
        Ok(last) => last.tick,
        Err(broken) => broken.tick,
    });
    let ran = &recording.ticks[..ticks as usize];
    counted.ticks += ticks;
    counted.play_ms += ran.iter().map(|tick| u64::from(tick.msec)).sum::<u64>();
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
