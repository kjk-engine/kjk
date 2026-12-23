//! Runs the probes of vehicles alone, without the game:
//! `cargo run --release -p vehicle_probes --example vehicles`
//!
//! The names of groups behind `--` run only those, such as `-- hover ships`.

use std::process::ExitCode;

use sim::probe::Checks;

fn main() -> ExitCode {
    let groups: [(&str, fn() -> Checks); 10] = [
        ("seats", vehicle_probes::seats),
        ("hover", vehicle_probes::hover),
        ("ships", vehicle_probes::ships),
        ("docks", vehicle_probes::docks::probes),
        ("vehicle guns", vehicle_probes::guns::probes),
        ("vehicle pilots", vehicle_probes::pilots::probes),
        ("voyage", vehicle_probes::voyage::probes),
        ("vehicle network", vehicle_probes::network::probes),
        ("vehicle crew", vehicle_probes::crew::probes),
        ("star systems", vehicle_probes::systems::probes),
    ];
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let mut passed = true;
    for (group, checks) in groups {
        if !wanted.is_empty() && !wanted.iter().any(|name| name == group) {
            continue;
        }
        println!("{group}");
        for (name, result) in checks() {
            let (word, said) = match &result {
                Ok(said) => ("pass", said),
                Err(said) => ("FAIL", said),
            };
            println!("  {word}  {name}: {said}");
            passed &= result.is_ok();
        }
    }
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
