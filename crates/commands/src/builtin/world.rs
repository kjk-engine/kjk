//! Commands that change the area: spawn, vehicle, wingman, wing, helm, voyage, skiptime, challenge, refit
//! and clearfoes.

use sim::InternId;
use sim::action::{
    Action, ArenaOrder, Call, CheatOrder, Goal, HelmOrder, HelmSide, TravelOrder, WingOrder,
};
use sim::cheats::limits;

use super::{Ran, order};
use crate::{Alias, Arg, ArgKind, Effect, Facts, Group, Kind, Parsed, Place, Refusal, Spec};

/// The words for the orders of a squad, in the order of `WingOrder::ALL`.
const ORDERS: [&str; 4] = ["free", "follow", "attack", "hold"];

/// The words for the orders of a helm. The last four are in the order of `HelmSide::ALL`.
const HELM: [&str; 6] = ["off", "course", "front", "left", "right", "rear"];

/// The words for the ways in which a ship travels.
const TRAVEL: [&str; 5] = ["stop", "cruise", "jump", "land", "launch"];

const CHALLENGE: [&str; 3] = ["accept", "refuse", "giveup"];

/// How fast a ship flies by order when the player does not say it, in percent.
const HELM_SPEED: u8 = 50;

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
        name: "helm",
        aliases: &[],
        args: &[
            Arg::new("ORDER", ArgKind::OneOf(&HELM)),
            Arg::optional("PERCENT", ArgKind::Int { min: 0, max: 100 }),
            Arg::optional(
                "METRES",
                ArgKind::Int {
                    min: 0,
                    max: u16::MAX as i64,
                },
            ),
        ],
        help: "Let the ship that you sit in fly by itself. \"course\" turns it to where you look, and it flies on. \"front\", \"left\", \"right\" and \"rear\" keep that side of the ship to the target of your missiles, or to the ship in front of you. METRES is how far away your ship stays from it. With 0 it stays as far away as it is now. PERCENT is how much of its top speed it uses, and without it that is 50. \"off\" ends the order, and so does steering by hand.",
        example: "helm left 50 3000",
        group: Group::World,
        place: Place::Game,
        kind: Kind::Session,
        run: helm,
    },
    Spec {
        name: "voyage",
        aliases: &[],
        args: &[
            Arg::new("ORDER", ArgKind::OneOf(&TRAVEL)),
            Arg::optional("PLACE", ArgKind::SpacePlace),
        ],
        help: "Let the ship that you sit in travel through the galaxy. \"cruise\" is a fast flight through the star system. With PLACE, such as dantooine, the ship flies there by itself. Without it the ship flies to where its nose points. \"jump\" brings the ship to a PLACE in another star system. PLACE can also be the star system itself. \"land\" brings the ship down to a PLACE where ships can land, such as dantooine_courtyard. With the name of a planet or a station it lands at the first such place there. The ship has to be close to the planet or to the station that has the place. \"launch\" brings a ship that stands in such a place back into space. \"stop\" ends the flight, or the charge before it. A jump cannot be stopped.",
        example: "voyage jump tatooine",
        group: Group::World,
        place: Place::Game,
        kind: Kind::Session,
        run: travel,
    },
    Spec {
        name: "skiptime",
        aliases: &[],
        args: &[Arg::new(
            "MINUTES",
            ArgKind::Int {
                min: 1,
                max: sim::MOST_SKIP_S as i64 / 60,
            },
        )],
        help: "Move the clock of the campaign forward by MINUTES. Characters, fights and conversations do not change. Mods hear of it, for example an economy whose prices go on. In co-op the host has to enter this command too. When players are in several areas, somebody in each of these areas has to enter it. All of them have a minute for it. The clock then moves by the shortest time that somebody asked for. Some projects do not allow it.",
        example: "skiptime 480",
        group: Group::World,
        place: Place::Game,
        kind: Kind::Session,
        run: skip_time,
    },
    Spec {
        name: "challenge",
        aliases: &[],
        args: &[Arg::new("ANSWER", ArgKind::OneOf(&CHALLENGE))],
        help: "Answer a duel or a war that somebody asks you to join. \"accept\" accepts the oldest one that waits for your answer, and \"refuse\" refuses it. \"giveup\" gives up every duel and every war that you are in.",
        example: "challenge accept",
        group: Group::World,
        place: Place::Game,
        kind: Kind::Session,
        run: challenge,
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

fn helm(parsed: &Parsed, _: &Facts) -> Ran {
    let word = parsed.word(0).unwrap_or("");
    let nth = HELM.iter().position(|order| *order == word).unwrap_or(0);
    let percent = parsed.get(1).map_or(HELM_SPEED, |_| parsed.byte(1));
    let speed = (u16::from(percent) * 255 / 100) as u8;
    let asked = match nth {
        0 => HelmOrder::End,
        1 => HelmOrder::Course { speed },
        side => HelmOrder::Keep {
            to: None,
            side: HelmSide::ALL[side - 2],
            far_m: parsed.int(2) as u16,
            speed,
        },
    };
    order(
        Action::OrderHelm(asked),
        format!("Your ship gets the order \"{word}\"."),
    )
}

fn travel(parsed: &Parsed, _: &Facts) -> Ran {
    let word = parsed.word(0).unwrap_or("");
    let place = parsed.word(1);
    let to = place.map(InternId::of);
    let (asked, said) = match (word, to, place) {
        ("cruise", None, _) => (
            TravelOrder::Go(Goal::Cruise(None)),
            "You give the order for a fast flight.".to_string(),
        ),
        ("cruise", to, Some(name)) => (
            TravelOrder::Go(Goal::Cruise(to)),
            format!("You give the order for a fast flight to {name}."),
        ),
        ("jump", Some(to), Some(name)) => (
            TravelOrder::Go(Goal::Jump(to)),
            format!("You give the order for a jump to {name}."),
        ),
        ("jump", ..) => {
            return Err(Refusal::new(
                "Say where the ship jumps to, such as voyage jump tatooine.",
            ));
        }
        ("land", Some(to), Some(name)) => (
            TravelOrder::Go(Goal::Land(to)),
            format!("You give the order to land at {name}."),
        ),
        ("land", ..) => {
            return Err(Refusal::new(
                "Say where the ship lands, such as voyage land dantooine_courtyard.",
            ));
        }
        ("launch", ..) => (
            TravelOrder::Go(Goal::Launch),
            "You give the order to take off.".to_string(),
        ),
        _ => (
            TravelOrder::Stop,
            "You give the order to stop the flight.".to_string(),
        ),
    };
    order(Action::OrderTravel(asked), said)
}

fn skip_time(parsed: &Parsed, _: &Facts) -> Ran {
    let minutes = parsed.int(0);
    order(
        Action::SkipTime {
            seconds: (minutes * 60) as u32,
        },
        format!("You ask to move the clock forward by {minutes} minutes."),
    )
}

fn challenge(parsed: &Parsed, _: &Facts) -> Ran {
    let answer = |accept| Action::AnswerAgreement {
        number: None,
        accept,
    };
    match parsed.word(0) {
        Some("accept") => order(answer(true), "You accept the challenge."),
        Some("refuse") => order(answer(false), "You refuse the challenge."),
        _ => order(Action::GiveUp, "You give up."),
    }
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
