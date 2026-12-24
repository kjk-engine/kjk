//! Ships in a cell that nobody but the galaxy sent.
//!
//! The universe decides which ships of the traffic are close to a player
//! (`universe_traffic`). Here are the looks into a cell that it needs, and how it puts such
//! ships there and takes them away again.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::{Entity, World};
use sim_core::{CraftPos, InternId, Medium, PartInstanceId, SimId};
use sim_world::Id;
use sim_world::craft::{
    Attached, Cargo, Choice, CraftBody, CraftPilot, CraftSystems, Order, RigidState,
};

use super::craft_seats::Insides;
use super::ship_fight::with_room;
use super::{Level, NextId, Static, crafts};

/// A whole hull has so many thousandths.
const WHOLE: i64 = 1_000;

/// A ship of the traffic, as the universe sees it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Seen {
    pub at: CraftPos,
    /// How much of its hull is left, in thousandths.
    pub hull: u16,
    /// Whether it is out of action.
    pub is_out: bool,
    /// Whether it attacks somebody, or somebody attacks it.
    pub is_busy: bool,
    /// Whether it is joined to another craft or has an inside of its own.
    pub is_bound: bool,
    /// Whether a character is in one of its seats.
    pub is_taken: bool,
    /// What its pilot knows of its cargo.
    pub cargo: Cargo,
    /// Whether its pilot has surrendered.
    pub has_given_up: bool,
}

/// The crafts of `ids` that are in the cell.
pub(crate) fn look(world: &mut World, ids: &BTreeSet<SimId>) -> BTreeMap<SimId, Seen> {
    let level = world.resource::<Static>().0.clone();
    let catalog = level.vehicles();
    let insides = world.get_resource::<Insides>().cloned().unwrap_or_default();
    let mut targets = BTreeSet::new();
    let mut pilots = world.query::<&CraftPilot>();
    targets.extend(pilots.iter(world).filter_map(|pilot| pilot.target));
    let mut taken = BTreeSet::new();
    let mut joined = BTreeSet::new();
    let mut held = world.query::<(&Id, &Attached, Option<&CraftBody>)>();
    for (id, on, craft) in held.iter(world) {
        if craft.is_some() {
            joined.extend([id.0, on.parent]);
        } else {
            taken.insert(on.parent);
        }
    }
    let mut all = world.query::<(&Id, &CraftBody, Option<&CraftSystems>, Option<&CraftPilot>)>();
    (all.iter(world))
        .filter(|(id, ..)| ids.contains(&id.0))
        .filter_map(|(id, craft, systems, pilot)| {
            let vehicle = catalog.vehicle(craft.class)?;
            let points = i64::from(vehicle.record.hull_points);
            let hull = match systems.filter(|_| points > 0) {
                Some(systems) => (i64::from(systems.hull) * WHOLE / points).clamp(1, WHOLE),
                None => WHOLE,
            };
            let seen = Seen {
                at: craft.body.pos,
                hull: hull as u16,
                is_out: vehicle.is_disabled(systems),
                is_busy: targets.contains(&id.0)
                    || pilot.is_some_and(|pilot| pilot.target.is_some()),
                is_bound: joined.contains(&id.0) || insides.0.contains(&id.0),
                is_taken: taken.contains(&id.0),
                cargo: pilot.map_or(Cargo::None, |pilot| pilot.cargo),
                has_given_up: pilot.is_some_and(|pilot| pilot.choice == Choice::Surrender),
            };
            Some((id.0, seen))
        })
        .collect()
}

/// A ship that comes into a cell.
pub(crate) struct Coming {
    /// The record of the vehicle or the loadout.
    pub ship: InternId,
    pub body: RigidState,
    /// How much of its hull it has, in thousandths.
    pub hull: u16,
    /// A station has none.
    pub pilot: Option<CraftPilot>,
}

/// Puts a ship into the cell. A ship with a pilot goes a little higher when it has no room.
pub(crate) fn put(world: &mut World, level: &Level, new: &Coming) -> Option<SimId> {
    let catalog = level.vehicles();
    let fitted = catalog.named(new.ship)?;
    let body = match new.pilot {
        Some(_) => with_room(world, level, fitted.0, new.body),
        None => new.body,
    };
    let mut craft = catalog.craft_with(fitted, body, Medium::Vacuum, PartInstanceId::default);
    if let Some(systems) = &mut craft.systems {
        let left = i64::from(systems.hull) * i64::from(new.hull) / WHOLE;
        systems.hull = i32::try_from(left).unwrap_or(systems.hull);
    }
    craft.pilot = new.pilot;
    let id = world.resource_mut::<NextId>().take()?;
    crafts::put(&mut world.spawn(Id(id)), Some(&craft));
    Some(id)
}

/// Takes a craft out of the cell for good.
pub(crate) fn take(world: &mut World, id: SimId) {
    let mut all = world.query::<(Entity, &Id)>();
    let entity = (all.iter(world)).find_map(|(entity, own)| (own.0 == id).then_some(entity));
    if let Some(entity) = entity {
        world.despawn(entity);
    }
}

/// The pilot of the ship `id` flies to `at`.
pub(crate) fn send(world: &mut World, id: SimId, at: CraftPos) {
    let mut pilots = world.query::<(&Id, &mut CraftPilot)>();
    let own = (pilots.iter_mut(world)).find(|(own, _)| own.0 == id);
    if let Some((_, mut pilot)) = own.filter(|(_, pilot)| pilot.order.is_free()) {
        pilot.order = Order::Go(at);
        pilot.wing = None;
    }
}

/// The pilot of the ship `id` has `cargo` on board from now on.
pub(crate) fn load(world: &mut World, id: SimId, cargo: Cargo) {
    let mut pilots = world.query::<(&Id, &mut CraftPilot)>();
    let own = (pilots.iter_mut(world)).find(|(own, _)| own.0 == id);
    if let Some((_, mut pilot)) = own {
        pilot.cargo = cargo;
    }
}

/// The pilot of the ship `id` has nowhere to go any longer.
pub(crate) fn release(world: &mut World, id: SimId) {
    let mut pilots = world.query::<(&Id, &mut CraftPilot)>();
    let own = (pilots.iter_mut(world)).find(|(own, _)| own.0 == id);
    if let Some((_, mut pilot)) = own.filter(|(_, pilot)| pilot.order.is_free()) {
        pilot.order = Order::Free;
    }
}
