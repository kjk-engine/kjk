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
//! action in space. Everybody in its seats leaves in the pods first.
//!
//! Who has no pod drifts in space ([`set_adrift`]). That is so for everybody who is left when a
//! wreck breaks up, and for a player who presses the key in a craft out of action. The character
//! sits in an object (`VehicleRecord::adrift`) until a ship takes it on board (`craft_objects`).
//!
//! The crew of a ship that is out of action leaves it too when no player is aboard. That is
//! an AI pilot, the crew in the seats that nobody sits in, and every character without a
//! player. One of them leaves after the other. A pod flies a little way off and waits there. A
//! pod whose passenger has no body is removed after a while, as if somebody had picked
//! it up. Only the authority does all of this.

use bevy_ecs::prelude::World;
use sim_core::events::topics;
use sim_core::math::{add, dot, normalize, scale, sub};
use sim_core::{Medium, PartInstanceId, SimId};
use sim_world::Id;
use sim_world::craft::{
    AttachSlot, Attached, CellPhysics, Choice, CraftBody, CraftPilot, CraftSystems, Order,
    Presence, RigidState, Seats, Tow, vehicle_buttons,
};
use sim_world::travel::Travel;
use vehicle_api::{ADRIFT, HardpointDef, VehicleCatalog, VehicleDef, turned};

use super::craft_around::Hull;
use super::craft_news::CraftNews;
use super::craft_seats::{self, Insides, Person};
use super::{Clock, Inputs, NextId, RuleBookRes, Static, craft_objects, craft_spawn, crafts};
use crate::events::Told;
use crate::input::{Seat, TickInput};
use crate::kept::KeepsQueries as _;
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
    let is_in_space = world.resource::<CellPhysics>().is_open_space();
    for person in leaving(world, &asking) {
        let on = person
            .on
            .filter(|on| matches!(on.slot, AttachSlot::Seat(_)));
        let (Some(seat), Some(on)) = (person.seat, on) else {
            continue;
        };
        let gone = match is_in_space && person.is_free() {
            true => launch(world, on.parent, None).map(|pod| put_in(world, person.id, pod)),
            false => Err(Notice::CannotUse),
        };
        let gone = gone.or_else(|notice| {
            let can = is_in_space
                && person.is_free()
                && notice != Notice::StaysAboard
                && is_wreck(world, on.parent);
            let adrift = can.then(|| set_adrift(world, person.id, on.parent));
            adrift.flatten().map(|_| ()).ok_or(notice)
        });
        if let Err(notice) = gone {
            world.resource_mut::<Notices>().0.push((seat, notice));
        }
    }
}

/// Whether the craft `id` is out of action.
fn is_wreck(world: &mut World, id: SimId) -> bool {
    let level = world.resource::<Static>().0.clone();
    let mut all = world.kept::<(&Id, &CraftBody, &CraftSystems)>();
    let craft = (all.iter(world)).find(|(own, ..)| own.0 == id);
    craft.is_some_and(|(_, craft, systems)| {
        let vehicle = level.vehicles().vehicle(craft.class);
        vehicle.is_some_and(|vehicle| vehicle.is_disabled(Some(systems)))
    })
}

/// The object that somebody becomes who leaves `vehicle` without a pod. There is none when the
/// records of the game have no such object.
fn adrift_from<'c>(
    catalog: &'c VehicleCatalog,
    vehicle: Option<&VehicleDef>,
) -> Option<&'c VehicleDef> {
    let own = vehicle.and_then(|vehicle| vehicle.record.adrift.as_deref());
    let name = own.unwrap_or(ADRIFT);
    let object = catalog.vehicle(sim_core::InternId::of(name))?;
    (object.object.is_some() && !object.seats.is_empty()).then_some(object)
}

