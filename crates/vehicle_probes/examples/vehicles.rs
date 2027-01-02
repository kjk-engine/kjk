//! Runs the checks of vehicles and space alone, without the game:
//! `cargo run --release -p vehicle_probes --example vehicles`
//!
//! The names of groups behind `--` run only those, such as `-- hover ships`. A name that no group
//! has is an error. With `--need-games` a check that is skipped because KOTOR is missing fails.
//!
//! Several groups run at the same time. The groups in `TIMED` run alone, after the others.

use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use sim::probe::{all_fit, not_skipped};
use vehicle_probes::groups::{GROUPS, Group, TIMED};

/// Runs `group` and prints what it found in one piece. Says whether every check passed.
fn run(&(group, checks): &Group, needs_games: bool) -> bool {
    let began = Instant::now();
    let mut passed = true;
    let mut text = String::new();
    for (name, result) in checks() {
        let result = match needs_games {
            true => not_skipped(result),
            false => result,
        };
        let (word, said) = match &result {
            Ok(said) => ("pass", said),
            Err(said) => ("FAIL", said),
        };
        text += &format!("  {word}  {name}: {said}\n");
        passed &= result.is_ok();
    }
    let took = began.elapsed().as_secs_f32();
    println!("{group} ({took:.1} s)\n{}", text.trim_end());
    passed
}

fn main() -> ExitCode {
    vehicle_probes::begin();
    let mut wanted: Vec<String> = std::env::args().skip(1).collect();
    let before = wanted.len();
    wanted.retain(|name| name != "--need-games");
    let needs_games = wanted.len() < before;
    if let Err(why) = all_fit(&wanted, |name| {
        GROUPS.iter().any(|(group, _)| *group == name)
    }) {
        eprintln!("{why}");
        return ExitCode::FAILURE;
    }
    let chosen = GROUPS
        .iter()
        .filter(|(group, _)| wanted.is_empty() || wanted.iter().any(|name| name == group));
    let (timed, others): (Vec<&Group>, Vec<&Group>) =
        chosen.partition(|(group, _)| TIMED.contains(group));
    let next = AtomicUsize::new(0);
    let threads = thread::available_parallelism().map_or(1, usize::from);
    let (told, results) = mpsc::channel();
    // A check that panics ends the scope with a panic, so the program fails.
    thread::scope(|scope| {
        for _ in 0..threads.min(others.len()) {
            let (told, next, others) = (told.clone(), &next, &others);
            scope.spawn(move || {
                while let Some(group) = others.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let _ = told.send(run(group, needs_games));
                }
            });
        }
    });
    drop(told);
    let mut passed = results.iter().all(|passed| passed);
    for group in timed {
        passed &= run(group, needs_games);
    }
    match passed {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    }
}
