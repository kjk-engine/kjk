//! Measures a game whose players are all alone and as far apart as they can be
//! (`vehicle_probes::alone`):
//! `cargo run --release -p vehicle_probes --example alone -- 10`
//!
//! The first number is for how many seconds each game is measured. The program tries 8, 16, 32
//! and 64 players, or as many as the second number says. Each player stands in the room of a ship
//! that is alone in open space. In the second part the campaign has as many variables and items as
//! that of a long game, and somebody gets credits in every second tick. In the third part, an area
//! with 20 people runs for each player too. A tick has to take less than 8 milliseconds, because
//! the next one begins then.

use std::process::ExitCode;

use vehicle_probes::alone::{Campaign, Setup, measure};

fn main() -> ExitCode {
    vehicle_probes::begin();
    let given = |nth: usize| std::env::args().nth(nth).map(|text| text.parse::<u8>());
    let (Ok(seconds), Ok(players)) = (given(1).transpose(), given(2).transpose()) else {
        eprintln!("usage: alone [SECONDS] [PLAYERS]");
        return ExitCode::FAILURE;
    };
    let seconds = u64::from(seconds.unwrap_or(10));
    let games = players.map_or(vec![8, 16, 32, 64], |players| vec![players]);
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    println!("{seconds} s for each game, on {processors} processors. Milliseconds:");
    println!("players  areas  campaign  threads  cells   tick  middle  slowest 1%   interest");
    for (areas, people, campaign) in [
        (0, 0, Campaign::NEW),
        (0, 0, Campaign::LONG),
        (1, 20, Campaign::NEW),
    ] {
        let kind = if campaign.items > 0 { "long" } else { "new" };
        for &players in &games {
            for threads in [Some(1), None] {
                let setup = Setup {
                    players,
                    seconds,
                    areas,
                    people,
                    campaign,
                    threads,
                };
                let measured = match measure(setup) {
                    Ok(measured) => measured,
                    Err(why) => {
                        eprintln!("{players} players: {why}");
                        return ExitCode::FAILURE;
                    }
                };
                let [mean, middle, slow] = measured.ticks;
                println!(
                    "{:>3}/{:<3} {:>6} {kind:>9} {:>8} {:>6} {mean:>6.2} {middle:>7.2} {slow:>11.2} {:>10.2}",
                    measured.standing,
                    players,
                    areas,
                    threads.map_or("usual".to_string(), |threads| threads.to_string()),
                    measured.cells,
                    measured.interest[0],
                );
            }
        }
    }
    ExitCode::SUCCESS
}
