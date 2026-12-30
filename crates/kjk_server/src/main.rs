//! The program `kjk-server` (docs/SERVER.md).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use audit_log::LogArgs;
use clap::Parser as _;
use kjk_server::{Ports, Settings, replay, run};
use sim::CellId;
use sim::event_log::LogEntry;

const HELP: &str = "\
Runs a server of several universes without a window.

  kjk-server directory <settings.toml>
      Runs the directory. A server has one. It tells the other processes where
      everybody is.

  kjk-server universe <number> <settings.toml>
      Runs one universe of the server. The first one has the number 0. A second
      process with the same number waits until the first one stops, and then it
      goes on with the universe.

  kjk-server check <settings.toml>
      Reads the settings and says what is wrong with them. With the folders of
      KOTOR it also loads every area where ships can land.

  kjk-server replay <number> <recording> <settings.toml>
      Replays a recording of the universe with this number, says whether
      everything happens again, and lists its cells.

  kjk-server replay-cell <number> <cell> <recording> <folder> <settings.toml>
      Makes recordings of one cell alone and writes them into the folder.

  kjk-server audit <number> <recording> <settings.toml> [options]
      Replays a recording and lists every event in it, such as who died, who
      docked and what a mod changed. The options are those of
      \"kjk mod audit\", and \"kjk-server audit --help\" lists them.

Ctrl+C stops a process. It saves its universe before it ends.
docs/SERVER.md describes the settings.";

/// Replays a recording of a universe and lists every event in it, such as who died, who docked and
/// what a mod changed.
#[derive(clap::Parser)]
#[command(name = "kjk-server audit")]
struct Audit {
    /// The number of the universe. The first one has the number 0.
    number: String,
    /// The recording (`.kjkr`).
    recording: PathBuf,
    /// The settings of the server (`.toml`).
    settings: String,
    #[command(flatten)]
    log: LogArgs,
}

fn main() -> ExitCode {
    let asked: Vec<String> = std::env::args().skip(1).collect();
    let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
    let done = match asked[..] {
        ["directory", file] => {
            with_stop(|stops| run::directory(&Settings::read(Path::new(file))?, stops, &say))
        }
        ["universe", nth, file] => with_stop(|stops| {
            let nth = number_of(nth)?;
            let settings = Settings::read(Path::new(file))?;
            let world = Ports::new(&settings)?;
            run::universe(&settings, &world, nth, stops, &say)
        }),
        ["replay", nth, recording, file] => with_world(nth, file, |world, nth| {
            replays(world, nth, Path::new(recording))
        }),
        ["replay-cell", nth, cell, recording, into, file] => with_world(nth, file, |world, nth| {
            let cell = cell
                .parse()
                .map_err(|_| format!("{cell:?} is no number of a cell"))?;
            let (recording, into) = (Path::new(recording), Path::new(into));
            let cut = replay::cell(world, nth, recording, CellId(cell), into)?;
            for file in &cut.files {
                say(&file.display().to_string());
            }
            say(&format!(
                "{} ticks of the cell {cell} are in {} recordings. These ticks need the other cells: {:?}",
                cut.ticks,
                cut.files.len(),
                cut.missing
            ));
            Ok(())
        }),
        ["audit", ref words @ ..] => {
            let asked = std::iter::once("kjk-server audit").chain(words.iter().copied());
            match Audit::try_parse_from(asked) {
                Ok(audit) => audits(&audit),
                // The answer to `--help` comes this way too.
                Err(why) => why.exit(),
            }
        }
        ["check", file] => Settings::read(Path::new(file)).and_then(|settings| {
            let world = Ports::new(&settings)?;
            say("the settings are right");
            if settings.games.is_some() {
                let areas = world.check_areas()?;
                say(&format!("ships can land in {areas} areas of KOTOR 1"));
            }
            Ok(())
        }),
        _ => {
            println!("{HELP}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn number_of(nth: &str) -> Result<u16, String> {
    nth.parse()
        .map_err(|_| format!("{nth:?} is no number of a universe"))
}

/// Reads the settings, and runs `work` with their world and the universe `nth`.
fn with_world(
    nth: &str,
    file: &str,
    work: impl FnOnce(&Ports, u16) -> Result<(), String>,
) -> Result<(), String> {
    let settings = Settings::read(Path::new(file))?;
    let nth = number_of(nth)?;
    settings.universe(nth)?;
    work(&Ports::new(&settings)?, nth)
}

fn replays(world: &Ports, nth: u16, recording: &Path) -> Result<(), String> {
    let ticks = replay::whole(world, nth, recording)?;
    say(&format!("all {ticks} ticks are the same again"));
    for (cell, ticks) in replay::cells(recording)? {
        say(&format!("the cell {} has {ticks} ticks", cell.0));
    }
    Ok(())
}

/// Writes the log of a recording, and says how many events it has.
fn audits(audit: &Audit) -> Result<(), String> {
    with_world(&audit.number, &audit.settings, |world, nth| {
        let mut log = audit.log.writer()?;
        let filter = audit.log.filter();
        let each = &mut |entry: LogEntry| log.take(&entry);
        let ticks = replay::audit(world, nth, &audit.recording, &filter, each);
        let events = log.end()?;
        eprintln!("{events} in {} ticks", ticks?);
        Ok(())
    })
}

fn say(what: &str) {
    println!("{what}");
}

/// Runs `work` with a flag that Ctrl+C sets.
fn with_stop(work: impl FnOnce(&AtomicBool) -> Result<(), String>) -> Result<(), String> {
    let stops = Arc::new(AtomicBool::new(false));
    let sets = Arc::clone(&stops);
    ctrlc::set_handler(move || sets.store(true, Ordering::Relaxed))
        .map_err(|why| format!("Ctrl+C would not stop the server: {why}"))?;
    work(&stops)
}
