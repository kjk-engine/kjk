//! `kjk mod audit`: every event of a recorded game, as a list or as JSON
//! (docs/modding-sdk/event-log.md).

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use audit_log::{Counted, LogArgs};
use kjk_game::profile::LoadedProfile;
use mod_manager::ErrorCode;
use serde_json::{Value, json};
use sim::event_log::{LogEntry, LogFilter};
use sim::{Recording, UniverseRecording};

use crate::cli_manager;
use crate::cli_mod::OutputFormat;
use crate::levels::Installers;
use crate::mod_reports;

/// The most events in one JSON answer for an AI.
const MOST_EVENTS: usize = 200;

/// The part of the answer that has the texts of mods.
const LOG: &str = "log";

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

/// A log that kjk wrote.
struct Written {
    log: Counted,
    played: Played,
}

impl fmt::Display for Written {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Played { ticks, ms } = self.played;
        write!(
            f,
            "{} in {}.{:03} seconds of play ({ticks} ticks).",
            self.log,
            ms / 1_000,
            ms % 1_000,
        )
    }
}

impl Written {
    fn json(&self) -> Value {
        json!({
            "status": "ok",
            "events": self.log.events,
            "topics": self.log.topics,
            "ticks": self.played.ticks,
            "time_ms": self.played.ms,
        })
    }
}

/// Runs `kjk mod audit` with the profile file `profile`.
///
/// The log goes to the screen or into a file, and the answer of the command is
/// beside it. It goes to the error output, unless it is JSON and the log is in
/// a file. The events quote the texts of mods, so an AI does not get them
/// outside of the answer.
pub fn run(args: &AuditArgs, profile: Option<&Path>) -> ExitCode {
    let (json, to_file) = (args.log.json(), args.log.out().is_some());
    if to_file && let Err(error) = cli_manager::may_write() {
        return cli_manager::refused(json, None, error);
    }
    let in_answer = !to_file && cli_manager::an_ai_reads();
    let mut log = Vec::new();
    let done = crate::cli_profile::load_file(profile).and_then(|loaded| {
        let loaded = loaded.map(|(_, loaded)| loaded);
        write_log(args, loaded.as_ref(), in_answer.then_some(&mut log))
    });
    let log = String::from_utf8_lossy(&log);
    let code = match &done {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    };
    let report = |text: &str, format| cli_manager::report(None, (text, format), &[LOG]);
    if json {
        let mut answer = match &done {
            Ok(written) => written.json(),
            Err(why) => mod_reports::failed(
                ErrorCode::BadRequest,
                why,
                "name recordings that this version of kjk made, and the profile of the game with --profile",
            ),
        };
        if in_answer {
            let events = log
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok());
            let events: Vec<Value> = events.take(MOST_EVENTS).collect();
            answer["more"] = json!(log.lines().count() - events.len());
            answer[LOG] = json!(events);
        }
        let answer = report(&answer.to_string(), OutputFormat::Json);
        if to_file || in_answer {
            outln!("{answer}");
        } else {
            eprintln!("{answer}");
        }
        return code;
    }
    if !log.is_empty() {
        outln!("{}", report(log.trim_end(), OutputFormat::Text));
    }
    match done {
        Ok(written) => eprintln!("{written}"),
        Err(why) => eprintln!("{}", report(&why, OutputFormat::Text)),
    }
    code
}

/// Writes the log into `into`, or else to the place that `args` names.
fn write_log(
    args: &AuditArgs,
    profile: Option<&Arc<LoadedProfile>>,
    into: Option<&mut Vec<u8>>,
) -> Result<Written, String> {
    let filter = args.log.filter();
    let mut log = match into {
        Some(into) => args.log.writer_into(Box::new(into)),
        None => args.log.writer()?,
    };
    let mut played = Played::default();
    let mut replayed = Ok(());
    for file in &args.files {
        let each = &mut |entry: LogEntry| log.take(&entry);
        replayed = replay(file, profile, &filter, &mut played, each);
        if replayed.is_err() {
            break;
        }
    }
    let log = log.end()?;
    replayed?;
    Ok(Written { log, played })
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
