//! Measures the ticks of a large battle between AI pilots (`vehicle_probes::battle`):
//! `cargo run --release -p vehicle_probes --example battle -- 300 60`
//!
//! The first number is how many ships fight, and the second one is for how many seconds. With the
//! word `full` after them all ships have full detail, and not only as many as the rules allow. With
//! the word `rule` the program fails when a tick takes 4 ms or more on average, or when the
//! slowest 1% of the ticks take 7 ms or more. That is the rule for 300 ships on one core of an ARM
//! server.

use std::process::ExitCode;

use vehicle_probes::battle::{run, spread};

/// The ticks have to be faster than this with the word `rule`, in milliseconds.
const MOST_MEAN_MS: f64 = 4.0;
const MOST_SLOW_MS: f64 = 7.0;

fn main() -> ExitCode {
    let number = |nth: usize, default: u32| {
        let given = std::env::args().nth(nth);
        given.map_or(Some(default), |text| text.parse().ok())
    };
    let (Some(ships), Some(seconds)) = (number(1, 300), number(2, 60)) else {
        eprintln!("usage: battle [SHIPS] [SECONDS] [full] [rule]");
        return ExitCode::FAILURE;
    };
    let has_word = |wanted: &str| std::env::args().skip(3).any(|word| word == wanted);
    let is_judged = has_word("rule");
    // The player's own ship is in the battle too.
    let full = i32::try_from(ships).ok().filter(|_| has_word("full"));
    let battle = match run(ships as usize, seconds, full.map(|ships| ships + 1)) {
        Ok(battle) => battle,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "{} ships for {seconds} s, with {:.0} shots and {:.1} missiles in the air. {} times a ship was out of action.",
        battle.ships, battle.shots, battle.missiles, battle.repairs
    );
    println!("milliseconds       mean  middle  slowest 1%");
    for (name, times) in [
        ("whole tick", &battle.ticks),
        ("  the snapshot", &battle.snapshots),
        ("  its hash", &battle.hashes),
        ("copy to save", &battle.copies),
        ("its commit", &battle.commits),
    ] {
        let [mean, middle, slow] = spread(times);
        println!("{name:<16} {mean:>6.2}  {middle:>6.2}  {slow:>6.2}");
    }
    println!("A commit has {:.0} KB.", battle.written / 1_000.0);
    println!("The last tick has the hash {}.", battle.hash);
    let [mean, _, slow] = spread(&battle.ticks);
    if is_judged && !(mean < MOST_MEAN_MS && slow < MOST_SLOW_MS) {
        println!(
            "The check failed: the rule is less than {MOST_MEAN_MS} ms on average and less than {MOST_SLOW_MS} ms for the slowest 1%."
        );
        return ExitCode::FAILURE;
    }
    if is_judged {
        println!("The check is complete: the ticks keep to the rule.");
    }
    ExitCode::SUCCESS
}