/// The character `who` leaves its seat in the craft `ship` without a pod. It drifts away from the
/// middle of the craft in an object of its own, whose number is the answer. The craft has to be
/// in space. A seat without a record counts as one in the middle.
pub(super) fn set_adrift(world: &mut World, who: SimId, ship: SimId) -> Option<SimId> {
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let speed_m_s = (world.resource::<RuleBookRes>().0.vehicles.pods).adrift_m_s;
    let mut all = world.kept::<(&Id, &CraftBody, &Seats)>();
    let (_, craft, seats) = (all.iter(world)).find(|(id, ..)| id.0 == ship)?;
    let (body, vehicle) = (craft.body, catalog.vehicle(craft.class));
    let nth = (seats.0.iter()).position(|seat| seat.occupant == Some(who))?;
    let seat = vehicle.and_then(|vehicle| vehicle.seats.get(nth));
    let (at, facing_deg) = seat.map_or(([0.0; 3], 0.0), |seat| {
        (seat.record.at, seat.record.facing_deg)
    });
    let object = adrift_from(catalog, vehicle)?;
    let mut away = at;
    if normalize(&mut away) == 0.0 {
        // Somebody in the very middle goes up.
        away = [0.0, 0.0, 1.0];
    }
    let away = scale(body.rot.turn_f32(away), speed_m_s);
    let rot = body.rot.after(turned([facing_deg, 0.0, 0.0]));
    let pos = body.pos.past(body.rot.turn(at.map(f64::from)))?;
    let there = RigidState {
        vel: add(body.velocity_at(at), away),
        ..RigidState::at(pos, rot)
    };
    let craft = catalog.new_craft(object, there, Medium::Vacuum, PartInstanceId::default);
    let number = world.resource_mut::<NextId>().take()?;
    crafts::put(&mut world.spawn(Id(number)), Some(&craft));
    put_in(world, who, number);
    Some(number)
}

/// A pod that a craft still has: its place, and the vehicle that it becomes.
type Ready<'c> = (&'c HardpointDef, &'c VehicleDef);

/// Launches an escape pod of the craft `id`, and returns its number. `from` is the place of
/// a character inside of the craft, in metres from its middle. The nearest pod in reach is
/// launched then, and otherwise the first one with a free way. No pod leaves a craft that is on
/// its way between space and an area, because the area takes only the craft itself.
///
/// The craft has to be in space. Whoever asks makes sure of that, because a cell that was just
/// loaded knows its own [`CellPhysics`] only from its first tick on.
pub(crate) fn launch(
    world: &mut World,
    id: SimId,
    from: Option<[f32; 3]>,
) -> Result<SimId, Notice> {
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let book = &world.resource::<RuleBookRes>().0;
    let (speed_m_s, reach_m) = (book.vehicles.pods.speed_m_s, book.vehicles.seats.reach_m);
    let mut all = world.kept::<(&Id, &CraftBody, &CraftSystems, Option<&Travel>)>();
    let craft = (all.iter(world)).find(|(own, ..)| own.0 == id);
    let (_, craft, systems, travel) = craft.ok_or(Notice::CannotUse)?;
    if matches!(travel, Some(Travel::Descent(_))) {
        return Err(Notice::StaysAboard);
    }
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
    let mut all = world.kept::<(&Id, &mut CraftSystems)>();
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
    vacate(world, who);
    craft_seats::let_out(world, who);
    craft_seats::sit(world, who, (pod, 0), true);
}

/// The character `who` leaves its seat for a pod. Nobody without a body took over its work, so
/// this member of the crew counts as gone.
fn vacate(world: &mut World, who: SimId) {
    let level = world.resource::<Static>().0.clone();
    let mut all = world.kept::<(
        &CraftBody,
        &mut CraftSystems,
        &Seats,
        bevy_ecs::prelude::Has<CraftPilot>,
    )>();
    for (craft, mut systems, seats, has_pilot) in all.iter_mut(world) {
        let own = (seats.0.iter()).position(|seat| seat.occupant == Some(who));
        let Some((nth, vehicle)) = own.zip(level.vehicles().vehicle(craft.class)) else {
            continue;
        };
        // A saved game can have seats that the record does not have any more.
        let Some(own) = vehicle.seats.get(nth) else {
            return;
        };
        let mut all = vehicle.seats.iter().zip(&seats.0).enumerate();
        let has_other =
            all.any(|(at, (seat, state))| at != nth && state.occupant.is_some() && seat.steers());
        let was_pilot = has_pilot && own.steers() && !has_other;
        let had_crew = own.crew(&seats.0[nth]).is_some();
        let gone = u8::from(was_pilot) + u8::from(had_crew);
        if gone > 0 {
            systems.crew_gone = systems.crew_gone.saturating_add(gone);
        }
        return;
    }
}

/// Who leaves a wreck next.
#[derive(Clone, Copy)]
enum Leaver {
    /// This character.
    Body(SimId),
    /// Somebody of the crew who has no body.
    Name,
}

