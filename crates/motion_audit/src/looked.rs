//! Values past a limit that were looked at in pictures.
//!
//! `facts` finds most causes by itself. What it cannot tell is written by hand
//! in `looked.tsv`, after someone looked at that moment from the front, the
//! side and the back. Each line has the games, the clip, the body, the check,
//! the largest value that was looked at and the reason. A larger value counts
//! as open again. The clip may be written as `model/clip`, because many models
//! of the cutscenes use the same clip names.

use crate::checks::{Check, Found};
use crate::run::Record;

const TABLE: &str = include_str!("looked.tsv");
/// How much larger than the value that was looked at a value may be, as a
/// share of it: a new build moves it by about as much.
const ROOM: f32 = 0.08;

struct Line<'a> {
    games: Vec<&'a str>,
    clip: &'a str,
    body: &'a str,
    check: Check,
    most: f32,
    why: &'a str,
}

fn lines() -> Result<Vec<Line<'static>>, String> {
    (TABLE.lines().enumerate())
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
        .map(|(number, line)| {
            let wrong = |what: &str| format!("looked.tsv, line {}: {what}", number + 1);
            let fields: Vec<&str> = line.split('\t').collect();
            let [games, clip, body, check, most, why] = fields[..] else {
                return Err(wrong("not six fields"));
            };
            Ok(Line {
                games: games.split(',').collect(),
                clip,
                body,
                check: serde_json::from_value(check.into()).map_err(|e| wrong(&e.to_string()))?,
                most: most.parse().map_err(|_| wrong("no value"))?,
                why,
            })
        })
        .collect()
}

/// Gives the values in the table their reason.
pub fn mark(records: &mut [Record]) -> Result<(), String> {
    let lines = lines()?;
    for record in records {
        let name = record.clip.to_ascii_lowercase();
        let about: Vec<&Line> = lines
            .iter()
            .filter(|l| {
                let (model, clip) = l.clip.split_once('/').unwrap_or(("", l.clip));
                let there = model.is_empty() || model.eq_ignore_ascii_case(&record.source);
                there && clip.eq_ignore_ascii_case(&name) && l.body == record.body
            })
            .filter(|l| l.games.contains(&record.game.as_str()))
            .collect();
        for line in about {
            let seen = |f: &&mut Found| {
                let open = f.open > f.check.limit();
                f.check == line.check && open && f.open <= line.most * (1.0 + ROOM)
            };
            if let Some(found) = record.found.iter_mut().find(seen) {
                found.why = Some(
                    match found.why.take().filter(|_| found.value > found.open) {
                        Some(why) => {
                            format!("{why}; elsewhere, looked at in pictures: {}", line.why)
                        }
                        None => format!("looked at in pictures: {}", line.why),
                    },
                );
                found.open = 0.0;
            }
        }
    }
    Ok(())
}
