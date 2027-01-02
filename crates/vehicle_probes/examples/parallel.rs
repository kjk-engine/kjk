//! Steps 2, 4, 8, 16, 32 and 64 cells with a battle in each one after the other and side by side
//! (`vehicle_probes::parallel`):
//! `cargo run --release -p vehicle_probes --example parallel -- 100000 40`
//!
//! The first number is how many ticks each of the six universes does, and the second one is how
//! many ships fight in each cell. It does 2,000 ticks with 40 ships when they are left out. The
//! check passes when both ways end with the same hashes and 8 cells are at least 3 times faster
//! side by side. A computer with fewer than 8 processors checks only the hashes.

use std::process::ExitCode;

use vehicle_probes::parallel::{JUDGED_CELLS, JUDGED_PROCESSORS, LEAST_GAIN, compare};

fn main() -> ExitCode {
    vehicle_probes::begin();
    let number = |nth: usize, default: u64| {
        let given = std::env::args().nth(nth);
        given.map_or(Some(default), |text| text.parse().ok())
    };
    let (Some(ticks), Some(ships)) = (number(1, 2_000), number(2, 40)) else {
        eprintln!("usage: parallel [TICKS] [SHIPS]");
        return ExitCode::FAILURE;
    };
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    let mut gain = 0.0;
    println!("{ticks} ticks with {ships} ships in each cell, on {processors} processors");
    println!("cells   one by one   side by side   times as fast");
    for cells in [2, 4, 8, 16, 32, 64] {
        let times = match compare(cells, ships as usize, ticks) {
            Ok(times) => times,
            Err(why) => {
                println!("The check failed: {why}.");
                return ExitCode::FAILURE;
            }
        };
        if cells == JUDGED_CELLS {
            gain = times.gain();
        }
        println!(
            "{cells:>5}   {:>7.2} ms   {:>9.2} ms   {:>13.2}",
            times.one_by_one,
            times.side_by_side,
            times.gain()
        );
    }
    println!("The hashes are the same in both ways.");
    if processors < JUDGED_PROCESSORS {
        println!(
            "The check is complete. The speed was not judged, because that needs {JUDGED_PROCESSORS} processors."
        );
        return ExitCode::SUCCESS;
    }
    if gain < LEAST_GAIN {
        println!(
            "The check failed: {JUDGED_CELLS} cells are {gain:.2} times as fast side by side, not {LEAST_GAIN:.0} times."
        );
        return ExitCode::FAILURE;
    }
    println!(
        "The check is complete: {JUDGED_CELLS} cells are {gain:.2} times as fast side by side."
    );
    ExitCode::SUCCESS
}