/// A wreck whose crew can leave.
struct Abandoned {
    id: SimId,
    /// The characters in its seats, by the order of the seats.
    seated: Vec<SimId>,
    /// Whether somebody of the crew without a body is still aboard.
    has_more: bool,
    pilot: Option<CraftPilot>,
}

/// The crews of ships that are out of action leave them (`craft_stages::vehicle_systems`).
pub(super) fn crews_leave(world: &mut World) {
    if !world.resource::<CellPhysics>().is_open_space() {
        return;
    }
    let every_ms = (world
        .resource::<RuleBookRes>()
        .0
        .vehicles
        .pods
        .crew_every_ms)
        .max(1);
    let clock = world.resource::<Clock>();
    let (now_ms, msec) = (clock.time_ms, u64::from(clock.msec));
    // Every wreck has a time of its own, so that not all crews leave in the same tick.
    let is_due = |id: SimId| {
        let now = now_ms + u64::from(id.0) * 397;
        now / every_ms != now.saturating_sub(msec) / every_ms
    };
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let mut wrecks = abandoned(world, catalog, is_due);
    if wrecks.is_empty() {
        return;
    }
    wrecks.sort_unstable_by_key(|wreck| wreck.id);
    let people = craft_seats::people(world);
    for wreck in wrecks {
        let of = |who: SimId| people.iter().find(|person| person.id == who);
        let has_player = |who: &SimId| of(*who).is_some_and(|person| person.seat.is_some());
        if wreck.seated.iter().any(has_player) {
            continue;
        }
        let leaver = match wreck.seated.first() {
            Some(who) => Leaver::Body(*who),
            None if wreck.has_more => Leaver::Name,
            None => continue,
        };
        // Without a free way somebody tries it again later.
        let Ok(pod) = launch(world, wreck.id, None) else {
            continue;
        };
        let (faction, party) = match leaver {
            Leaver::Body(who) => {
                put_in(world, who, pod);
                of(who).map_or((None, false), |person| person.stands_with())
            }
            Leaver::Name => {
                let mut all = world.kept::<(&Id, &mut CraftSystems)>();
                if let Some((_, mut systems)) = all.iter_mut(world).find(|(id, _)| id.0 == wreck.id)
                {
                    systems.crew_gone = systems.crew_gone.saturating_add(1);
                }
                (None, false)
            }
        };
        let side = wreck.pilot.map_or((faction, party), |pilot| {
            (Some(pilot.faction), pilot.party || party)
        });
        steer_away(world, catalog, pod, (wreck.pilot, side));
    }
}

/// The wrecks of the cell that have a pod and somebody who can leave now.
fn abandoned(
    world: &mut World,
    catalog: &vehicle_api::VehicleCatalog,
    is_due: impl Fn(SimId) -> bool,
) -> Vec<Abandoned> {
    let insides = world.resource::<Insides>().clone();
    let mut all = world.kept::<(
        &Id,
        &CraftBody,
        &mut CraftSystems,
        Option<&Seats>,
        Option<&CraftPilot>,
        Option<&Attached>,
    )>();
    let mut found = Vec::new();
    for (id, craft, mut systems, seats, pilot, on) in all.iter_mut(world) {
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        if !vehicle.is_disabled(Some(&systems)) {
            // A ship that works again has a new crew.
            if systems.crew_gone != 0 {
                systems.crew_gone = 0;
            }
            continue;
        }
        // The crew of an old wreck left it long ago. A wreck that another ship holds is
        // boarded, and somebody inside of a ship has to find the way out on foot.
        let stays = systems.spent_ms == CraftSystems::OLD_WRECK
            || on.is_some()
            || insides.has(id.0)
            || !is_due(id.0);
        if stays || catalog.pods_left(vehicle, &systems).next().is_none() {
            continue;
        }
        let states = seats.map_or(&[][..], |seats| &seats.0);
        let is_away = |seat: &sim_world::craft::SeatState| seat.player != Presence::Never;
        if states.iter().any(is_away) {
            continue;
        }
        let steered = seats.is_some_and(|seats| vehicle.steering(seats).is_some());
        let crew = (vehicle.seats.iter().zip(states))
            .filter(|(seat, state)| state.occupant.is_none() && seat.crew(state).is_some())
            .count()
            + usize::from(pilot.is_some() && !steered);
        found.push(Abandoned {
            id: id.0,
            seated: states.iter().filter_map(|state| state.occupant).collect(),
            has_more: crew > usize::from(systems.crew_gone),
            pilot: pilot.copied(),
        });
    }
    found
}

