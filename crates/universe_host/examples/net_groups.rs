//! Runs the checks of the network (`kjk net probes`) alone, without the game:
//! `cargo run --release -p universe_host --features probes --example net_groups`
//!
//! Names of groups behind `--` run only those, such as `-- "far ships"`. A name that no group has
//! is an error.

use std::process::ExitCode;

fn main() -> ExitCode {
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let groups = net::probes::groups();
    let is_group = |name: &str| groups.iter().any(|(group, _)| *group == name);
    if let Err(why) = sim::probe::all_fit(&wanted, is_group) {
        eprintln!("{why}");
        return ExitCode::FAILURE;
    }
    let mut passed = true;
    for (group, run) in groups {
        if !wanted.is_empty() && !wanted.iter().any(|name| name == group) {
            continue;
        }
        println!("{group}");
        for probe in &run().list {
            let word = if probe.pass { "pass" } else { "FAIL" };
            println!(
                "  {word}  {}: {} ({})",
                probe.name, probe.detail, probe.expect
            );
            passed &= probe.pass;
        }
    }
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
