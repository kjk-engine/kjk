//! Experiments that the design of space and vehicles rests on. Each has a rule
//! that it passes or fails.
//!
//! `cargo run --release -p space_lab` runs all of them and prints what they
//! measured. The digest at the end is the same on every platform. The name of an experiment
//! behind `--` runs only that one, and a name that no experiment has is an error.

mod airlock;
mod positions;

use std::process::ExitCode;

/// What one experiment found out.
pub struct Verdict {
    /// Its rule, and what was measured against it.
    pub rule: String,
    pub passed: bool,
}

type Experiment = fn(&mut blake3::Hasher) -> Vec<Verdict>;

const EXPERIMENTS: [(&str, Experiment); 2] =
    [("positions", positions::run), ("airlock", airlock::run)];

fn main() -> ExitCode {
    let only = std::env::args().nth(1);
    if let Some(only) = &only
        && !EXPERIMENTS.iter().any(|(name, _)| name == only)
    {
        eprintln!("no experiment has the name {only:?}");
        return ExitCode::FAILURE;
    }
    let mut failed = 0;
    let mut digest = blake3::Hasher::new();
    for (name, run) in EXPERIMENTS {
        if only.as_deref().is_some_and(|only| only != name) {
            continue;
        }
        println!("{name}");
        for verdict in run(&mut digest) {
            let word = if verdict.passed { "pass" } else { "FAIL" };
            failed += usize::from(!verdict.passed);
            println!("  {word}  {}", verdict.rule);
        }
    }
    println!("digest {}", digest.finalize().to_hex());
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
