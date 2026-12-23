//! Plays the sessions of the host's checks alone, without the game:
//! `cargo run --release -p universe_host --features probes --example sessions`
//!
//! Names of sessions behind `--` play only those, such as `-- "a break"`.

use std::process::ExitCode;

fn main() -> ExitCode {
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let mut sessions = universe_host::probes::sessions();
    sessions.retain(|(name, _)| wanted.is_empty() || wanted.iter().any(|own| own == name));
    let played = universe_host::probes::play(&sessions);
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
