//! Measures the ticks of a large battle between AI pilots (`vehicle_probes::battle`):
//! `cargo run --release -p vehicle_probes --example battle -- 300 60`
//!
//! The first number is how many ships fight, and the second one is for how many seconds. With the
//! word `few` after them only 64 of the ships have full detail, and not as many as the rules allow.
//! With the word `cells` the cells of open space meet and part, as in a game with star systems. The
//! universe then looks once a second which of the ships are near each other. The line `a tick each
//! second` has the ticks with this work. With the word `wide` the ships fight along a line of 174 km.
//! With the word `rule` the program fails when a tick takes 4 ms or more on average, or when the
//! slowest 1% of the ticks take 7 ms or more. That is the rule for 300 ships on one core of an ARM
//! server.

use std::process::ExitCode;

use vehicle_probes::battle::{Setup, run, spread};

/// The ticks have to be faster than this with the word `rule`, in milliseconds.
const MOST_MEAN_MS: f64 = 4.0;
const MOST_SLOW_MS: f64 = 7.0;
/// So many ships have full detail with the word `few`.
const FEW: i32 = 64;

fn main() -> ExitCode {
    vehicle_probes::begin();
    let number = |nth: usize, default: u32| {
        let given = std::env::args().nth(nth);
        given.map_or(Some(default), |text| text.parse().ok())
    };
    let (Some(ships), Some(seconds)) = (number(1, 300), number(2, 60)) else {
        eprintln!("usage: battle [SHIPS] [SECONDS] [few] [cells] [wide] [rule]");
        return ExitCode::FAILURE;
    };
    let has_word = |wanted: &str| std::env::args().skip(3).any(|word| word == wanted);
    let is_judged = has_word("rule");
    let setup = Setup {
        ships: ships as usize,
        seconds,
        detailed: has_word("few").then_some(FEW),
        has_cells: has_word("cells"),
        is_wide: has_word("wide"),
    };
    let battle = match run(setup) {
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
    println!("milliseconds         mean  middle  slowest 1%");
    for (name, times) in [
        ("whole tick", &battle.ticks),
        ("a tick each second", &battle.seconds),
        ("  the snapshot", &battle.snapshots),
        ("  its hash", &battle.hashes),
        ("copy to save", &battle.copies),
        ("its commit", &battle.commits),
    ] {
        let [mean, middle, slow] = spread(times);
        println!("{name:<18} {mean:>6.2}  {middle:>6.2}  {slow:>6.2}");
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
