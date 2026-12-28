//! Checks of players with characters of their own (`world::drivers::absent`, `crate::brought`).

use sim_core::campaign::{AbsentRule, Belonging, GuestPlays, Newcomers, SessionRules};
use sim_world::Absence;

use super::mod_probes::{Game, TICK_MS, catalog};
use super::player_probes::classes;
use crate::action::Action;
use crate::brought::Brought;
use crate::input::Seat;
use crate::inventory::slots::RIGHT_WEAPON;
use crate::probe::{Checks, check};
use crate::wire::{Reader, Writer};
use crate::{Level, WorldConfig};

pub fn probes() -> Checks {
    vec![
        ("a player who is away", away()),
        ("a guest in a world that was saved without one", arrives()),
        ("a character from another world", from_another_world()),
    ]
}

/// The players of a world with this many seats, whose classes are those of the checks.
fn game(seats: u8, session: SessionRules) -> Result<Game, String> {
    let config = WorldConfig {
        seats,
        ..WorldConfig::one_seat()
    };
    let with_classes = |level: Level| {
        let library = level.scripts().map(|library| (**library).clone());
        match library {
            Some(library) => level.with_scripts(library.with_classes(classes())),
            None => level,
        }
    };
    Game::asking(config, session, with_classes)
}

/// The second player leaves. What becomes of the character is what the project says, and with the
/// first command it is as it was.
fn away() -> Result<String, String> {
    let mut lines = Vec::new();
    let mut is_right = true;
    let cases = [
        (AbsentRule::Stays, None),
        (AbsentRule::Disappears, Some(Absence::Gone)),
        // There is no ship.
        (AbsentRule::SleepsAboard, Some(Absence::Gone)),
        (AbsentRule::Companion, Some(Absence::Follows)),
    ];
    for (absent, wanted) in cases {
        let session = SessionRules {
            absent,
            ..SessionRules::default()
        };
        let mut game = game(2, session)?;
        let id = game.players[1];
        let keep_ms = rules::DEFAULTS.party.seats.keep_ms;
        let ticks = keep_ms / u64::from(TICK_MS);
        for _ in 0..ticks - 10 {
            game.step_of(&[0]);
        }
        let before = game.last.absence(Seat(1));
        for _ in 0..20 {
            game.step_of(&[0]);
        }
        let after = game.last.absence(Seat(1));
        game.reload()?;
        game.step_of(&[0]);
        let loaded = game.last.absence(Seat(1));
        let body = game.last.body(Seat(1)).map(|body| body.id);
        let own = game.last.own(Seat(1)).ok_or("the character is lost")?;
        let is_out = game.last.away(own);
        let leader = own.fighter.as_ref().and_then(|fighter| fighter.mind.leader);
        game.step([]);
        game.step([]);
        let back = game.last.body(Seat(1)).map(|body| body.id);
        let is_back = back == Some(id) && game.last.absence(Seat(1)).is_none();
        let follows = (wanted == Some(Absence::Follows)).then_some(Seat(0));
        is_right &= before.is_none()
            && after == wanted
            && loaded == wanted
            && body == wanted.is_none().then_some(id)
            && is_out == (wanted == Some(Absence::Gone))
            && leader == follows
            && is_back;
        lines.push(format!(
            "{absent:?}: {before:?} at first, {after:?} after {keep_ms} ms and {loaded:?} in a loaded save. It is out of the area: {is_out}. It follows {leader:?}. It is played again after the first command: {is_back}."
        ));
    }
    check(is_right, lines.join(" "))
}

