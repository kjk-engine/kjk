//! Reads, compiles and builds the examples in the documents for people who make mods, without the
//! files of a game:
//! `cargo run --release -p vehicle_probes --features mods --example guide`

use std::process::ExitCode;

fn main() -> ExitCode {
    vehicle_probes::begin();
    let mut passed = true;
    for (name, result) in vehicle_probes::guide::probes() {
        let (word, said) = match &result {
            Ok(said) => ("pass", said),
            Err(why) => ("FAIL", why),
        };
        println!("  {word}  {name}: {said}");
        passed &= result.is_ok();
    }
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
