//! Pinned determinism hash and format fixture generator for `bumps`
//! (`bumps/README.md`).
//!
//! Lives in its own minimal crate (depending only on `sim` and
//! `combat_builtin`) so `.github/workflows/pin.yml` never builds the rest of
//! `approved_tests` (shaders, audio/ALSA, networking, or `xtask`).

use std::path::PathBuf;
use std::process::ExitCode;

use sim::determinism::{PINNED_TICKS, Setup};

const USAGE: &str = "usage: sim_pin [--fixture | --fixture-only]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => Mode::Hash,
        ["--fixture"] => Mode::HashAndFixture,
        ["--fixture-only"] => Mode::FixtureOnly,
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(mode) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sim_pin: {error}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Hash,
    HashAndFixture,
    FixtureOnly,
}

fn run(mode: Mode) -> Result<(), String> {
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
    match mode {
        Mode::Hash => {
            let hash = checked_hash()?;
            println!("hash={hash}");
        }
        Mode::HashAndFixture => {
            let hash = checked_hash()?;
            let path = write_fixture()?;
            println!("hash={hash}");
            println!("fixture={}", path.display());
        }
        Mode::FixtureOnly => {
            let path = write_fixture()?;
            println!("{}", path.display());
        }
    }
    Ok(())
}

/// Runs the pinned determinism scenario and refuses to pin if any invariant
/// (checks B through G and the proving ground's door) fails.
fn checked_hash() -> Result<String, String> {
    let report = sim::determinism::run(&Setup::pinned(), PINNED_TICKS);
    if !report.fresh_same() {
        return Err("B: a fresh world went another way".into());
    }
    if !report.reversed_same() {
        return Err("C: the seat order changed a step".into());
    }
    if !report.loaded_same() {
        return Err("D: the loaded save went another way".into());
    }
    if !report.replay_same() {
        return Err("E: the replay went another way".into());
    }
    if !report.other_seed_differs {
        return Err("F: the hash does not see the seed".into());
    }
    if !report.rollbacks_unexpected.is_empty() {
        return Err(format!(
            "G: rollbacks from ticks {:?} did not match as expected",
            report.rollbacks_unexpected
        ));
    }
    if report.ground.door_opened_at.is_none() {
        return Err(
            "the pilot never opened the proving ground's door: the run no longer exercises door states"
                .into(),
        );
    }
    Ok(report.final_hash.to_string())
}

/// Writes the kitchen-sink save at this build's versions into the format
/// fixtures (`sim::fixtures::DIR`) and returns its path.
fn write_fixture() -> Result<PathBuf, String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root.canonicalize().unwrap_or(root);
    let dir = root.join(sim::fixtures::DIR);
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let path = dir.join(sim::fixtures::file_name(sim::fixtures::current()));
    let (_, save) = sim::fixtures::kitchen_sink();
    std::fs::write(&path, save.encode()).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(path)
}
