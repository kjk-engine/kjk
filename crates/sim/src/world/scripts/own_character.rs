//! Guests who say who their character is (`Action::MakeCharacter`).
//!
//! In a session in which every seat has a character of its own, the host gives
//! all of them the same sheet at first. A guest then sends what its player chose
//! in character creation. The host makes the first level from that by the rules
//! that a new game follows, so a guest cannot send a sheet that nobody could
//! make. The character begins with the experience of the party and can take the
//! levels for it at once.

use script_ncs::vm::ObjectId;

use crate::action::Action;
use crate::combat::Sheet;
use crate::combat::sheet::flags;
use crate::input::Seat;
use crate::script::{Change, Library, Out, State, View};

/// Makes the characters that the guests asked for in this step. The answer is
/// whether there was one, because the players then have to see the party anew.
///
/// A request does nothing when it comes from the first seat, whose character the
/// host's own game made. It also does nothing for a guest who plays a companion,
/// for a character that was made before, and during a fight.
pub(super) fn made(
    library: &Library,
    view: &View,
    state: &mut State,
    personas: &mut super::super::Personas,
    (inputs, is_tsl): (&crate::input::TickInput, bool),
    seats: &[(Seat, ObjectId)],
    out: &mut Out,
) -> bool {
    let mut any = false;
    for (seat, action) in inputs.actions() {
        let Action::MakeCharacter(asked) = action else {
            continue;
        };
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
        let first = crate::creation::player(library.classes(), asked, now.faction, is_tsl);
        let Ok((sheet, career, unspent)) = first else {
            continue;
        };
        let sheet = Sheet {
            flags: now.flags | sheet.flags | flags::PLAYER_CHARACTER,
            ..crate::world::arena::edits::kept(sheet, &now)
        };
        let sheet = state.dressed(library.items(), who.0, sheet);
        out.changes.push(Change::Sheet { who, sheet });
        out.changes.push(Change::Whole { who, sheet });
        state.careers.insert(who.0, career);
        if unspent > 0 {
            state.unspent.insert(who.0, unspent);
        }
        let personas = std::sync::Arc::make_mut(&mut personas.0);
        crate::persona::put(personas, asked.guest(*seat));
        any = true;
    }
    any
}
