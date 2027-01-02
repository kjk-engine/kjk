//! Plays the sessions of the host's checks alone, without the game:
//! `cargo run --release -p universe_host --features probes --example sessions`
//!
//! Names of sessions behind `--` play only those, such as `-- "a break"`. A session with 64 players
//! needs 3 GB, so it plays only when somebody names it. A name that no session has is an error.

use std::process::ExitCode;

fn main() -> ExitCode {
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let mut sessions = universe_host::probes::sessions();
    let crowds = universe_host::probes::crowds();
    let is_session = |name: &str| sessions.iter().chain(&crowds).any(|(own, _)| *own == name);
    if let Err(why) = sim::probe::all_fit(&wanted, is_session) {
        eprintln!("{why}");
        return ExitCode::FAILURE;
    }
    let is_wanted = |name: &str| wanted.iter().any(|own| own == name);
    sessions.retain(|(name, _)| wanted.is_empty() || is_wanted(name));
    let mut played = universe_host::probes::play(&sessions);
    for crowd in crowds.into_iter().filter(|(name, _)| is_wanted(name)) {
        played.extend(universe_host::probes::play(&[crowd]));
    }
    let mut passed = true;
    for probe in &played.list {
        let word = if probe.pass { "pass" } else { "FAIL" };
        println!(
            "  {word}  {}: {} ({})",
            probe.name, probe.detail, probe.expect
        );
        passed &= probe.pass;
    }
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
