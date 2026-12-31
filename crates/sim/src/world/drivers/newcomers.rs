//! Players who come into a running world with a character of their own, as the project wants it
//! (`sim_core::campaign::GuestPlays::Character`).
//!
//! Such a player drives no companion. Until its game has said what the character is
//! (`Action::MakeCharacter`), the player flies a remote droid. Then the character comes in beside
//! the first player who stands in the area, and `scripts::own_character` makes it in the same
//! step. While every player sits in a craft or somebody fights, the character waits, and the
//! player's game asks again.

use bevy_ecs::prelude::*;
use bevy_ecs::query::Allow;
use collision::UNIT;
use sim_core::campaign::GuestPlays;
use sim_core::math::Vec3;
use sim_world::Absent;
use sim_world::craft::Attached;

use super::super::state::add_player;
use super::super::{Avatar, Away, Benched, Inputs, LEADER_SEAT, Object, Player, SeatsHeld, Static};
use crate::action::Action;
use crate::combat::Sheet;
use crate::hooks::Hooks;
use crate::input::Seat;
use crate::kept::KeepsQueries as _;

/// Whether the guests play characters of their own, and never companions.
pub(in crate::world) fn own_only(world: &World) -> bool {
    world.resource::<Hooks>().session.guests == GuestPlays::Character
}

/// The seats whose games say in this step what character their player has or brings along.
fn asked(world: &World) -> Vec<Seat> {
    let held = world.resource::<SeatsHeld>().0;
    let mut seats: Vec<Seat> = (world.resource::<Inputs>().0.actions().iter())
        .filter(|(_, action)| {
            matches!(action, Action::MakeCharacter(_) | Action::BringCharacter(_))
        })
        .map(|(seat, _)| *seat)
        .filter(|seat| *seat != LEADER_SEAT && seat.0 < held)
        .collect();
    seats.sort_unstable();
    seats.dedup();
    seats
}

/// Puts a character into the area for each guest who has none and whose game says what it is.
pub(super) fn arrive(world: &mut World) {
    if !own_only(world) {
        return;
    }
    let mut seats = asked(world);
    if seats.is_empty() || world.resource::<sim_world::mod_state::InCombat>().0 {
        return;
    }
    let mut own = world.kept_filtered::<(
        Option<&Avatar>,
        Option<&Benched>,
        Option<&Absent>,
    ), (With<Player>, Without<Object>, Allow<Away>)>();
    for (avatar, benched, absent) in own.iter(world) {
        let seat = avatar.map(|avatar| avatar.0);
        let seat = seat.or(benched.map(|benched| benched.0));
        let seat = seat.or(absent.map(|absent| absent.seat));
        seats.retain(|own| Some(*own) != seat);
    }
    for seat in seats {
        let Some((beside, yaw)) = host(world) else {
            return;
        };
        let level = world.resource::<Static>().0.clone();
        let mut bodies = world.kept::<&Player>();
        let taken: Vec<Vec3> = bodies.iter(world).map(|player| player.0.origin).collect();
        let soles = crate::install::beside(&level, beside, yaw, &taken);
        add_player(world, seat, soles, yaw, &Sheet::dev_soldier());
    }
}

/// Where the first player who stands in the area is, in metres, and which way it looks.
fn host(world: &mut World) -> Option<(Vec3, f32)> {
    let mut all = world.kept_filtered::<(&Avatar, &Player), Without<Attached>>();
    let first = all.iter(world).min_by_key(|(avatar, _)| avatar.0)?;
    let player = &first.1.0;
    Some((player.origin.map(|part| part * UNIT), player.view[1]))
}
