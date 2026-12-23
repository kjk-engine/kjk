//! Commands that change the area: spawn, vehicle, wingman, wing, refit and clearfoes.

use sim::InternId;
use sim::action::{Action, ArenaOrder, Call, CheatOrder, WingOrder};
use sim::cheats::limits;

use super::{Ran, order};
use crate::{Alias, Arg, ArgKind, Facts, Group, Kind, Parsed, Place, Spec};

/// The words for the orders of a squad, in the order of `WingOrder::ALL`.
const ORDERS: [&str; 4] = ["free", "follow", "attack", "hold"];

/// How many vehicles come with one command.
const COUNT: ArgKind = ArgKind::Int {
    min: 1,
    max: limits::VEHICLES_MOST as i64,
};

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
        name: "vehicle",
        aliases: &[],
        args: &[
            Arg::new("NAME", ArgKind::Vehicle),
            Arg::optional("PILOT", ArgKind::Pilot),
            Arg::optional("COUNT", COUNT),
        ],
        help: "Put a vehicle (NAME) in front of you. NAME can also be a set of parts for a vehicle, such as courier_scout. With PILOT, such as regular, an enemy flies it. With COUNT there are so many enemies, and they fly as a squad.",
        example: "vehicle speeder_bike",
        group: Group::World,
        place: Place::Game,
        kind: Kind::Cheat,
        run: vehicle,
    },
    Spec {
        name: "wingman",
        aliases: &[],
        args: &[
            Arg::new("NAME", ArgKind::Vehicle),
            Arg::new("PILOT", ArgKind::Pilot),
            Arg::optional("COUNT", COUNT),
        ],
        help: "Put a vehicle (NAME) with an AI pilot (PILOT) who fights on your side into the area. COUNT is how many of them there are. They follow the ship that you sit in. The wing command gives them orders.",
        example: "wingman courier regular 2",
        group: Group::World,
        place: Place::Game,
        kind: Kind::Cheat,
        run: wingman,
    },
    Spec {
        name: "wing",
        aliases: &[],
        args: &[Arg::new("ORDER", ArgKind::OneOf(&ORDERS))],
        help: "Give an order to the AI pilots who follow your ship. \"free\" lets them attack the enemies that they find. \"follow\" keeps them in the formation. \"attack\" sends them to the target of your missiles, or to the enemy in front of you. \"hold\" makes them stay where they are.",
        example: "wing attack",
        group: Group::World,
        place: Place::Game,
        kind: Kind::Session,
        run: wing,
    },
    Spec {
        name: "refit",
        aliases: &[],
        args: &[Arg::new("PARTS", ArgKind::Vehicle)],
        help: "Give the vehicle that you sit in other parts. PARTS is a set of parts for it, such as courier_scout. The name of the vehicle itself brings its usual parts back.",
        example: "refit courier_scout",
        group: Group::World,
        place: Place::Game,
        kind: Kind::Cheat,
        run: refit,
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
];

fn spawn(parsed: &Parsed, _: &Facts) -> Ran {
    let template = parsed.word(0).unwrap_or("").to_string();
    let said = format!("Spawning {template}.");
    order(Action::Arena(ArenaOrder::Spawn(template)), said)
}

fn vehicle(parsed: &Parsed, _: &Facts) -> Ran {
    call(parsed, false)
}

fn wingman(parsed: &Parsed, _: &Facts) -> Ran {
    call(parsed, true)
}

/// Calls the vehicles that the words of a command name.
fn call(parsed: &Parsed, is_ally: bool) -> Ran {
    let name = parsed.word(0).unwrap_or("");
    let call = Call {
        vehicle: InternId::of(name),
        pilot: parsed.word(1).map(InternId::of),
        // Without a number there is one.
        count: parsed.byte(2).max(1),
        is_ally,
    };
    let said = match call.count {
        1 => format!("Calling {name}."),
        count => format!("Calling {count} times {name}."),
    };
    order(Action::Cheat(CheatOrder::Vehicle(call)), said)
}

fn wing(parsed: &Parsed, _: &Facts) -> Ran {
    let word = parsed.word(0).unwrap_or("");
    let nth = ORDERS.iter().position(|order| *order == word);
    let asked = nth.map_or(WingOrder::Free, |nth| WingOrder::ALL[nth]);
    order(
        Action::OrderWing(asked),
        format!("Your squad gets the order \"{word}\"."),
    )
}

fn refit(parsed: &Parsed, _: &Facts) -> Ran {
    let name = parsed.word(0).unwrap_or("");
    let said = format!("Changing the parts to {name}.");
    order(Action::Cheat(CheatOrder::Refit(InternId::of(name))), said)
}

fn clearfoes(_: &Parsed, _: &Facts) -> Ran {
    order(
        Action::Arena(ArenaOrder::Clear),
        "Cleared all non-party creatures.",
    )
}
