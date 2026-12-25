//! Escape pods, and crafts that break up.
//!
//! An escape pod is a part that names a vehicle (`PartRecord::pod`). A player who presses
//! the key `vehicle_buttons::EJECT` in a seat of a craft in space leaves in the first pod
//! that the craft still has. The pod becomes a craft of its own with the character in its
//! first seat, and it flies away from the hull. The part has no points left after that,
//! and only a station with a workshop replaces it. Somebody inside of a ship goes to a pod
//! on foot (`universe_aboard`).
//!
//! A craft whose record has `breaks_up_ms` is removed some time after it was put out of
//! action in space. Everybody in its seats leaves in the pods first. When there are not
//! enough of them, the wreck stays. Only the authority does all of this.

use bevy_ecs::prelude::World;
use sim_core::events::topics;
use sim_core::math::{add, dot, scale, sub};
use sim_core::{Medium, PartInstanceId, SimId};
use sim_world::Id;
use sim_world::craft::{
    AttachSlot, Attached, CellPhysics, CraftBody, CraftSystems, RigidState, Seats, vehicle_buttons,
};
use vehicle_api::{HardpointDef, VehicleDef, turned};

use super::craft_around::Hull;
use super::craft_news::CraftNews;
use super::craft_seats::{self, Insides, Person};
use super::{Clock, Inputs, NextId, RuleBookRes, Static, craft_objects, craft_spawn, crafts};
use crate::events::Told;
use crate::input::{Seat, TickInput};
use crate::notice::{Notice, Notices};

/// How far a pod goes along its way at a time when its place is looked for, in metres, and
/// how often.
const STEP_M: f32 = 1.0;
const STEPS: usize = 12;

/// The players who hold the key for the escape pod.
pub(crate) fn asking(input: &TickInput) -> Vec<Seat> {
    (input.iter())
        .filter(|(_, command)| command.extra & u64::from(vehicle_buttons::EJECT) != 0)
        .map(|(seat, _)| seat)
        .collect()
}

/// The characters whose players are in `asking` and pressed the key in this tick.
pub(crate) fn leaving(world: &mut World, asking: &[Seat]) -> Vec<Person> {
    (craft_seats::people(world).into_iter())
        .filter(|person| person.seat.is_some_and(|seat| asking.contains(&seat)))
        .filter(|person| !person.ejects_before)
        .collect()
}

/// Everybody in a seat who presses the key leaves the craft in an escape pod
/// (`Stage::InputVehicleSeats`).
pub(super) fn from_seats(world: &mut World) {
    let asking = asking(&world.resource::<Inputs>().0);
    if asking.is_empty() {
        return;
    }
    let is_in_space = world.resource::<CellPhysics>().medium == Medium::Vacuum;
    for person in leaving(world, &asking) {
        let on = person
            .on
            .filter(|on| matches!(on.slot, AttachSlot::Seat(_)));
        let (Some(seat), Some(on)) = (person.seat, on) else {
            continue;
        };
        let gone = match is_in_space && person.is_free() {
            true => launch(world, on.parent, None),
            false => Err(Notice::CannotUse),
        };
        match gone {
            Ok(pod) => put_in(world, person.id, pod),
            Err(notice) => world.resource_mut::<Notices>().0.push((seat, notice)),
        }
    }
}

/// A pod that a craft still has: its place, and the vehicle that it becomes.
type Ready<'c> = (&'c HardpointDef, &'c VehicleDef);

