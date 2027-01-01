//! The results as tables.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::checks::{Check, Found};
use crate::run::Record;

/// What a game is called in the report.
fn game(key: &str) -> &str {
    match key {
        "k1" => "KOTOR 1",
        "tsl" => "KOTOR 2",
        "ja" => "Jedi Academy",
        other => other,
    }
}

/// How a clip did as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Every value keeps its limit.
    Passes,
    /// Every value past a limit has a cause in the clip itself.
    Listed,
    Open,
}

pub fn state(record: &Record) -> State {
    if record.found.iter().all(Found::passes) {
        State::Passes
    } else if record.found.iter().all(|f| f.passes() || f.listed()) {
        State::Listed
    } else {
        State::Open
    }
}

/// How many clips pass, how many are on the list with a cause, and how many
/// are open.
fn states<'a>(records: impl Iterator<Item = &'a Record>) -> [usize; 3] {
    let mut count = [0; 3];
    for record in records {
        count[state(record) as usize] += 1;
    }
    count
}

/// The worst value of one check, bold with the number of clips past the
/// limit. A second number says how many of them have no cause in the clip.
fn cell<'a>(records: impl Iterator<Item = &'a Record>, check: Check) -> Option<String> {
    let found: Vec<&Found> = records
        .filter_map(|r| r.found.iter().find(|f| f.check == check))
        .collect();
    let worst = check.told(found.iter().map(|f| f.value.max(0.0)).reduce(f32::max)?);
    let past = found.iter().filter(|f| !f.passes()).count();
    let open = found.iter().filter(|f| !f.passes() && !f.listed()).count();
    Some(if past == 0 {
        worst
    } else {
        format!("**{worst}** ({past}, open {open})")
    })
}

/// One row for each game, group and body: how many clips pass, and the
/// worst value of each check with the number of clips past its limit.
pub fn groups(records: &[Record]) -> String {
    let mut rows: BTreeMap<(String, String, String), Vec<&Record>> = BTreeMap::new();
    for record in records {
        rows.entry((
            record.game.clone(),
            record.group.clone(),
            record.body.clone(),
        ))
        .or_default()
        .push(record);
    }
    let mut text = String::from("| Game | Group | Body | Clips | Pass | Listed | Open |");
    for check in Check::ALL {
        let _ = write!(text, " {} |", check.title());
    }
    text.push_str("\n|---|---|---|---|---|---|---|");
    text.push_str(&"---|".repeat(Check::ALL.len()));
    text.push('\n');
    for ((key, group, body), records) in rows {
        let [pass, listed, open] = states(records.iter().copied());
        let _ = write!(
            text,
            "| {} | {group} | {body} | {} | {pass} | {listed} | {open} |",
            game(&key),
            records.len()
        );
        for check in Check::ALL {
            let _ = write!(
                text,
                " {} |",
                cell(records.iter().copied(), check).unwrap_or(String::new())
            );
        }
        text.push('\n');
    }
    text
}

/// For each check: how many clips are past its limit, and the middle and
/// the worst of the values.
pub fn checks(records: &[Record]) -> String {
    let mut text = String::from(
        "| Check | Limit | Clips measured | Past the limit | Without a cause in the clip | Middle value | Worst value | Worst clip |\n|---|---|---|---|---|---|---|---|\n",
    );
    for check in Check::ALL {
        let mut found: Vec<(&Record, &Found)> = (records.iter())
            .filter_map(|r| Some((r, r.found.iter().find(|f| f.check == check)?)))
            .collect();
        found.sort_by(|a, b| a.1.value.total_cmp(&b.1.value));
        let Some((record, worst)) = found.last() else {
            continue;
        };
        let past = found.iter().filter(|f| !f.1.passes());
        let _ = writeln!(
            text,
            "| {} | {} | {} | {} | {} | {} | {} | {} {} on the {} |",
            check.title(),
            check.told(check.limit()),
            found.len(),
            past.clone().count(),
            past.filter(|f| !f.1.listed()).count(),
            check.told(found[found.len() / 2].1.value.max(0.0)),
            check.told(worst.value),
            game(&record.game),
            record.clip,
            record.body,
        );
    }
    let [pass, listed, open] = states(records.iter());
    let _ = writeln!(
        text,
        "\n{pass} clips pass, {listed} are on the list with a cause, and {open} are open."
    );
    text
}

