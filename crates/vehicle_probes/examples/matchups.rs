//! Lets groups of AI pilots fight many times and prints how the fights went
//! (`vehicle_probes::matchups`):
//! `cargo run --release -p vehicle_probes --example matchups -- 200 10`
//!
//! The first number is how many fights there are for each matchup, and the second one is
//! how many of them run at the same time. A third argument picks a single matchup of the
//! list by its number, or it says who fights: how many ships, the ship and the pilot of one
//! side and then of the other one, all with commas between them. The word `+cargo` behind the
//! name of the pilot gives the ships something to throw away. The word `all` picks the whole
//! list, and `own` the fights in which the records `duel` of kjk's ships are measured. With
//! a fourth argument the program writes every hit of the fights into this file.
//!
//! The word `simple` at the end lets all ships fight with the simple detail of a large
//! battle. The word `records` prints the records `duel` that follow from the fights. With
//! `from=1000` the first fight has the seed 1000 and not 1.
//!
//! Beside each result the program prints what the quick calculation of fights says. It ends
//! with an error when the two are too far apart in one of the matchups.

use std::fmt::Write;
use std::process::ExitCode;
use std::time::Instant;

use sim::fight_groups::Course;
use sim_world::craft::Cargo;
use vehicle_api::Detail;
use vehicle_probes::matchups::{
    Band, MATCHUPS, Matchup, Summary, catalog, compare, duels, many, measured, quick, shown,
};

const USAGE: &str =
    "usage: matchups [FIGHTS] [THREADS] [MATCHUP] [FILE] [simple] [records] [from=SEED]";

/// Reads `2,SHIP,PILOT,1,SHIP,PILOT`.
fn own_matchup(text: &str) -> Option<Matchup> {
    let mut parts = text.split(',');
    let mut band = || {
        let count = parts.next()?.parse().ok()?;
        let (ship, pilot) = (parts.next()?.to_string(), parts.next()?);
        let (pilot, cargo) = match pilot.strip_suffix("+cargo") {
            Some(pilot) => (pilot, Cargo::Own),
            None => (pilot, Cargo::None),
        };
        Some(Band {
            count,
            ship: ship.leak(),
            pilot: pilot.to_string().leak(),
            cargo,
        })
    };
    Some(Matchup {
        name: text.to_string().leak(),
        sides: [band()?, band()?],
    })
}

/// A row for each fight, for each ship, for each new target and for each hit.
fn rows(courses: &[Course]) -> String {
    let mut text = String::new();
    for (nth, course) in courses.iter().enumerate() {
        let won = course.won.map_or(-1, |side| side as i32);
        let _ = write!(text, "fight,{nth},{won},{}", course.seconds);
        for seconds in course.attacks_s.iter().flatten() {
            let _ = write!(text, ",{seconds}");
        }
        text.push('\n');
        for (side, ships) in course.ships.iter().enumerate() {
            for (at, ship) in ships.iter().enumerate() {
                let _ = writeln!(
                    text,
                    "ship,{nth},{side},{at},{:?},{},{},{},{}",
                    ship.fate,
                    ship.hull,
                    ship.until_s,
                    u8::from(ship.has_dropped),
                    u8::from(ship.has_called)
                );
            }
        }
        for aim in &course.aims {
            let to = aim.to.map_or(-1, |(_, at)| at as i32);
            let _ = writeln!(
                text,
                "aim,{nth},{},{},{},{to}",
                aim.at_ms, aim.from.0, aim.from.1
            );
        }
        for hit in &course.strikes {
            let _ = writeln!(
                text,
                "hit,{nth},{},{},{},{},{},{},{},{}",
                hit.at_ms,
                hit.from.0,
                hit.from.1,
                hit.to.0,
                hit.to.1,
                hit.shield,
                hit.damage,
                hit.attack as u8
            );
        }
    }
    text
}

/// So many fights go through the quick calculation for each matchup.
const QUICK_FIGHTS: u64 = 2_000;

/// How the fights went.
fn line(sum: &Summary) -> String {
    let pair = |[a, b]: [f64; 2]| format!("{a:.2} and {b:.2}");
    format!(
        "won {:.1}% and {:.1}%, {:.0} s, hull left {}, fled {}, surrendered {}, dropped {}",
        sum.won[0] * 100.0,
        sum.won[1] * 100.0,
        sum.seconds,
        pair(sum.hull),
        pair(sum.fled),
        pair(sum.yielded),
        pair(sum.dropped)
    )
}

fn show() -> Result<(), String> {
    let mut words: Vec<String> = std::env::args().collect();
    let has = |flag: &str| words.iter().any(|word| word == flag);
    let (is_simple, wants_records) = (has("simple"), has("records"));
    let detail = match is_simple {
        true => Detail::Simple,
        false => Detail::Full,
    };
    let from = words.iter().find_map(|word| word.strip_prefix("from="));
    let from = from.map_or(Ok(1), |seed| seed.parse().map_err(|_| USAGE))?;
    words.retain(|word| word != "simple" && word != "records" && !word.starts_with("from="));
    let given = |nth: usize| words.get(nth).cloned();
    let number = |nth: usize, default: u64| {
        given(nth).map_or(Ok(default), |text| text.parse().map_err(|_| USAGE))
    };
    let (fights, threads) = (number(1, 100)?, number(2, 8)?);
    let chosen: Vec<Matchup> = match given(3) {
        None => MATCHUPS.to_vec(),
        Some(text) if text == "all" => MATCHUPS.to_vec(),
        Some(text) if text == "own" => measured(),
        Some(text) => match text.parse::<usize>() {
            Ok(nth) => vec![*MATCHUPS.get(nth).ok_or(USAGE)?],
            Err(_) => vec![own_matchup(&text).ok_or(USAGE)?],
        },
    };
    let catalog = catalog()?;
    let mut text = String::new();
    let mut fought = Vec::new();
    let mut is_far = false;
    for matchup in &chosen {
        let before = Instant::now();
        let courses = many(&catalog, matchup, (from, fights), threads, detail)?;
        let sum = Summary::of(&courses);
        let took = before.elapsed().as_secs_f64();
        println!("{}: {}, took {took:.0} s", matchup.name, line(&sum));
        if !wants_records {
            let quick = quick(&catalog, matchup, QUICK_FIGHTS)?;
            println!("    quick calculation: {}", line(&quick));
            let apart = compare(&sum, &quick);
            is_far |= apart.is_err();
            let (Ok(says) | Err(says)) = apart;
            println!("    {says}");
        }
        for (side, aim) in sum.aim.iter().enumerate() {
            println!(
                "    side {side} is back after {:.1} s, and hits:",
                aim.turn_s
            );
            for (word, hits) in aim.named().iter().filter(|(_, hits)| hits.points > 0.0) {
                println!("        {word} = {}", shown(hits));
            }
        }
        if given(4).is_some() {
            text += &rows(&courses);
        }
        if wants_records {
            fought.push((*matchup, courses));
        }
    }
    if wants_records {
        print!("{}", duels(&fought, "kjk.vehicles"));
    }
    if let Some(file) = given(4) {
        std::fs::write(&file, text).map_err(|error| format!("{file}: {error}"))?;
    }
    if is_far {
        return Err("the quick calculation is too far away from the full fights".to_string());
    }
    Ok(())
}

fn main() -> ExitCode {
    vehicle_probes::begin();
    match show() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
