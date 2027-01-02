//! A fight between ships in an area of the game (`Level::ship_fight`).
//!
//! The players and the companions who follow them sit in their ship when they get into the
//! area. The other ships come in groups. What the scripts of the area hear of the fight is
//! in [`crate::minigame::ShipFight`]. Only the authority runs this.

use std::collections::BTreeMap;

use bevy_ecs::prelude::World;
use sim_core::math::{add, scale};
use sim_core::{CraftPos, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{
    AttachSlot, Attached, CraftBody, CraftPilot, CraftState, CraftSystems, RigidState, Wing,
};
use sim_world::{Avatar, Clock, Id};
use vehicle_api::records::{EncounterGroup, EncounterSide};
use vehicle_api::{EncounterDef, SeatDef, VehicleDef, turned};

use super::craft_around::Hull;
use super::scripts::Scripts;
use super::{Level, NextId, Static, StepReason, craft_docks, craft_fleets, craft_spawn, crafts};
use crate::combat::sheet::factions;
use crate::kept::KeepsQueries as _;
use crate::minigame::{Score, pending};

/// How far a ship that has no room goes up before it looks for room again.
const ASIDE_M: f32 = 40.0;

/// How often it does that at most.
const TRIES: usize = 16;

/// A character in the seat `nth` of the craft `ship`, or one that has it from a distance.
pub(super) fn seated(ship: SimId, nth: u8, seat: &SeatDef) -> Option<Attached> {
    let at = CraftPos::from_metres(seat.record.at.map(f64::from))?;
    Some(Attached {
        parent: ship,
        slot: match seat.is_remote() {
            true => AttachSlot::Remote(nth),
            false => AttachSlot::Seat(nth),
        },
        local: RigidState::at(at, turned([seat.record.facing_deg, 0.0, 0.0])),
    })
}

/// The ship of the players when the fight in `level` begins.
pub(crate) struct OwnShip<'l> {
    vehicle: &'l VehicleDef,
    pub craft: CraftState,
    berths: Vec<usize>,
}

impl<'l> OwnShip<'l> {
    pub fn of(level: &'l Level) -> Option<Self> {
        let encounter = level.ship_fight()?;
        let ship = &encounter.record.ship.as_ref()?.ship;
        let fitted = (level.vehicles()).named(InternId::of(ship))?;
        let body = encounter.start()?;
        Some(Self {
            vehicle: fitted.0,
            craft: (level.vehicles()).craft_with(
                fitted,
                body,
                Medium::Vacuum,
                PartInstanceId::default,
            ),
            berths: encounter.berths(fitted.0),
        })
    }

    /// How many companions have a seat besides `players` players. A companion never steers.
    pub fn free_for_companions(&self, players: usize) -> usize {
        (self.berths.iter().skip(players))
            .filter(|nth| !self.vehicle.seats[**nth].steers())
            .count()
    }

    /// Puts `players` and `companions` into the seats of the ship, which has the number
    /// `ship`. Returns how each of them is attached and where the seat is in the area, in
    /// metres.
    pub fn seat(
        &mut self,
        ship: SimId,
        players: &[SimId],
        companions: &[SimId],
    ) -> Vec<(SimId, Attached, [f32; 3])> {
        let mut free = self.berths.clone();
        let mut on_board = Vec::new();
        let people = (players.iter().map(|who| (*who, true)))
            .chain(companions.iter().map(|who| (*who, false)));
        for (who, is_player) in people {
            let fits = |nth: &usize| is_player || !self.vehicle.seats[*nth].steers();
            let Some(at) = free.iter().position(fits) else {
                continue;
            };
            let nth = free.remove(at);
            let seat = &self.vehicle.seats[nth];
            let on = u8::try_from(nth).ok().and_then(|n| seated(ship, n, seat));
            let state = (self.craft.seats.as_mut()).and_then(|seats| seats.0.get_mut(nth));
            if let (Some(on), Some(state), Some(body)) = (on, state, self.craft.body) {
                state.occupant = Some(who);
                let at = body.body.point(seat.record.at).map(|part| part as f32);
                on_board.push((who, on, at));
            }
        }
        on_board
    }
}

