//! Lets groups of AI pilots fight many times and prints how the fights went
//! (`vehicle_probes::matchups`):
//! `cargo run --release -p vehicle_probes --example matchups -- 200 10`
//!
//! The first number is how many fights there are for each matchup, and the second one is
//! how many of them run at the same time. A third argument picks a single matchup of the
//! list by its number, or it says who fights: how many ships, the ship and the pilot of one
//! side and then of the other one, all with commas between them. With a fourth argument
//! the program writes every hit of the fights into this file.

use std::fmt::Write;
use std::process::ExitCode;
use std::time::Instant;

use sim::fight_groups::Course;
use vehicle_probes::matchups::{Band, MATCHUPS, Matchup, Summary, catalog, many};

const USAGE: &str = "usage: matchups [FIGHTS] [THREADS] [MATCHUP] [FILE]";

/// Reads `2,SHIP,PILOT,1,SHIP,PILOT`.
fn own_matchup(text: &str) -> Option<Matchup> {
    let mut parts = text.split(',');
    let mut band = || {
        Some(Band {
            count: parts.next()?.parse().ok()?,
            ship: parts.next()?.to_string().leak(),
            pilot: parts.next()?.to_string().leak(),
        })
    };
    Some(Matchup {
        name: text.to_string().leak(),
        sides: [band()?, band()?],
    })
}

/// A row for each fight, for each ship and for each hit.
fn rows(courses: &[Course]) -> String {
    let mut text = String::new();
    for (nth, course) in courses.iter().enumerate() {
        let won = course.won.map_or(-1, |side| side as i32);
        let [a, b] = course.attacks_s;
        let _ = writeln!(
            text,
            "fight,{nth},{won},{},{},{},{},{}",
            course.seconds, a[0], a[1], b[0], b[1]
        );
        for (side, ships) in course.ships.iter().enumerate() {
            for (at, ship) in ships.iter().enumerate() {
                let _ = writeln!(
                    text,
                    "ship,{nth},{side},{at},{:?},{},{}",
                    ship.fate, ship.hull, ship.until_s
                );
            }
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
                u8::from(hit.is_hunted)
            );
        }
    }
    text
}

fn show() -> Result<(), String> {
    let given = |nth: usize| std::env::args().nth(nth);
    let number = |nth: usize, default: u64| {
        given(nth).map_or(Ok(default), |text| text.parse().map_err(|_| USAGE))
    };
    let (fights, threads) = (number(1, 100)?, number(2, 8)?);
    let chosen: Vec<Matchup> = match given(3) {
        None => MATCHUPS.to_vec(),
        Some(text) => match text.parse::<usize>() {
            Ok(nth) => vec![*MATCHUPS.get(nth).ok_or(USAGE)?],
            Err(_) => vec![own_matchup(&text).ok_or(USAGE)?],
        },
    };
    let catalog = catalog()?;
    let mut text = String::new();
    for matchup in &chosen {
        let before = Instant::now();
        let courses = many(&catalog, matchup, (1, fights), threads)?;
        let sum = Summary::of(&courses);
        println!(
            "{}: won {:.1}% and {:.1}%, {:.0} s, hull left {:.2} and {:.2}, fled {:.2} and {:.2}, surrendered {:.2} and {:.2}, took {:.0} s",
            matchup.name,
            sum.won[0] * 100.0,
            sum.won[1] * 100.0,
            sum.seconds,
            sum.hull[0],
            sum.hull[1],
            sum.fled[0],
            sum.fled[1],
            sum.yielded[0],
            sum.yielded[1],
            before.elapsed().as_secs_f64()
        );
        println!(
            "    points per second of an attack: {:.1} and {:.1} by who is free, {:.1} and {:.1} by who is attacked",
            sum.per_s[0][0], sum.per_s[1][0], sum.per_s[0][1], sum.per_s[1][1],
        );
        text += &rows(&courses);
    }
    if let Some(file) = given(4) {
        std::fs::write(&file, text).map_err(|error| format!("{file}: {error}"))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match show() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
