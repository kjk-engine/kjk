//! Measures the ticks of a large battle between AI pilots (`vehicle_probes::battle`):
//! `cargo run --release -p vehicle_probes --example battle -- 300 60`
//!
//! The first number is how many ships fight, and the second one is for how many seconds.

use std::process::ExitCode;

use vehicle_probes::battle::{run, spread};

fn main() -> ExitCode {
    let number = |nth: usize, default: u32| {
        let given = std::env::args().nth(nth);
        given.map_or(Some(default), |text| text.parse().ok())
    };
    let (Some(ships), Some(seconds)) = (number(1, 300), number(2, 60)) else {
        eprintln!("usage: battle [SHIPS] [SECONDS]");
        return ExitCode::FAILURE;
    };
    let battle = match run(ships as usize, seconds) {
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
    ExitCode::SUCCESS
}
