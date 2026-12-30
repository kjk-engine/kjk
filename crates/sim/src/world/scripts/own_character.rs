//! Guests who say who their character is (`Action::MakeCharacter`,
//! `Action::BringCharacter`).
//!
//! In a session in which every seat has a character of its own, the host gives
//! all of them the same sheet at first. A guest then sends what its player chose
//! in character creation. The host makes the first level from that by the rules
//! that a new game follows, so a guest cannot send a sheet that nobody could
//! make. The character begins with the experience of the party and can take the
//! levels for it at once.
//!
//! Where the project allows it (`[session.newcomers]`), a guest can send a character
//! from a save of its own instead. It comes as it is (`crate::brought`).

use script_ncs::vm::ObjectId;
use sim_core::campaign::Newcomers;

use crate::action::Action;
use crate::combat::Sheet;
use crate::combat::sheet::flags;
use crate::creation::Creation;
use crate::input::Seat;
use crate::script::{Change, Library, Out, State, View};

/// Makes the characters that the guests asked for in this step. The answer is
/// whether there was one, because the players then have to see the party anew.
///
/// A request does nothing when it comes from the first seat, whose character the
/// host's own game made. It also does nothing for a guest who plays a companion,
/// for a character that was made before, and during a fight. A character that is
/// brought along also has to be of the same game, and its classes have to exist here.
#[allow(clippy::too_many_arguments)]
pub(super) fn made(
    library: &Library,
    view: &View,
    state: &mut State,
    personas: &mut super::super::Personas,
    inputs: &crate::input::TickInput,
    (is_tsl, newcomers): (bool, Option<Newcomers>),
    seats: &[(Seat, ObjectId)],
    out: &mut Out,
) -> bool {
    let mut any = false;
    for (seat, action) in inputs.actions() {
        if !matches!(action, Action::MakeCharacter(_) | Action::BringCharacter(_)) {
            continue;
        }
        let own = seats.iter().find(|(of, _)| of == seat).map(|(_, who)| *who);
        let Some(thing) = own.and_then(|who| view.thing(who)) else {
            continue;
        };
        let Some(character) = thing.character.filter(|_| {
            // A companion is a creature of the module and has a kind.
            *seat != crate::world::LEADER_SEAT && thing.kind.is_none()
        }) else {
            continue;
        };
        let who = thing.id;
        if state.careers.contains_key(&who.0) {
            continue;
        }
        let now = out.sheet(who, character.worn);
        let made = match (action, newcomers) {
            (Action::MakeCharacter(asked), _) => {
                let sheet = first_level(library, state, asked, is_tsl, who.0, &now);
                sheet.map(|sheet| (sheet, asked.guest(*seat)))
            }
            (Action::BringCharacter(own), Some(rule)) if own.fits(library, is_tsl) => {
                let sheet = own.put(library.items(), state, rule, who.0, &now);
                Some((sheet, own.persona.guest(*seat)))
            }
            _ => None,
        };
        let Some((sheet, persona)) = made else {
            continue;
        };
        out.changes.push(Change::Sheet { who, sheet });
        out.changes.push(Change::Whole { who, sheet });
        crate::persona::put(std::sync::Arc::make_mut(&mut personas.0), persona);
        any = true;
    }
    any
}

/// Makes the first level of the character `who` as `asked` says. The answer is its sheet, or
/// none when nobody could make such a character.
fn first_level(
    library: &Library,
    state: &mut State,
    asked: &Creation,
    is_tsl: bool,
    who: u32,
    now: &Sheet,
) -> Option<Sheet> {
    let first = crate::creation::player(library.classes(), asked, now.faction, is_tsl);
    let (sheet, career, unspent) = first.ok()?;
    let sheet = Sheet {
        flags: now.flags | sheet.flags | flags::PLAYER_CHARACTER,
        ..crate::world::arena::edits::kept(sheet, now)
    };
    state.careers.insert(who, career);
    if unspent > 0 {
        state.unspent.insert(who, unspent);
    }
    Some(state.dressed(library.items(), who, sheet))
}