/// The new pod `pod` flies a little way off by itself and waits there. It attacks nobody.
fn steer_away(
    world: &mut World,
    catalog: &vehicle_api::VehicleCatalog,
    pod: SimId,
    (of_wreck, (faction, party)): (Option<CraftPilot>, (Option<u8>, bool)),
) {
    let far_m = world.resource::<RuleBookRes>().0.vehicles.pods.away_m;
    let mut all = world.kept::<(bevy_ecs::prelude::Entity, &Id, &CraftBody)>();
    let found = (all.iter(world)).find(|(_, id, _)| id.0 == pod);
    let Some((entity, _, craft)) = found else {
        return;
    };
    let own = (catalog.vehicle(craft.class))
        .and_then(|vehicle| vehicle.record.autopilot.as_deref())
        .map(sim_core::InternId::of);
    let Some(skill) = own.or(of_wreck.map(|pilot| pilot.skill)) else {
        return;
    };
    let out = craft.body.rot.turn([f64::from(far_m), 0.0, 0.0]);
    let place = craft.body.pos.past(out).unwrap_or(craft.body.pos);
    let faction = super::craft_spawn::faction_or_neutral(faction);
    let pilot = CraftPilot {
        party,
        order: Order::Hold(place),
        choice: Choice::Surrender,
        ..CraftPilot::new(skill, faction)
    };
    world.entity_mut(entity).insert(pilot);
}

/// Crafts that nobody needs any more are removed (`craft_stages::vehicle_systems`).
pub(super) fn break_up(world: &mut World) {
    if !world.resource::<CellPhysics>().is_open_space() {
        return;
    }
    let msec = world.resource::<Clock>().msec;
    let adrift_ms = world
        .resource::<RuleBookRes>()
        .0
        .vehicles
        .pods
        .crew_adrift_ms;
    let level = world.resource::<Static>().0.clone();
    let insides = world.resource::<Insides>().clone();
    let mut lines = world.kept::<&Tow>();
    let towed: Vec<SimId> = lines.iter(world).map(|tow| tow.craft).collect();
    let mut all = world.kept::<(
        &Id,
        &CraftBody,
        &mut CraftSystems,
        Option<&Seats>,
        Option<&Attached>,
        Option<&CraftPilot>,
        Option<&Travel>,
    )>();
    let mut due: Vec<(SimId, bool)> = Vec::new();
    for (id, craft, mut systems, seats, on, pilot, travel) in all.iter_mut(world) {
        let Some(vehicle) = level.vehicles().vehicle(craft.class) else {
            continue;
        };
        let Some(after) = vehicle.record.breaks_up_ms else {
            continue;
        };
        let is_out = vehicle.is_disabled(Some(&systems));
        let is_empty =
            !(seats.into_iter().flat_map(|seats| &seats.0)).any(|seat| seat.occupant.is_some());
        // Somebody without a body is in a pod that flies by itself.
        let after = match !is_out && is_empty && pilot.is_some() {
            true => after.max(adrift_ms),
            false => after,
        };
        // A wreck that another craft holds or tows stays there.
        let is_held = on.is_some() || towed.contains(&id.0);
        if is_out && systems.spent_ms == CraftSystems::OLD_WRECK {
            continue;
        }
        // Somebody can still be inside of a ship whose seats are all empty. A ship that is landing
        // or taking off cannot leave anybody behind.
        let stays = insides.has(id.0) || matches!(travel, Some(Travel::Descent(_)));
        let is_wreck = is_out && !is_held;
        let is_spent = !stays && (is_wreck || vehicle.record.breaks_up_empty && is_empty);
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
                Err(_) if set_adrift(world, who, id).is_some() => {}
                Err(_) => break,
            }
        }
        let holds_another = is_wreck && {
            let mut held = world.kept::<(&CraftBody, &Attached)>();
            held.iter(world).any(|(_, on)| on.parent == id)
        };
        if holds_another || !craft_seats::seated(world, id).is_empty() {
            continue;
        }
        let mut all = world.kept::<(bevy_ecs::prelude::Entity, &Id)>();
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
