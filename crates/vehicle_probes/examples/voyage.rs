//! Writes the hashes of the ship's run (`vehicle_probes::voyage`) to a file:
//! `cargo run --profile ci-test -p vehicle_probes --example voyage -- hashes.txt`
//!
//! Without a name it only prints them.

use std::process::ExitCode;

fn main() -> ExitCode {
    vehicle_probes::begin();
    let lines = match vehicle_probes::voyage::run(false) {
        Ok(report) => report.lines(),
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    print!("{lines}");
    if let Some(path) = std::env::args_os().nth(1)
        && let Err(error) = std::fs::write(&path, lines)
    {
        eprintln!("{}: {error}", path.to_string_lossy());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
