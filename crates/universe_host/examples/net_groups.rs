//! Runs the checks of the network (`kjk net probes`) alone, without the game:
//! `cargo run --release -p universe_host --features probes --example net_groups`
//!
//! Names of groups behind `--` run only those, such as `-- "far ships"`.

use std::process::ExitCode;

fn main() -> ExitCode {
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let mut passed = true;
    for (group, run) in net::probes::groups() {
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
