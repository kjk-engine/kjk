//! Lets ships go from one universe of a server to another while the processes of the server
//! stop again and again: `cargo run --release -p vehicle_probes --example handoffs -- 10000`
//!
//! The number says how many ships have to arrive. With the word `database` behind it the
//! universes are written into a database, and otherwise each into a file.

use std::process::ExitCode;

fn main() -> ExitCode {
    vehicle_probes::begin();
    let wanted = std::env::args().nth(1).and_then(|many| many.parse().ok());
    let has_books = std::env::args()
        .nth(2)
        .is_some_and(|word| word == "database");
    let started = std::time::Instant::now();
    let result = vehicle_probes::handoffs::at_random(wanted.unwrap_or(10_000), has_books);
    println!("{result:?} in {:.0} s", started.elapsed().as_secs_f32());
    match result {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
