//! Plays the sample projects Frontier, Wayfarers and Gate Lanes of `samples/projects` without the
//! files of a game. Words choose the checks whose names have one of them:
//! `cargo run --release -p vehicle_probes --features mods --example projects -- [WORD...]`

use std::process::ExitCode;

fn main() -> ExitCode {
    vehicle_probes::begin();
    let only: Vec<String> = std::env::args().skip(1).collect();
    let mut passed = true;
    for (name, result) in vehicle_probes::projects::probes(&only) {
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
