//! Commands that change the area: spawn and clearfoes.

use sim::action::{Action, ArenaOrder};

use super::{Ran, order};
use crate::{Alias, Arg, ArgKind, Effect, Facts, Group, Kind, Parsed, Place, Refusal, Spec};

pub static SPECS: &[Spec] = &[
    Spec {
        name: "spawn",
        aliases: &[Alias::plain("arena spawn")],
        args: &[Arg::new("TEMPLATE", ArgKind::Creature)],
        help: "Spawn a hostile creature (TEMPLATE) in front of you.",
        example: "spawn g_sithtroop01",
        group: Group::World,
        place: Place::Game,
        kind: Kind::Cheat,
        run: spawn,
    },
    Spec {
        name: "clearfoes",
        aliases: &[Alias::plain("arena clear")],
        args: &[],
        help: "Remove all non-party creatures from the map.",
        example: "clearfoes",
        group: Group::World,
        place: Place::Arena,
        kind: Kind::Cheat,
        run: clearfoes,
    },
    Spec {
        name: "shake",
        aliases: &[],
        args: &[
            Arg::optional("STRENGTH", ArgKind::Word),
            Arg::optional("REACH", ArgKind::Word),
            Arg::optional("SECONDS", ArgKind::Word),
            Arg::optional("X", ArgKind::Word),
            Arg::optional("Y", ArgKind::Word),
            Arg::optional("Z", ArgKind::Word),
        ],
        help: "Shake the ground where you stand, or at X Y Z. STRENGTH 1 is the step of an animal of 50 tonnes. REACH is in metres.",
        example: "shake 1.5 70 2.5",
        group: Group::World,
        place: Place::Game,
        kind: Kind::Local,
        run: shake,
    },
];

fn spawn(parsed: &Parsed, _: &Facts) -> Ran {
    let template = parsed.word(0).unwrap_or("").to_string();
    let said = format!("Spawning {template}.");
    order(Action::Arena(ArenaOrder::Spawn(template)), said)
}

fn shake(parsed: &Parsed, facts: &Facts) -> Ran {
    let number = |at: usize| match parsed.word(at) {
        None => Ok(None),
        Some(word) => (word.parse::<f32>().ok())
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(|| Refusal(format!("\"{word}\" is not a number."))),
    };
    let at = match (number(3)?, number(4)?, number(5)?) {
        (Some(x), Some(y), Some(z)) => [x, y, z],
        (None, ..) => {
            (facts.position).ok_or_else(|| Refusal::new("No player character in this area."))?
        }
        _ => return Err(Refusal::new("A place needs X, Y and Z.")),
    };
    let [strength, reach_m, lasts_s] =
        [(0, 1.0), (1, 35.0), (2, 0.3)].map(|(at, usual)| number(at).map(|n| n.unwrap_or(usual)));
    let (strength, reach_m, lasts_s) = (strength?, reach_m?, lasts_s?);
    if strength <= 0.0 || reach_m <= 0.0 || lasts_s < 0.0 {
        return Err(Refusal::new(
            "STRENGTH and REACH must be above 0, and SECONDS must not be below 0.",
        ));
    }
    let said = format!("The ground shakes: strength {strength}, {reach_m} m, {lasts_s} s.");
    Ok(vec![
        Effect::Shake {
            at,
            strength,
            reach_m,
            lasts_s,
        },
        Effect::Print(said),
    ])
}

fn clearfoes(_: &Parsed, _: &Facts) -> Ran {
    order(
        Action::Arena(ArenaOrder::Clear),
        "Cleared all non-party creatures.",
    )
}
