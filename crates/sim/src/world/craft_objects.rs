//! Things in space that nobody flies, such as cargo capsules, wrecks, mines and buoys. Each is a
//! craft without engines, whose record is of the kind `object`
//! (`vehicle_api::records::ObjectRecord`).
//!
//! An object drifts on as it was created. A ship that is close enough can use it. For some
//! objects the pilot presses a key (`vehicle_buttons::USE_OBJECT`), and others work by themselves.
//! Either way the mods hear about it (`topics::SPACE_OBJECT_INTERACTED`), and they decide what it
//! means. An object disappears when it is used up, when its time is over, or when somebody
//! destroys it.
//!
//! Somebody who drifts in space sits in an object. The ship that uses it takes the people in it into
//! its free seats. An object with people in it is not used up.
//!
//! Only the host does this.

use bevy_ecs::prelude::{Entity, World};
use sim_core::SimId;
use sim_core::events::topics;
use sim_world::craft::{CraftBody, CraftSystems, RigidState, Seats, SpaceObject, vehicle_buttons};
use sim_world::{Clock, Id};
use vehicle_api::VehicleDef;
use vehicle_api::records::{ObjectRecord, UsedBy};

use super::craft_news::CraftNews;
use super::scripts::Scripts;
use super::{Avatar, RuleBookRes, Static, craft_facts, craft_seats};
use crate::events::Told;
use crate::input::Seat;
use crate::kept::KeepsQueries as _;
use crate::notice::{Notice, Notices};

/// An object in the cell.
struct Thing<'c> {
    entity: Entity,
    id: SimId,
    vehicle: &'c VehicleDef,
    record: &'c ObjectRecord,
    body: RigidState,
    state: SpaceObject,
    is_out: bool,
    is_gone: bool,
}

/// A ship that can use objects.
struct Ship<'c> {
    id: SimId,
    vehicle: &'c VehicleDef,
    body: RigidState,
    /// The character that steers it.
    pilot: Option<SimId>,
    /// The craft that the pilot's missiles are being locked on.
    lock: Option<SimId>,
    asks: bool,
}

impl Ship<'_> {
    /// How far the object is from the ship when the ship is close enough to use it.
    fn reaches(&self, thing: &Thing<'_>) -> Option<f32> {
        let is_there = !thing.is_out && !thing.is_gone;
        is_there
            .then(|| (self.vehicle).can_use(&self.body, thing.record, &thing.body))
            .flatten()
    }
}

/// Why an object is not there any more.
#[derive(Clone, Copy)]
pub(super) enum End {
    /// Somebody destroyed it.
    Damage,
    /// A ship used it up.
    Used,
    /// Its time was over.
    Time,
}

impl End {
    fn word(self) -> &'static str {
        match self {
            Self::Damage => "damage",
            Self::Used => "used",
            Self::Time => "time",
        }
    }
}

/// The event that the object `id` is not there any more, because of what `by` did.
pub(super) fn ended(id: SimId, name: &str, why: End, by: Option<SimId>) -> Told {
    let facts = [("object", name), ("reason", why.word())];
    let actors = [Some(id.0), by.map(|by| by.0)];
    Told::new(topics::SPACE_OBJECT_DESTROYED, actors, &facts)
}