/// One tick of the fight: groups of ships come, and the scripts of the area hear who is out
/// of action.
pub(super) fn step(world: &mut World) {
    let clock = world.resource::<Clock>();
    let (predicts, msec) = (clock.reason == StepReason::Predict, clock.msec);
    if predicts || world.resource::<Scripts>().state.ship_fight.is_none() {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let (Some(encounter), Some(rules)) = (level.ship_fight(), level.minigame()) else {
        return;
    };
    let Some(mut fight) = world.resource_mut::<Scripts>().state.ship_fight.take() else {
        return;
    };
    if fight.ship.is_none() {
        fight.ship = ship_of_players(world);
    }
    let until = fight.time_ms + u64::from(msec);
    let groups: Vec<_> = encounter.coming(fight.time_ms, until).collect();
    bring(world, &level, &groups, fight.ship);
    let score = score(world, &level, encounter, (fight.ship, until));
    let raised = fight.step(rules, msec, score);
    let state = &mut world.resource_mut::<Scripts>().state;
    (state.pending).extend(
        raised
            .into_iter()
            .filter_map(|raised| pending(rules, raised)),
    );
    state.ship_fight = Some(fight);
}

/// The craft that the first player on board sits in.
fn ship_of_players(world: &mut World) -> Option<SimId> {
    let mut players = world.kept::<(&Avatar, &Attached)>();
    (players.iter(world))
        .min_by_key(|(avatar, _)| avatar.0)
        .map(|(_, on)| on.parent)
}

fn score(
    world: &mut World,
    level: &Level,
    encounter: &EncounterDef,
    (ship, until): (Option<SimId>, u64),
) -> Score {
    let catalog = level.vehicles();
    let is_out = |craft: &CraftBody, systems: Option<&CraftSystems>| {
        (catalog.vehicle(craft.class)).is_none_or(|vehicle| vehicle.is_disabled(systems))
    };
    let mut crafts = world.kept::<(&Id, &CraftBody, Option<&CraftSystems>, Option<&CraftPilot>)>();
    let mut fighting = 0;
    let mut is_lost = true;
    for (id, craft, systems, pilot) in crafts.iter(world) {
        // A pod with somebody of the crew of an enemy is no enemy.
        let is_spared = (catalog.vehicle(craft.class)).is_some_and(|own| own.record.spared);
        let is_out = is_spared || is_out(craft, systems);
        if ship == Some(id.0) {
            is_lost = is_out;
        } else if !is_out && pilot.is_some_and(|pilot| !pilot.party && !pilot.stands_in) {
            fighting += 1;
        }
    }
    let came = encounter.enemies_before(until);
    Score {
        down: came.saturating_sub(fighting),
        enemies: encounter.enemies(),
        is_lost,
    }
}

/// The ships of all `groups`, which have their names, come at the same time. Those of a group
/// that attacks another one begin with it.
pub(crate) fn bring(
    world: &mut World,
    level: &Level,
    groups: &[(&String, &EncounterGroup)],
    ship: Option<SimId>,
) {
    let mut came: BTreeMap<&String, Vec<SimId>> = BTreeMap::new();
    for (name, group) in groups {
        came.insert(name, bring_group(world, level, group, ship));
    }
    for (name, group) in groups {
        let carriers = group.docked_at.as_ref().and_then(|other| came.get(other));
        if let Some(carriers) = carriers {
            craft_docks::berth(world, &came[name], carriers);
        }
        let them = group.attacks.as_ref().and_then(|other| came.get(other));
        let them = them.filter(|them| !them.is_empty());
        for (nth, id) in came[name].iter().enumerate() {
            if let Some(them) = them {
                craft_fleets::aim(world, *id, them[nth % them.len()]);
            }
        }
    }
}

/// The ships of `group` come. Allies follow the ship of the players. The answer has the ships
/// that are not out of action.
fn bring_group(
    world: &mut World,
    level: &Level,
    group: &EncounterGroup,
    ship: Option<SimId>,
) -> Vec<SimId> {
    let mut came = Vec::new();
    let catalog = level.vehicles();
    let formation = InternId::of(&group.formation);
    let body_of = |world: &mut World, id: SimId| {
        let mut crafts = world.kept::<(&Id, &CraftBody)>();
        (crafts.iter(world))
            .find(|(own, _)| own.0 == id)
            .map(|(_, craft)| craft.body)
    };
    let own = ship.and_then(|ship| Some((ship, body_of(world, ship)?)));
    let (Some((ship, own)), Some(fitted)) = (own, catalog.named(InternId::of(&group.ship))) else {
        return came;
    };
    let is_ally = group.side == EncounterSide::Ally;
    let mut leader = is_ally.then_some((ship, own));
    for nth in 0..group.count {
        let wing = leader.map(|(leader, _)| Wing {
            leader,
            slot: craft_spawn::free_slot(world, leader),
            formation,
        });
        let place = match (leader, wing) {
            (Some((_, leader)), Some(wing)) => (catalog.formation(formation))
                .and_then(|formation| formation.place(wing.slot, &leader))
                .map(|place| RigidState {
                    vel: place.vel,
                    ..RigidState::at(place.at, place.rot)
                }),
            _ => group.place(&own),
        };
        let Some(body) = place.map(|body| with_room(world, level, fitted.0, body)) else {
            continue;
        };
        let hull = group.hull_of(nth);
        let mut craft = catalog.craft_with(fitted, body, Medium::Vacuum, PartInstanceId::default);
        craft_fleets::wear(fitted.0, &mut craft, hull);
        craft.pilot = (hull > 0).then(|| CraftPilot {
            party: is_ally,
            wing,
            ..CraftPilot::new(
                InternId::of(&group.pilot),
                group.faction.unwrap_or(factions::HOSTILE_1),
            )
        });
        let Some(id) = world.resource_mut::<NextId>().take() else {
            return came;
        };
        crafts::put(&mut world.spawn(Id(id)), Some(&craft));
        if hull > 0 {
            leader = leader.or(Some((id, body)));
            came.push(id);
        }
    }
    came
}

/// `body`, or a place above it where no other craft is.
pub(super) fn with_room(
    world: &mut World,
    level: &Level,
    vehicle: &VehicleDef,
    body: RigidState,
) -> RigidState {
    let hulls = craft_spawn::hulls(world, level);
    let up = scale(body.rot.turn_f32([0.0, 0.0, 1.0]), ASIDE_M);
    let mut way = [0.0; 3];
    for _ in 0..TRIES {
        if let Some(pos) = body.pos.past(way.map(f64::from)) {
            let there = RigidState { pos, ..body };
            let hull = Hull::of(SimId(0), vehicle, &there);
            if !hulls.iter().any(|other| other.touches(&hull)) {
                return there;
            }
        }
        way = add(way, up);
    }
    body
}
