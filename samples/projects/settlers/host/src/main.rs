//! The program `settlers-server` (`samples/projects/settlers/README.md`).

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kjk_server::{Settings, run};
use settlers_host::{Journal, Ledger, purses, world};

const HELP: &str = "\
Runs the server of the project Settlers.

  settlers-server directory <settings.toml>
      Runs the directory. It tells the other processes where everybody is.

  settlers-server universe <number> <settings.toml> <mod folder>
      Runs one universe of the server. The first one has the number 0.

  settlers-server check <settings.toml> <mod folder>
      Reads the settings and the mod and says what is wrong with them.

  settlers-server ledger <settings.toml>
      Adds up the ledgers and prints what everybody has got and given.

Ctrl+C stops a process. It saves its universe before it ends.";

/// The folder of the ledgers, inside of the folder with everything that the server saves.
const LEDGERS: &str = "ledgers";
/// The folder of the journals, at the same place.
const JOURNALS: &str = "journals";

fn main() -> ExitCode {
    let asked: Vec<String> = std::env::args().skip(1).collect();
    let asked: Vec<&str> = asked.iter().map(String::as_str).collect();
    let done = match asked[..] {
        ["directory", file] => {
            with_stop(|stops| run::directory(&Settings::read(Path::new(file))?, stops, &say))
        }
        ["universe", nth, file, mod_folder] => with_stop(|stops| {
            let nth: u16 =
                (nth.parse()).map_err(|_| format!("{nth:?} is no number of a universe"))?;
            let settings = Settings::read(Path::new(file))?;
            let world = world(&settings, Path::new(mod_folder))?;
            // The server asks this one about every trade of the mod.
            let ledger = Ledger::open(&settings.folder.join(LEDGERS), nth)?;
            sim::set_trade_approver(Arc::new(ledger));
            // It hears of everything that happens in the universe.
            let journals = settings.folder.join(JOURNALS);
            let world =
                world.with_program(move |nth| Ok(Box::new(Journal::open(&journals, nth)?)));
            run::universe(&settings, &world, nth, stops, &say)
        }),
        ["check", file, mod_folder] => Settings::read(Path::new(file)).and_then(|settings| {
            world(&settings, Path::new(mod_folder))?;
            say("the settings and the mod are right");
            Ok(())
        }),
        ["ledger", file] => Settings::read(Path::new(file)).and_then(|settings| {
            let (trades, purses) = purses(&settings.folder.join(LEDGERS))?;
            for ((owner, what), count) in purses {
                say(&format!("{owner} {what} {count}"));
            }
            say(&format!("{trades} trades"));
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