/// Launches an escape pod of the craft `id`, and returns its number. `from` is the place of
/// a character inside of the craft, in metres from its middle. The nearest pod in reach is
/// launched then, and otherwise the first one with a free way. The craft has to be in space.
/// Whoever asks makes sure of that, because a cell that was just loaded knows its own
/// [`CellPhysics`] only from its first tick on.
pub(crate) fn launch(
    world: &mut World,
    id: SimId,
    from: Option<[f32; 3]>,
) -> Result<SimId, Notice> {
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let book = &world.resource::<RuleBookRes>().0;
    let (speed_m_s, reach_m) = (book.vehicles.pods.speed_m_s, book.vehicles.seats.reach_m);
    let mut all = world.query::<(&Id, &CraftBody, &CraftSystems)>();
    let craft = (all.iter(world)).find(|(own, ..)| own.0 == id);
    let (_, craft, systems) = craft.ok_or(Notice::CannotUse)?;
    let vehicle = catalog.vehicle(craft.class).ok_or(Notice::CannotUse)?;
    let body = craft.body;
    let mut pods: Vec<Ready<'_>> = catalog.pods_left(vehicle, systems).collect();
    if pods.is_empty() {
        return Err(Notice::CannotUse);
    }
    if let Some(from) = from {
        let far = |(hardpoint, _): &Ready<'_>| {
            let way = sub(hardpoint.record.enter_at?, from);
            Some(dot(way, way)).filter(|far| *far <= reach_m * reach_m)
        };
        pods.retain(|ready| far(ready).is_some());
        pods.sort_by(|a, b| {
            far(a)
                .partial_cmp(&far(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        pods.truncate(1);
        if pods.is_empty() {
            return Err(Notice::OutOfReach);
        }
    }
    let hulls = craft_spawn::hulls(world, &level);
    let found = pods.iter().find_map(|ready| {
        let place = way_out(&hulls, *ready, &body, speed_m_s)?;
        Some((*ready, place))
    });
    let ((hardpoint, pod), place) = found.ok_or(Notice::CannotUse)?;
    let craft = catalog.new_craft(pod, place, Medium::Vacuum, PartInstanceId::default);
    let number = world.resource_mut::<NextId>().take();
    let number = number.ok_or(Notice::CannotUse)?;
    crafts::put(&mut world.spawn(Id(number)), Some(&craft));
    let mut all = world.query::<(&Id, &mut CraftSystems)>();
    if let Some((_, mut systems)) = all.iter_mut(world).find(|(own, _)| own.0 == id) {
        let used = hardpoint.id;
        for part in systems
            .parts
            .iter_mut()
            .filter(|part| part.hardpoint == used)
        {
            part.integrity = 0;
        }
    }
    Ok(number)
}

/// Where the pod is right after its launch from the craft at `body`: the first place along
/// its way where it touches none of `hulls`. It flies away with `speed` metres per second.
fn way_out(
    hulls: &[Hull<'_>],
    (hardpoint, pod): Ready<'_>,
    body: &RigidState,
    speed: f32,
) -> Option<RigidState> {
    let record = &hardpoint.record;
    let rot = body.rot.after(turned(record.turn_deg));
    let out = rot.turn_f32([1.0, 0.0, 0.0]);
    let pushed = RigidState {
        vel: add(body.velocity_at(record.at), scale(out, speed)),
        ..RigidState::at(body.pos.past(body.rot.turn(record.at.map(f64::from)))?, rot)
    };
    (0..STEPS).find_map(|step| {
        let way = scale(out, step as f32 * STEP_M);
        let pos = pushed.pos.past(way.map(f64::from))?;
        let there = RigidState { pos, ..pushed };
        let hull = Hull::of(SimId(0), pod, &there);
        (!hulls.iter().any(|other| other.touches(&hull))).then_some(there)
    })
}

/// Puts the character `who`, who is in this cell, into the first seat of the craft `pod`.
pub(crate) fn put_in(world: &mut World, who: SimId, pod: SimId) {
    craft_seats::let_out(world, who);
    craft_seats::sit(world, who, (pod, 0));
}

/// Crafts that nobody needs any more are removed (`craft_stages::vehicle_systems`).
pub(super) fn break_up(world: &mut World) {
    if world.resource::<CellPhysics>().medium != Medium::Vacuum {
        return;
    }
    let msec = world.resource::<Clock>().msec;
    let level = world.resource::<Static>().0.clone();
    let insides = world.resource::<Insides>().clone();
    let mut all = world.query::<(
        &Id,
        &CraftBody,
        &mut CraftSystems,
        Option<&Seats>,
        Option<&Attached>,
    )>();
    let mut due: Vec<(SimId, bool)> = Vec::new();
    for (id, craft, mut systems, seats, on) in all.iter_mut(world) {
        let Some(vehicle) = level.vehicles().vehicle(craft.class) else {
            continue;
        };
        let Some(after) = vehicle.record.breaks_up_ms else {
            continue;
        };
        let is_out = vehicle.is_disabled(Some(&systems));
        let is_empty =
            !(seats.into_iter().flat_map(|seats| &seats.0)).any(|seat| seat.occupant.is_some());
        // A wreck that another craft holds stays there.
        let is_wreck = is_out && on.is_none() && !insides.has(id.0);
        if is_out && systems.spent_ms == CraftSystems::OLD_WRECK {
            continue;
        }
        let is_spent = is_wreck || vehicle.record.breaks_up_empty && is_empty;
        let spent_ms = match is_spent {
            true => systems.spent_ms.saturating_add(msec).min(after),
            false => 0,
        };
        if systems.spent_ms != spent_ms {
            systems.spent_ms = spent_ms;
        }
        if is_spent && spent_ms >= after {
            due.push((id.0, is_out));
        }
    }
    due.sort_unstable();
    for (id, is_wreck) in due {
        for who in craft_seats::seated(world, id) {
            match launch(world, id, None) {
                Ok(pod) => put_in(world, who, pod),
                Err(_) => break,
            }
        }
        let holds_another = is_wreck && {
            let mut held = world.query::<(&CraftBody, &Attached)>();
            held.iter(world).any(|(_, on)| on.parent == id)
        };
        if holds_another || !craft_seats::seated(world, id).is_empty() {
            continue;
        }
        let mut all = world.query::<(bevy_ecs::prelude::Entity, &Id)>();
        let entity = (all.iter(world)).find_map(|(entity, own)| (own.0 == id).then_some(entity));
        if let Some(entity) = entity {
            tell_of_end(world, (entity, id), is_wreck);
            super::craft_facts::forget(world, id);
            world.despawn(entity);
        }
    }
}

/// Tells the mods that a craft breaks up.
fn tell_of_end(
    world: &mut World,
    (entity, id): (bevy_ecs::prelude::Entity, SimId),
    is_wreck: bool,
) {
    if !world.resource::<CraftNews>().is_heard() {
        return;
    }
    let class = world.get::<CraftBody>(entity).map(|craft| craft.class);
    let systems = world.get::<CraftSystems>(entity).filter(|_| is_wreck);
    let by = systems.and_then(|systems| systems.felled_by);
    let level = world.resource::<Static>().0.clone();
    let vehicle = class.and_then(|class| level.vehicles().vehicle(class));
    if let Some(object) = vehicle.filter(|vehicle| vehicle.object.is_some()) {
        let told = craft_objects::ended(id, &object.name, craft_objects::End::Damage, by);
        world.resource_mut::<CraftNews>().tell(told);
        return;
    }
    let facts = [
        ("vehicle", vehicle.map_or("", |vehicle| &vehicle.name)),
        ("reason", if is_wreck { "wreck" } else { "empty" }),
    ];
    let actors = [Some(id.0), by.map(|by| by.0)];
    let told = Told::new(topics::VEHICLE_DESTROYED, actors, &facts);
    world.resource_mut::<CraftNews>().tell(told);
}