/// Ships use the objects of the cell, and objects whose time is over disappear
/// (`craft_stages::vehicle_systems`).
pub(super) fn run(world: &mut World) {
    let clock = *world.resource::<Clock>();
    if clock.msec == 0 {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let mut all = world.kept::<(
        Entity,
        &Id,
        &CraftBody,
        &mut SpaceObject,
        Option<&CraftSystems>,
    )>();
    let mut things: Vec<Thing<'_>> = Vec::new();
    for (entity, id, craft, mut state, systems) in all.iter_mut(world) {
        let vehicle = level.vehicles().vehicle(craft.class);
        let known = vehicle.and_then(|vehicle| Some((vehicle, vehicle.object.as_ref()?)));
        let Some((vehicle, record)) = known else {
            continue;
        };
        if state.until_ms == 0 {
            let stays = |seconds| clock.time_ms.saturating_add(u64::from(seconds) * 1_000);
            state.until_ms = record.stays_s.map_or(SpaceObject::FOR_GOOD, stays);
        }
        things.push(Thing {
            entity,
            id: id.0,
            vehicle,
            record,
            body: craft.body,
            state: *state,
            is_out: vehicle.is_disabled(systems),
            is_gone: false,
        });
    }
    if things.is_empty() {
        return;
    }
    things.sort_unstable_by_key(|thing| thing.id);
    let mut ships: Vec<Ship<'_>> = Vec::new();
    let mut crafts = world.kept::<(&Id, &CraftBody, &Seats, Option<&CraftSystems>)>();
    for (id, craft, seats, systems) in crafts.iter(world) {
        let vehicle = level.vehicles().vehicle(craft.class);
        let Some(vehicle) = vehicle.filter(|vehicle| !vehicle.is_disabled(systems)) else {
            continue;
        };
        let steers = vehicle.steering(seats).and_then(|nth| seats.0.get(nth));
        ships.push(Ship {
            id: id.0,
            vehicle,
            body: craft.body,
            pilot: steers.and_then(|seat| seat.occupant),
            lock: steers.and_then(|seat| seat.lock),
            asks: craft.control.buttons & vehicle_buttons::USE_OBJECT != 0,
        });
    }
    ships.sort_unstable_by_key(|ship| ship.id);
    let looks_ticks = world
        .get_resource::<RuleBookRes>()
        .map_or(rules::vehicles::orders::LOOKS_TICKS, |book| {
            book.0.vehicles.orders.looks_ticks
        })
        .max(1);
    let mut uses: Vec<(usize, usize)> = Vec::new();
    for (nth, thing) in things.iter_mut().enumerate() {
        let is_due = (clock.tick + u64::from(thing.id.0)).is_multiple_of(looks_ticks);
        if thing.record.used_by != UsedBy::Near || !is_due {
            continue;
        }
        let reaches = |ship: &Ship<'_>| ship.reaches(thing);
        let was = (thing.state.near).and_then(|near| ships.iter().find(|ship| ship.id == near));
        if was.and_then(reaches).is_some() {
            continue;
        }
        let near = nearest(ships.iter().map(reaches));
        thing.state.near = near.map(|at| ships[at].id);
        uses.extend(near.map(|at| (at, nth)));
    }
    let mut refused: Vec<(SimId, Notice)> = Vec::new();
    for (at, ship) in ships.iter().enumerate().filter(|(_, ship)| ship.asks) {
        let reaches = |thing: &Thing<'_>| {
            let is_free = thing.record.used_by == UsedBy::Key;
            // Somebody else has used it up in this tick.
            is_free.then(|| ship.reaches(thing)).flatten()
        };
        let is_used_up = |nth: usize| things[nth].record.used_up;
        let is_taken = |nth: usize| is_used_up(nth) && uses.iter().any(|(_, used)| *used == nth);
        let can = |(nth, thing): (usize, &Thing<'_>)| match is_taken(nth) {
            true => None,
            false => reaches(thing),
        };
        let locked = (things.iter())
            .position(|thing| Some(thing.id) == ship.lock)
            .filter(|nth| can((*nth, &things[*nth])).is_some());
        match locked.or_else(|| nearest(things.iter().enumerate().map(can))) {
            Some(nth) => uses.push((at, nth)),
            None => refused.extend(ship.pilot.map(|pilot| (pilot, Notice::OutOfReach))),
        }
    }
    for (at, nth) in uses {
        let (ship, thing) = (&ships[at], &mut things[nth]);
        let aboard = craft_seats::seated(world, thing.id);
        let mut taken = 0;
        for who in &aboard {
            taken += usize::from(craft_seats::take_aboard(world, *who, ship.id));
        }
        // The ship has no free seat.
        if taken == 0 && !aboard.is_empty() {
            refused.extend(ship.pilot.map(|pilot| (pilot, Notice::CannotUse)));
            continue;
        }
        used(world, ship, thing, taken);
        if thing.record.used_up && taken == aboard.len() {
            thing.is_gone = true;
            tell(
                world,
                ended(thing.id, &thing.vehicle.name, End::Used, Some(ship.id)),
            );
        }
    }
    for thing in &mut things {
        let is_over = !thing.is_gone && !thing.is_out && clock.time_ms >= thing.state.until_ms;
        // A mod can give a time to an object with seats. It waits for the people in there, who
        // would be left in space without it.
        if is_over && craft_seats::seated(world, thing.id).is_empty() {
            thing.is_gone = true;
            tell(world, ended(thing.id, &thing.vehicle.name, End::Time, None));
        }
        if thing.is_gone {
            craft_facts::forget(world, thing.id);
            world.despawn(thing.entity);
        } else if let Some(mut state) = world.get_mut::<SpaceObject>(thing.entity)
            && *state != thing.state
        {
            *state = thing.state;
        }
    }
    for (pilot, notice) in refused {
        if let Some(seat) = player_of(world, pilot) {
            world.resource_mut::<Notices>().0.push((seat, notice));
        }
    }
}

/// The place in the list of the shortest way.
fn nearest(ways: impl Iterator<Item = Option<f32>>) -> Option<usize> {
    (ways.enumerate())
        .filter_map(|(at, far)| Some((at, far?)))
        .reduce(|a, b| if b.1 < a.1 { b } else { a })
        .map(|(at, _)| at)
}

/// Tells the mods that a ship used an object, and how many people it took on board (`taken`).
fn used(world: &mut World, ship: &Ship<'_>, thing: &Thing<'_>, taken: usize) {
    let who = ship.pilot.map(|pilot| pilot.0.to_string());
    let rescued = (taken > 0).then(|| taken.to_string());
    let mut facts = vec![
        ("object", thing.vehicle.name.as_str()),
        ("vehicle", ship.vehicle.name.as_str()),
        (
            "by",
            match thing.record.used_by {
                UsedBy::Key => "key",
                UsedBy::Near => "near",
            },
        ),
    ];
    facts.extend(who.as_deref().map(|who| ("who", who)));
    facts.extend(rescued.as_deref().map(|count| ("rescued", count)));
    let actors = [Some(ship.id.0), Some(thing.id.0)];
    let told = Told::new(topics::SPACE_OBJECT_INTERACTED, actors, &facts);
    tell(world, told);
}

fn tell(world: &mut World, told: Told) {
    let mut news = world.resource_mut::<CraftNews>();
    if news.is_heard() {
        news.tell(told);
    }
}

/// The player who plays the character `who`.
fn player_of(world: &mut World, who: SimId) -> Option<Seat> {
    let lent = super::lent(&world.resource::<Scripts>().state.party);
    let mut people = world.kept::<(&Id, Option<&Avatar>)>();
    let (id, avatar) = people.iter(world).find(|(id, _)| id.0 == who)?;
    super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent)
}
