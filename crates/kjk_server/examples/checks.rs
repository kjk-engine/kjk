//! The checks of a server that need no files of a game:
//! `cargo run --release -p kjk_server --features probes --example checks`. They run the processes
//! of the server as threads, and players connect to them over UDP on this computer.
//!
//! The arguments are the names of the checks to run. Without any, all of them run.

use std::path::Path;
use std::process::ExitCode;

use kjk_server::game_probes::{
    a_server_has_the_mods_of_its_settings, a_ship_lands_in_a_generated_system, an_area_flies_along,
    friends_play_a_sample_project, the_game_plays_on_a_server,
};
use kjk_server::probes::a_crew_flies_to_another_server;

type Check = fn(&Path) -> Result<String, String>;

const CHECKS: [(&str, Check); 6] = [
    ("crew", a_crew_flies_to_another_server),
    ("game", the_game_plays_on_a_server),
    ("areas", an_area_flies_along),
    ("generated", a_ship_lands_in_a_generated_system),
    ("mods", a_server_has_the_mods_of_its_settings),
    ("friends", friends_play_a_sample_project),
];

fn main() -> ExitCode {
    let asked: Vec<String> = std::env::args().skip(1).collect();
    let is_known = |name: &&String| CHECKS.iter().any(|(own, _)| own == name);
    if let Some(name) = asked.iter().find(|name| !is_known(name)) {
        let names = CHECKS.map(|(name, _)| name);
        eprintln!("there is no check {name:?}, only {names:?}");
        return ExitCode::from(2);
    }
    let mut failed = 0;
    for (name, check) in CHECKS {
        if !asked.is_empty() && !asked.iter().any(|one| one == name) {
            continue;
        }
        let own = format!("kjk-server-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(own);
        let done = check(&folder);
        let _ = std::fs::remove_dir_all(&folder);
        match done {
            Ok(told) => println!("pass  {name}: {told}"),
            Err(why) => {
                failed += 1;
                println!("FAIL  {name}: {why}");
            }
        }
    }
    match failed {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
