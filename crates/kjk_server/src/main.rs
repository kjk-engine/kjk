//! The program `kjk-server` (docs/SERVER.md).

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kjk_server::{Ports, Settings, run};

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
      Reads the settings and says what is wrong with them.

Ctrl+C stops a process. It saves its universe before it ends.
docs/SERVER.md describes the settings.";

fn main() -> ExitCode {
    let asked: Vec<String> = std::env::args().skip(1).collect();
    let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
    let done = match asked[..] {
        ["directory", file] => {
            with_stop(|stops| run::directory(&Settings::read(Path::new(file))?, stops, &say))
        }
        ["universe", nth, file] => with_stop(|stops| {
            let nth = nth
                .parse()
                .map_err(|_| format!("{nth:?} is no number of a universe"))?;
            let settings = Settings::read(Path::new(file))?;
            let world = Ports::new(&settings)?;
            run::universe(&settings, &world, nth, stops, &say)
        }),
        ["check", file] => Settings::read(Path::new(file)).and_then(|settings| {
            Ports::new(&settings)?;
            say("the settings are right");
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