/// Somebody joins a world that was played alone until now. The guest flies a remote droid at first.
/// The new character comes in beside the first player, and only once.
fn arrives() -> Result<String, String> {
    let session = SessionRules {
        guests: GuestPlays::Character,
        ..SessionRules::default()
    };
    let mut game = game(1, session)?;
    game.hosted_for(2)?;
    game.steps(2);
    let nobody = game.last.own(Seat(1)).is_none();
    let droids = game.last.remotes.len();
    let make = || Action::MakeCharacter(Box::new(super::player_probes::character("Mira")));
    game.step([(1, make())]);
    let own = game
        .last
        .body(Seat(1))
        .ok_or("the guest has no character")?
        .id;
    game.step([(1, make())]);
    game.steps(2);
    let at = |seat: u8| Some(game.last.body(Seat(seat))?.position);
    let (first, second) = at(0).zip(at(1)).ok_or("a character is gone")?;
    let way = sim_core::math::sub(first, second);
    let far = sim_core::math::dot(way, way).sqrt();
    let name = crate::persona::of(&game.last.personas, Seat(1)).map(|own| own.name.clone());
    let characters = (game.last.entities.iter())
        .filter(|entity| matches!(entity.kind, crate::Kind::Avatar(_)))
        .count();
    let same = game.last.body(Seat(1)).map(|body| body.id) == Some(own);
    check(
        nobody
            && droids == 1
            && characters == 2
            && same
            && name.as_deref() == Some("Mira")
            && far < 4.0,
        format!(
            "at first the guest has no character: {nobody}, and {droids} droid flies. Then {name:?} stands {far:.1} m beside the first player, and the area has {characters} characters of players"
        ),
    )
}

/// A character with three levels, items, credits and experience goes from one world to another.
fn from_another_world() -> Result<String, String> {
    let mut home = game(1, SessionRules::default())?;
    let who = home.players[0];
    let held = [("blade", 1), ("gem", 4), ("medpac", 2)];
    let mut ids = Vec::new();
    for (template, count) in held {
        ids.push(home.give(crate::inventory::PARTY, template, count, false)?);
    }
    let mut state = home.world.script_state().clone();
    if let Some(mut blade) = state.items.get_mut(&ids[0]) {
        blade.holder = who.0;
        blade.slot = Some(RIGHT_WEAPON);
    }
    if let Some(mut medpac) = state.items.get_mut(&ids[2]) {
        medpac.plot = true;
    }
    state.careers.insert(who.0, vec![(0, 3)]);
    state.set_xp(crate::inventory::PARTY, 3_500);
    home.world.set_script_state(state);
    home.world.set_persona(crate::persona::Persona {
        seat: Seat(0),
        ..super::player_probes::character("Mira").persona
    });
    home.steps(2);
    let save = home.saved()?;
    let known = catalog();
    let own = Brought::of(&save, Seat(0), |template| known.get(template).cloned());
    let own = own.ok_or("the save has no character")?;
    // As it comes over the network.
    let action = Action::BringCharacter(Box::new(own));
    let mut out = Writer::default();
    action.encode(&mut out);
    let read = Action::decode(&mut Reader::new("action", &out.0)).map_err(|why| why.to_string())?;
    let is_same = read == action;

    let mut lines = Vec::new();
    let mut is_right = is_same;
    let most_credits = 300;
    let cases = [
        (None, None),
        (Some((true, most_credits)), Some((1, 4))),
        (Some((false, 0)), Some((0, 0))),
    ];
    for (rule, wanted) in cases {
        let session = SessionRules {
            own_credits: true,
            guests: GuestPlays::Character,
            items: Belonging::Character,
            experience: Belonging::Character,
            newcomers: rule.map(|(items, most_credits)| Newcomers {
                items,
                most_credits,
            }),
            ..SessionRules::default()
        };
        let mut game = game(2, session)?;
        let guest = game.players[1];
        let funds = game.credits(1);
        game.step([(1, action.clone())]);
        // Nobody can bring a second character.
        game.step([(1, action.clone())]);
        game.steps(2);
        let state = game.world.script_state();
        let career = state.careers.get(&guest.0).cloned();
        let name = crate::persona::of(&game.last.personas, Seat(1)).map(|own| own.name.clone());
        let items = (
            game.count(guest.0, "blade"),
            game.count(guest.0, "gem"),
            game.count(guest.0, "medpac"),
        );
        let credits = game.credits(1) - funds;
        let xp = state.xp(guest.0);
        let is_there = career == Some(vec![(0, 3)]) && name.as_deref() == Some("Mira");
        is_right &= match wanted {
            Some((blades, gems)) => {
                is_there
                    && items == (blades, gems, 0)
                    && credits == rule.map_or(0, |(_, most)| most as i32)
                    && xp == 3_500
            }
            None => career.is_none() && items == (0, 0, 0) && credits == 0,
        };
        lines.push(format!(
            "With {rule:?} the guest is {name:?} with the levels {career:?}, {items:?} blades, gems and plot items, {credits} more credits and {xp} experience."
        ));
    }
    check(
        is_right,
        format!(
            "The request is the same after the network: {is_same}. {}",
            lines.join(" ")
        ),
    )
}
