//! Experiment E2 of the design of space and vehicles: a character walks 1,000
//! times through the airlock of a ship that turns. It fails when the character is
//! 1 mm or more from its place after a crossing. The digests are the same on
//! every platform.
//!
//! `cargo run --release -p sim --features probes --example airlock [walks]`
//! With the word `probes` it runs the probe group `airlock` instead.

use std::process::ExitCode;

use sim::airlock_probes::{FAR, NEAR, probes, walk};

fn main() -> ExitCode {
    sim::set_default_stage_plugins([std::sync::Arc::new(combat_action::CombatActionPlugin)
        as std::sync::Arc<dyn sim::SimPlugin>]);
    if std::env::args().nth(1).as_deref() == Some("probes") {
        let checks = probes();
        for (name, result) in &checks {
            let (word, said) = match result {
                Ok(said) => ("pass", said),
                Err(said) => ("FAIL", said),
            };
            println!("{word}  {name}: {said}");
        }
        let passed = checks.iter().all(|(_, result)| result.is_ok());
        return if passed {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let walks = std::env::args()
        .nth(1)
        .map_or(Ok(1_000), |walks| walks.parse());
    let Ok(walks) = walks else {
        eprintln!("the number of walks is no number");
        return ExitCode::FAILURE;
    };
    let mut passed = true;
    for (name, flight) in [("close to the origin", NEAR), ("3.5 km away", FAR)] {
        match walk(flight, walks) {
            Ok(walked) => {
                let word = if walked.is_exact() { "pass" } else { "FAIL" };
                let digest = blake3::Hash::from(walked.digest).to_hex();
                println!("{word}  {name}: {walked}");
                println!("      digest {digest}");
                passed &= walked.is_exact();
            }
            Err(error) => {
                println!("FAIL  {name}: {error}");
                passed = false;
            }
        }
    }
    if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