/// Every value past its limit that has a cause in the clip: the model and the
/// clip, the value, and the reason. Clips of several scenes share a name.
pub fn exceptions(records: &[Record]) -> String {
    let mut text = String::from(
        "| Game | Clip | Body | Check | Value | Reason |\n|---|---|---|---|---|---|\n",
    );
    for record in records {
        for found in record.found.iter().filter(|f| f.listed()) {
            let _ = writeln!(
                text,
                "| {} | {}/{} | {} | {} | {} | {} |",
                game(&record.game),
                record.source,
                record.clip,
                record.body,
                found.check.title(),
                found.check.told(found.value),
                found.why.as_deref().unwrap_or(""),
            );
        }
    }
    text
}

/// The worst clips of one check, one line each. `open` leaves out the ones
/// whose cause is in the clip.
pub fn worst(records: &[Record], check: Check, most: usize, open: bool) -> String {
    let mut found: Vec<_> = records
        .iter()
        .filter_map(|r| Some((r, r.found.iter().find(|f| f.check == check)?)))
        .collect();
    found.retain(|(_, f)| !open || !f.listed());
    let value = |f: &Found| if open { f.open } else { f.value };
    found.sort_by(|a, b| value(b.1).total_cmp(&value(a.1)));
    let mut text = String::new();
    for (record, found) in found.into_iter().take(most) {
        let _ = writeln!(
            text,
            "{:>9} (was {:>9}) {} {} {} [{} {}] at {:.3} s of {:.2} {}{}",
            check.told(found.value),
            found.original.map_or_else(|| "-".into(), |v| check.told(v)),
            record.game,
            record.body,
            record.clip,
            record.group,
            record.held,
            found.at,
            record.length,
            found.what,
            found.why.as_ref().map_or(String::new(), |why| format!(
                " ({why}, open {})",
                check.told(found.open.max(0.0))
            )),
        );
    }
    text
}

/// The table of docs/BODY-MOTION-PLAN.md: every clip group of every game on
/// both bodies, before any change and now. `now` may be empty.
pub fn plan(before: &[Record], now: &[Record]) -> String {
    let pick = |records: &[Record]| {
        let mut rows: BTreeMap<(String, String), Vec<Record>> = BTreeMap::new();
        for record in records {
            rows.entry((record.game.clone(), record.group.clone()))
                .or_default()
                .push(record.clone());
        }
        rows
    };
    let cell = |records: &[Record], checks: &[Check]| -> String {
        let parts: Vec<String> = checks
            .iter()
            .filter_map(|&check| cell(records.iter(), check))
            .collect();
        parts.join(", ")
    };
    let columns: [(&str, &[Check]); 14] = [
        ("Foot slides", &[Check::FootSlide]),
        (
            "Sole over, under the floor",
            &[Check::FootHigh, Check::FootLow],
        ),
        ("Body under, over the floor", &[Check::Sunk, Check::Floats]),
        (
            "Palm, finger off the grip",
            &[Check::Palm, Check::FingerGap],
        ),
        (
            "Fingertips off the grip, palm turned away",
            &[Check::TipGap, Check::Away],
        ),
        ("Finger in the grip", &[Check::FingerIn]),
        (
            "Second hand off, in the weapon",
            &[Check::SecondHand, Check::SecondIn],
        ),
        (
            "Arm, blade, hilt or gun in the body",
            &[Check::ArmIn, Check::BladeIn, Check::WeaponIn],
        ),
        ("Hands in each other", &[Check::Crossed]),
        ("Wrist bent", &[Check::Bent]),
        ("Joint jumps, loop jumps", &[Check::Jump, Check::Seam]),
        ("Arm twitches", &[Check::Twitch]),
        ("Limb collapses", &[Check::Collapse]),
        (
            "Skin through clothes, clothes off the skin",
            &[Check::Bare, Check::Loose],
        ),
    ];
    let (before, now) = (pick(before), pick(now));
    let mut text =
        String::from("| Game | Clip group | When | Clips on both bodies | Pass | Listed | Open |");
    for (title, _) in columns {
        let _ = write!(text, " {title} |");
    }
    text.push_str("\n|---|---|---|---|---|---|---|");
    text.push_str(&"---|".repeat(columns.len()));
    text.push('\n');
    for (key, was) in &before {
        for (when, records) in [("before", Some(was)), ("now", now.get(key))] {
            let Some(records) = records else {
                continue;
            };
            let [pass, listed, open] = states(records.iter());
            let _ = write!(
                text,
                "| {} | {} | {when} | {} | {pass} | {listed} | {open} |",
                game(&key.0),
                key.1.replace('_', " "),
                records.len(),
            );
            for (_, checks) in columns {
                let _ = write!(text, " {} |", cell(records, checks));
            }
            text.push('\n');
        }
    }
    text
}
