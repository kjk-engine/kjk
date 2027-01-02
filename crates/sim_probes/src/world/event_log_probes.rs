//! The checks of the lines of an event log (`kjk sim probes --only "event log"`,
//! `sim::event_log`). A mod chooses its topics, so each kind of line has to be right for any text.

use serde_json::Value;
use sim::CellId;
use sim::event_log::{LogActor, LogEntry, LogPayload, count_json, count_line};
use sim::probe::Checks;
use sim_core::UniverseId;

/// A topic with a quotation mark, a backslash, a line break and a code for the terminal.
const TOPIC: &str = "my_mod.\"a\\b\"\n10.000 s  tick 1250\u{1b}[31m";

fn entry() -> LogEntry {
    let actor = LogActor {
        id: UniverseId(5),
        name: TOPIC.to_string(),
    };
    LogEntry {
        tick: 1250,
        time_ms: 10_000,
        cell: CellId::ROOT,
        topic: TOPIC.to_string(),
        sender: "my_mod".to_string(),
        actors: [Some(actor), None],
        payload: LogPayload::Text(TOPIC.to_string()),
    }
}

/// A program can read each line of JSON, and it finds the same texts in it.
fn json() -> Result<String, String> {
    let read = |line: &str| {
        let value = serde_json::from_str::<Value>(line);
        value.map_err(|why| format!("{line} is not JSON: {why}"))
    };
    let count = read(&count_json(TOPIC, 3))?;
    if count["topic"] != TOPIC || count["count"] != 3 {
        return Err(format!("the line with the count says {count}"));
    }
    let event = read(&entry().json())?;
    let texts = [&event["topic"], &event["actors"][0]["name"], &event["text"]];
    match texts.iter().all(|text| **text == TOPIC) {
        true => Ok("The count and the event are JSON with the right topic".to_string()),
        false => Err(format!("the event says {event}")),
    }
}

/// A topic cannot make a second line in the list, and it cannot change the colours of a terminal.
fn list() -> Result<String, String> {
    for line in [entry().to_string(), count_line(TOPIC, 3)] {
        if line.chars().any(char::is_control) {
            return Err(format!("{line:?} has a control character"));
        }
        if !line.contains("my_mod.\"a\\b\"\\n10.000 s") {
            return Err(format!("{line:?} does not have the topic"));
        }
    }
    Ok("The count and the event are one line each".to_string())
}

pub fn probes() -> Checks {
    vec![("lines of JSON", json()), ("lines of the list", list())]
}
