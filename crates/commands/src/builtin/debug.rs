//! Developer diagnostic overlay commands (`rtwp debug [on|off]`).

use super::Ran;
use crate::{Arg, ArgKind, Effect, Facts, Group, Kind, Parsed, Place, Refusal, Spec};

pub static SPECS: &[Spec] = &[Spec {
    name: "rtwp",
    aliases: &[],
    args: &[
        Arg::optional("SUB", ArgKind::Word),
        Arg::optional("STATE", ArgKind::Word),
    ],
    help: "Toggle or configure the Classic KOTOR RTwP diagnostic overlay (`rtwp debug [on|off]`).",
    example: "rtwp debug on",
    group: Group::Script,
    place: Place::Anywhere,
    kind: Kind::Session,
    run: rtwp,
}];

fn rtwp(parsed: &Parsed, _: &Facts) -> Ran {
    let sub = parsed.word(0).map(str::to_ascii_lowercase);
    let state = parsed.word(1).map(str::to_ascii_lowercase);
    match (sub.as_deref(), state.as_deref()) {
        (None, _) => Ok(vec![Effect::Ui(vec![
            "debug".into(),
            "rtwp".into(),
            "print".into(),
        ])]),
        (Some("debug"), None) => Ok(vec![Effect::Ui(vec![
            "debug".into(),
            "rtwp".into(),
            "toggle".into(),
        ])]),
        (Some("debug"), Some("on" | "1" | "true")) => Ok(vec![Effect::Ui(vec![
            "debug".into(),
            "rtwp".into(),
            "on".into(),
        ])]),
        (Some("debug"), Some("off" | "0" | "false")) => Ok(vec![Effect::Ui(vec![
            "debug".into(),
            "rtwp".into(),
            "off".into(),
        ])]),
        _ => Err(Refusal::new("Usage: rtwp [debug [on|off]]")),
    }
}
