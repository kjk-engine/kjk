//! The own characters of players who are away, as the project wants it
//! (`sim_core::campaign::AbsentRule`). A player is away when its seat has given no command for
//! as long as a companion is kept for a seat (`rules::party::seats`), and when nobody fights the
//! character any more. A short break of the connection changes nothing.
//!
//! The character steps aside like the own character of a player who plays somebody else
//! (`world::switch`): it has [`Benched`] and no [`Avatar`]. What became of it is in [`Absent`].
//! With the first command of its player it is as it was, at the place where it is then.
//!
//! - `Gone`: it is out of the area ([`Away`]). It goes along when everybody goes to another area.
//! - `Asleep`: it sits in a seat of a ship, or it is in the area inside of one. A character that
//!   sat in a craft when its player left stays there, whatever the project wants, because it would
//!   fall into open space otherwise.
//! - `Follows`: its mind plays it, and it follows a player of its group like a companion.

use std::collections::BTreeSet;

use bevy_ecs::prelude::*;
use bevy_ecs::query::Allow;
use script_ncs::vm::ObjectId;
use sim_core::campaign::AbsentRule;
use sim_world::craft::Attached;
use sim_world::{Absence, Absent, Silent};

use super::super::scripts::Scripts;
use super::super::{Avatar, Away, Benched, Clock, Fighting, Id, Inputs, LEADER_SEAT, Object};
use super::super::{Player, RuleBookRes, SeatsHeld, craft_seats, switch};
use crate::combat::sheet::factions;
use crate::hooks::Hooks;
use crate::input::Seat;
use crate::kept::KeepsQueries as _;
use crate::script::dialogue::Release;
use crate::snapshot::SimId;

/// The own character of a player.
struct Own {
    entity: Entity,
    id: SimId,
    seat: Seat,
    /// Since when its seat gives no commands, when that is noted.
    silent: Option<u64>,
    absent: Option<Absent>,
    fights: bool,
    is_seated: bool,
    angles: Option<[i16; 3]>,
}

/// Lets the characters of players who are away step aside, and brings back those whose players
/// give commands again.
pub(super) fn settle(world: &mut World) {
    let rule = world.resource::<Hooks>().session.absent;
    // Whoever plays alone is never away.
    if rule == AbsentRule::Stays || world.resource::<SeatsHeld>().0 < 2 {
        return;
    }
    let now = world.resource::<Clock>().time_ms;
    let keep_ms = world.resource::<RuleBookRes>().0.party.seats.keep_ms;
    let own = own_characters(world, now);
    let here: BTreeSet<Seat> = (own.iter())
        .filter(|own| own.angles.is_some())
        .map(|own| own.seat)
        .collect();
    for own in own {
        let mut character = world.entity_mut(own.entity);
        match (own.angles, own.absent, own.silent) {
            (Some(_), None, None) | (None, Some(_), _) => {}
            (Some(_), None, Some(_)) => {
                character.remove::<Silent>();
            }
            (Some(_), Some(absent), _) => come_back(&mut character, &own, absent),
            (None, None, None) => {
                character.insert(Silent(now));
            }
            (None, None, Some(since_ms)) => {
                if now >= since_ms + keep_ms && !own.fights {
                    step_aside(world, &own, rule, since_ms, &here);
                }
            }
        }
    }
}

fn own_characters(world: &mut World, now: u64) -> Vec<Own> {
    let inputs = world.resource::<Inputs>().0.clone();
    let mut all = world.kept_filtered::<(
        Entity,
        &Id,
        Option<&Avatar>,
        Option<&Silent>,
        Option<&Absent>,
        &Fighting,
        Has<Attached>,
    ), (With<Player>, Without<Object>, Allow<Away>)>();
    let mut own: Vec<Own> = (all.iter(world))
        .filter_map(
            |(entity, id, avatar, silent, absent, fighting, is_seated)| {
                // The first player's own character waits without a seat while the player plays
                // somebody else.
                let seat = avatar.map(|avatar| avatar.0);
                let seat = seat.or(absent.map(|absent| absent.seat))?;
                Some(Own {
                    entity,
                    id: id.0,
                    seat,
                    silent: silent.map(|silent| silent.0),
                    absent: absent.copied(),
                    fights: fighting.0.combat_until > now,
                    is_seated,
                    angles: inputs.get(seat).map(|command| command.angles),
                })
            },
        )
        .collect();
    own.sort_unstable_by_key(|own| own.seat);
    own
}

fn step_aside(
    world: &mut World,
    own: &Own,
    rule: AbsentRule,
    since_ms: u64,
    here: &BTreeSet<Seat>,
) {
    let sleeps = rule == AbsentRule::SleepsAboard;
    let is_aboard = sleeps && world.resource::<craft_seats::Insides>().is_inside();
    let berth = (sleeps && !own.is_seated && !is_aboard)
        .then(|| craft_seats::berth(world, own.id))
        .flatten();
    let is = match rule {
        AbsentRule::Stays => return,
        _ if own.is_seated || is_aboard || berth.is_some() => Absence::Asleep,
        AbsentRule::Disappears | AbsentRule::SleepsAboard => Absence::Gone,
        AbsentRule::Companion => Absence::Follows,
    };
    if let Some(berth) = berth {
        craft_seats::sit(world, own.id, berth, true);
    }
    let leads = (is == Absence::Follows).then(|| leader_of(world, own.id, here));
    // What it does with others ends as for a player who drops.
    let body = ObjectId(own.id.0);
    let state = &mut world.resource_mut::<Scripts>().state;
    if state.talk.holding(body).is_some()
        || state.plays_pazaak(body)
        || state.trades.contains_key(&own.id.0)
    {
        state.talk.released.push((body, Release::Dropped));
    }
    let mut character = world.entity_mut(own.entity);
    character.remove::<(Avatar, Silent)>();
    character.insert((
        Benched(own.seat),
        Absent {
            seat: own.seat,
            since_ms,
            is,
        },
    ));
    if is == Absence::Gone {
        character.insert(Away);
    }
    if let Some(mut fighting) = character.get_mut::<Fighting>() {
        let fighter = &mut fighting.0;
        fighter.mind.leader = leads;
        fighter.faction = fighter.faction.or(Some(factions::PLAYER));
    }
}

/// The player whom the character `who` follows: the first one of its group who is here, or else
/// the first player.
fn leader_of(world: &mut World, who: SimId, here: &BTreeSet<Seat>) -> Seat {
    let mut all = world.kept_filtered::<(&Id, &Avatar), Without<Object>>();
    let mut players: Vec<(Seat, SimId)> = (all.iter(world))
        .map(|(id, avatar)| (avatar.0, id.0))
        .filter(|(seat, _)| here.contains(seat))
        .collect();
    players.sort_unstable();
    let factions = &world.resource::<Scripts>().state.mods.factions;
    let group = factions.group(who.0);
    let own = (players.iter()).find(|(_, id)| factions.group(id.0) == group);
    let first = own.or(players.first());
    first.map_or(LEADER_SEAT, |(seat, _)| *seat)
}

fn come_back(character: &mut EntityWorldMut<'_>, own: &Own, absent: Absent) {
    character.remove::<(Benched, Away, Absent)>();
    character.insert(Avatar(own.seat));
    if absent.is == Absence::Follows
        && let Some(mut fighting) = character.get_mut::<Fighting>()
    {
        let mind = &mut fighting.0.mind;
        mind.leader = None;
        mind.walker = None;
        mind.yield_step = None;
    }
    switch::look_on(character, own.angles);
}
