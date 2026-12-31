//! How characters get into the seats of vehicles and out of them.
//!
//! Only the authority decides this. A character in a seat has the component
//! [`Attached`], and the seat has the character's number ([`Seats`]). This stage
//! keeps the two in step: nobody stays in the seat of a vehicle that is gone, and
//! no seat stays taken by a character that is gone, has died or was knocked out.
//!
//! The seats of a craft with an inside of its own ([`Insides`]) are different.
//! Who stands up from one stands in the cell inside of the craft, and who wants to
//! sit down comes from there. Two cells take part in that, so the universe does
//! it before the cells step (`universe_aboard`). It uses the second half of this
//! file.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy_ecs::prelude::{Entity, Resource, With, Without, World};
use collision::{CollisionWorld, Contents, Extents, Shape, UNIT};
use script_ncs::vm::ObjectId;
use sim_core::craft::ActionSeat;
use sim_core::math::{Vec3, add, dot, scale, sub};
use sim_core::{CellId, InternId, Medium, SimId};
use sim_world::Id;
use sim_world::craft::{
    AttachSlot, Attached, CellPhysics, CraftBody, CraftSystems, MAX_SEATS, RigidState, SeatState,
    Seats, vehicle_buttons,
};
use vehicle_api::{SeatDef, VehicleDef};

use super::craft_around::Hull;
use super::scripts::Scripts;
use super::{
    Avatar, Fighting, Inputs, Object, Player, PlayerSheet, RuleBookRes, Static, Talking,
    mod_factions,
};
use crate::action::{Action, CraftOrder};
use crate::combat::Relation;
use crate::combat::Sheath;
use crate::input::{Seat, buttons};
use crate::kept::KeepsQueries as _;
use crate::module::Side;
use crate::motion::{self, Anim};
use crate::notice::{Notice, Notices};
use crate::script::mods::{Refusal, refusals};
use crate::script::vehicles::SeatAsk;
use crate::world::Level;

/// How far under an exit the ground is looked for. A character that finds none
/// falls.
const DROP_M: f32 = 3.0;

/// How far from its seat a character is at most that the universe has put there.
const AT_SEAT_M: f32 = 0.1;

/// The crafts that have an inside of their own, which is another cell. The
/// universe says it before each tick, so no snapshot has it.
#[derive(Debug, Clone, Default, Resource)]
pub(crate) struct Insides {
    crafts: Option<Arc<BTreeSet<SimId>>>,
    /// The cells inside of crafts that a player walks about in, each with its craft.
    walked: Option<Arc<BTreeMap<CellId, SimId>>>,
    /// The cell itself is inside of a craft.
    is_inside: bool,
}

impl Insides {
    /// The `crafts` with an inside, and the cells of those that a player walks about in. A list
    /// without any craft needs no memory, because every rewind of a client makes one.
    pub fn new(crafts: BTreeSet<SimId>, walked: BTreeMap<CellId, SimId>) -> Self {
        Self {
            crafts: (!crafts.is_empty()).then(|| Arc::new(crafts)),
            walked: (!walked.is_empty()).then(|| Arc::new(walked)),
            is_inside: false,
        }
    }

    /// The same for a cell that is inside of a craft itself, or that is not.
    pub fn seen_from(&self, is_inside: bool) -> Self {
        Self {
            is_inside,
            ..self.clone()
        }
    }

    pub fn has(&self, craft: SimId) -> bool {
        (self.crafts.as_ref()).is_some_and(|crafts| crafts.contains(&craft))
    }

    /// Whether a player walks about inside of `craft`.
    pub fn is_walked(&self, craft: SimId) -> bool {
        (self.walked.as_ref()).is_some_and(|cells| cells.values().any(|own| *own == craft))
    }

    /// The craft that a player in the cell `cell` walks about in.
    pub fn around(&self, cell: CellId) -> Option<SimId> {
        self.walked.as_ref()?.get(&cell).copied()
    }

    pub fn crafts(&self) -> impl Iterator<Item = SimId> {
        self.crafts.iter().flat_map(|crafts| crafts.iter().copied())
    }

    /// Whether this cell is inside of a craft.
    pub fn is_inside(&self) -> bool {
        self.is_inside
    }
}

/// The players whose clients do not have this cell yet, although their ship is in it. The
/// universe says it before each tick, so no snapshot has it. What they press does not count for
/// the ship.
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct Late(pub BTreeSet<Seat>);

/// A character that sits in a seat or wants to.
#[derive(Clone, Copy)]
pub(crate) struct Person {
    entity: Entity,
    pub id: SimId,
    /// The player who moves the character now.
    pub seat: Option<Seat>,
    /// Alive, and not knocked out.
    pub able: bool,
    /// Holds somebody in a finisher, or is held in one.
    grapples: bool,
    talks: bool,
    /// In units of the sim.
    origin: Vec3,
    used_before: bool,
    /// The key for the escape pod was down in the tick before.
    pub ejects_before: bool,
    pub on: Option<Attached>,
    /// Whom the character stands with.
    pub(super) side: Side,
}

impl Person {
    /// Whether nothing keeps the character from getting into a vehicle.
    pub fn is_free(&self) -> bool {
        self.able && !self.grapples && !self.talks
    }

    /// The faction of the character, and whether it is in the party.
    pub fn stands_with(&self) -> (Option<u8>, bool) {
        (Some(self.side.faction), self.side.party)
    }

    /// Where the character is, in metres.
    pub fn at(&self) -> Vec3 {
        scale(self.origin, UNIT)
    }
}

/// A vehicle with seats.
pub(super) struct Vehicle {
    entity: Entity,
    id: SimId,
    craft: CraftBody,
    seats: Seats,
    /// It is out of action.
    is_out: bool,
    /// A creature that carries riders stands with somebody too.
    creature: Option<Side>,
}

/// Whether `vehicle` is a creature that fights `person`. Nobody rides such a
/// creature.
fn is_enemy(world: &World, vehicle: &Vehicle, person: &Person) -> bool {
    let Some(creature) = vehicle.creature else {
        return false;
    };
    let level = &world.resource::<Static>().0;
    let standing = level.standing(&world.resource::<Scripts>().state.reputation);
    crate::module::relation(standing, creature, person.side) == Relation::Hostile
}

/// `Stage::InputVehicleSeats`: entering, leaving and changing seats.
///
/// - `Action::EnterSeat` puts the player's character into a free seat within
///   `vehicles.seats.reach_m` of it. A character that sits in the same vehicle
///   already changes to that seat from anywhere in it. A seat with a faction takes only
///   members of it. The script of a seat with a check is asked later in the tick, and then the
///   character sits down ([`let_in`]).
/// - A press of the use key leaves the seat. When the seat has an animation for that, the
///   character is out at its end ([`gets_up`]). In the meantime the seat controls nothing, as
///   while somebody gets in.
/// - A character that is dead or knocked out falls out of its seat. In open space it stays there,
///   and nobody else gets the seat.
/// - A creature that becomes the enemy of its rider throws the rider off.
/// - The key for the escape pod leaves a craft in space (`craft_pods`).
/// - `CraftOrder::Crew` sends a companion to a seat or out of one ([`send`]). When the last
///   player leaves a vehicle, the companions get out too.
/// - `CraftOrder::Part` changes a part at a workshop (`craft_repairs`).
///
/// Nobody leaves a craft with an inside here, except in an escape pod.
pub(super) fn vehicle_seats(world: &mut World) {
    super::craft_news::look(world);
    super::craft_squads::fly_on(world);
    super::craft_mounts::saddle(world);
    fit_the_seats(world);
    super::craft_pods::from_seats(world);
    let mut people = people(world);
    let mut vehicles = vehicles(world);
    free_the_lost(world, &mut people, &mut vehicles);
    super::craft_minds::man_the_seats(world, &people, &vehicles);
    let pressed: Vec<Seat> = (world.resource::<Inputs>().0.iter())
        .filter(|(_, command)| command.buttons & buttons::USE != 0)
        .map(|(seat, _)| seat)
        .collect();
    let asked: Vec<(Seat, SimId, u8)> = (world.resource::<Inputs>().0.actions().iter())
        .filter_map(|(seat, action)| match action {
            Action::EnterSeat { vehicle, seat: nth } => Some((*seat, *vehicle, *nth)),
            _ => None,
        })
        .collect();
    let insides = world.resource::<Insides>().clone();
    for at in 0..people.len() {
        let person = people[at];
        let Some(on) = (person.on).filter(|on| on.slot.seat().is_some()) else {
            continue;
        };
        let is_remote = matches!(on.slot, AttachSlot::Remote(_));
        if insides.has(on.parent) && !is_remote {
            continue;
        }
        let is_lost = is_remote && !is_in_range(world, &person, on, &vehicles);
        if let Some(seat) = person.seat.filter(|_| is_lost) {
            let notices = &mut world.resource_mut::<Notices>().0;
            notices.push((seat, Notice::OutOfReach));
        }
        let leaves =
            (person.seat).is_some_and(|seat| pressed.contains(&seat) && !person.used_before);
        // Who changes the seat in this tick does not leave the vehicle.
        let stays = asked.iter().any(|(seat, ..)| person.seat == Some(*seat));
        let falls = !person.able
            || is_lost
            || (vehicles.iter())
                .any(|vehicle| vehicle.id == on.parent && is_enemy(world, vehicle, &person));
        if falls || gets_up(world, &people, at, &mut vehicles, leaves && !stays) {
            leave(world, &mut people, at, &mut vehicles, falls);
            if person.seat.is_some() && people[at].on.is_none() {
                companions_follow(world, &mut people, &mut vehicles, on.parent);
            }
        }
    }
    for (seat, vehicle, nth) in asked {
        let Some(at) = people.iter().position(|person| person.seat == Some(seat)) else {
            continue;
        };
        // The universe has asked already for somebody who comes from the room of a ship.
        let asks = &world.resource::<Scripts>().seat_asks;
        if asks.iter().any(|ask| ask.who == people[at].id) {
            continue;
        }
        if let Err(notice) = enter(world, &mut people, at, &mut vehicles, (vehicle, nth)) {
            world.resource_mut::<Notices>().0.push((seat, notice));
        }
    }
    let told: Vec<(Seat, SimId, Option<InternId>)> =
        crew_orders(world.resource::<Inputs>().0.actions()).collect();
    for (seat, who, place) in told {
        if let Err(notice) = send(world, (&mut people, &mut vehicles), seat, (who, place)) {
            world.resource_mut::<Notices>().0.push((seat, notice));
        }
    }
    super::craft_repairs::trade(world, &people);
}

/// Whether `person`, who has the seat `on` from a distance, is still close enough to the craft,
/// and the craft still works.
fn is_in_range(world: &World, person: &Person, on: Attached, vehicles: &[Vehicle]) -> bool {
    let level = &world.resource::<Static>().0;
    let vehicle = vehicles.iter().find(|vehicle| vehicle.id == on.parent);
    vehicle.is_some_and(|vehicle| {
        let def = level.vehicles().vehicle(vehicle.craft.class);
        def.zip(on.slot.seat()).is_some_and(|(def, nth)| {
            !vehicle.is_out && def.in_reach(usize::from(nth), &vehicle.craft.body, person.at(), 0.0)
        })
    })
}

/// The orders of the players to their companions: who gives it, to whom, and for which seat.
pub(crate) fn crew_orders(
    actions: &[(Seat, Action)],
) -> impl Iterator<Item = (Seat, SimId, Option<InternId>)> {
    actions
        .iter()
        .filter_map(|(seat, action)| match action.bare() {
            Action::OrderCraft(CraftOrder::Crew { who, seat: place }) => {
                Some((*seat, *who, *place))
            }
            _ => None,
        })
}

/// The companions get out of the vehicle `craft` when no player is in it any more. Those who
/// were on their way to it stay on foot.
fn companions_follow(
    world: &mut World,
    people: &mut [Person],
    vehicles: &mut [Vehicle],
    craft: SimId,
) {
    let is_in = |person: &Person| person.on.is_some_and(|on| on.parent == craft);
    if (people.iter()).any(|person| person.seat.is_some() && is_in(person)) {
        return;
    }
    for at in 0..people.len() {
        let person = people[at];
        if person.seat.is_some() || !person.side.party {
            continue;
        }
        let state = &mut world.resource_mut::<Scripts>().state;
        state.forget_seat(ObjectId(person.id.0), Some(ObjectId(craft.0)));
        // A companion who is just getting in turns around at once.
        let mut seats = vehicles.iter().flat_map(|vehicle| &vehicle.seats.0);
        let gets_in = seats.any(|seat| {
            seat.occupant == Some(person.id) && seat.is_busy() && seat.leaving.is_none()
        });
        if is_in(&person) && (gets_in || gets_up(world, people, at, vehicles, true)) {
            leave(world, people, at, vehicles, false);
        }
    }
}

/// Whether the player `seat` can tell `person` where to sit. The first player commands the
/// companions whom nobody plays.
pub(crate) fn commands(seat: Seat, person: &Person) -> Result<(), Notice> {
    if let Some(by) = person.seat {
        return Err(Notice::NotYours { by: Some(by) });
    }
    let is_companion = person.side.party && person.is_free();
    match is_companion && seat == super::LEADER_SEAT {
        true => Ok(()),
        false => Err(Notice::CannotUse),
    }
}

/// The number of the seat `place` of `vehicle`. A companion never gets the seat of the pilot.
fn seat_for_companion(level: &super::Level, vehicle: &Vehicle, place: InternId) -> Option<u8> {
    let def = level.vehicles().vehicle(vehicle.craft.class)?;
    let is_it = |seat: &vehicle_api::SeatDef| InternId::of(&seat.name) == place;
    let nth = def.seats.iter().position(is_it);
    u8::try_from(nth.filter(|nth| def.pilot_seat() != Some(*nth))?).ok()
}

/// The number of the seat `place` of the craft in which the player `seat` sits, and that craft.
fn seat_of_order(
    world: &World,
    (people, vehicles): (&[Person], &[Vehicle]),
    seat: Seat,
    place: InternId,
) -> Option<(SimId, u8)> {
    let own = people.iter().find(|person| person.seat == Some(seat))?.on?;
    let vehicle = vehicles.iter().find(|vehicle| vehicle.id == own.parent)?;
    let nth = seat_for_companion(&world.resource::<Static>().0, vehicle, place)?;
    Some((vehicle.id, nth))
}

/// The player `seat` tells the companion `who` to take the seat `place` of the player's
/// vehicle, or to get out of the vehicle that the companion sits in. Somebody who is too far away
/// walks to the seat first. The universe does this in a craft with an inside
/// (`universe_aboard`).
fn send(
    world: &mut World,
    (people, vehicles): (&mut [Person], &mut [Vehicle]),
    seat: Seat,
    (who, place): (SimId, Option<InternId>),
) -> Result<(), Notice> {
    let insides = world.resource::<Insides>().clone();
    let at = people.iter().position(|person| person.id == who);
    let Some(at) = at else {
        // Somebody in the inside of the ship is in another cell.
        let own = people.iter().find(|person| person.seat == Some(seat));
        let own = own.and_then(|person| person.on);
        let is_inside = own.is_some_and(|on| insides.has(on.parent));
        return is_inside.then_some(()).ok_or(Notice::CannotUse);
    };
    commands(seat, &people[at])?;
    if people[at].on.is_some_and(|on| insides.has(on.parent)) {
        return Ok(());
    }
    let to = match place {
        Some(place) => {
            let to = seat_of_order(world, (people, vehicles), seat, place);
            Some((to.ok_or(Notice::CannotUse)?, place))
        }
        None => None,
    };
    let state = &mut world.resource_mut::<Scripts>().state;
    state.forget_seat(ObjectId(who.0), None);
    let sits_in = people[at].on.map(|on| on.parent);
    if sits_in.is_some() && to.is_none() {
        if gets_up(world, people, at, vehicles, true) {
            leave(world, people, at, vehicles, false);
        }
        let mut seats = vehicles.iter().flat_map(|vehicle| &vehicle.seats.0);
        let gets_out = seats.any(|seat| seat.occupant == Some(who) && seat.leaving.is_some());
        return match people[at].on.is_none() || gets_out {
            true => Ok(()),
            false => Err(Notice::CannotUse),
        };
    }
    if sits_in.is_some() && sits_in != to.map(|((craft, _), _)| craft) {
        leave(world, people, at, vehicles, false);
        if people[at].on.is_some() {
            return Err(Notice::CannotUse);
        }
    }
    let Some(((craft, nth), place)) = to else {
        return Ok(());
    };
    match seat_for(world, &people[at], vehicles, (craft, nth), None) {
        Ok(taken) => {
            take_or_ask(world, people, at, vehicles, (taken, Some(seat)));
            Ok(())
        }
        Err(Notice::OutOfReach) if !insides.has(craft) => {
            let walk = crate::script::actions::Action::EnterSeat {
                vehicle: ObjectId(craft.0),
                seat: place,
                run: true,
            };
            let state = &mut world.resource_mut::<Scripts>().state;
            state.queue(ObjectId(who.0), walk);
            Ok(())
        }
        Err(notice) => Err(notice),
    }
}

/// Whether the character `who` can act. `None` when no such character is in this cell.
pub(super) fn is_able(world: &mut World, who: SimId) -> Option<bool> {
    let person = people(world).into_iter().find(|person| person.id == who);
    person.map(|person| person.able)
}

pub(super) fn people(world: &mut World) -> Vec<Person> {
    let lent = super::lent(&world.resource::<Scripts>().state.party);
    let talks = |world: &World, id: SimId| {
        let talking = world.resource::<Talking>();
        talking.0.holding(ObjectId(id.0)).is_some()
    };
    let mut rows = world.kept::<(
        Entity,
        &Id,
        Option<&Avatar>,
        &Player,
        &Fighting,
        Option<&Attached>,
        (Option<&PlayerSheet>, Option<&Object>),
    )>();
    let mut people: Vec<Person> = (rows.iter(world))
        .map(|(entity, id, avatar, player, fighting, on, own)| Person {
            entity,
            id: id.0,
            seat: super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent),
            able: fighting.0.alive(),
            grapples: fighting.0.is_held(),
            talks: talks(world, id.0),
            origin: player.0.origin,
            used_before: fighting.0.last_command.buttons & buttons::USE != 0,
            ejects_before: fighting.0.last_command.extra & u64::from(vehicle_buttons::EJECT) != 0,
            on: on.copied(),
            side: super::side_of(id.0, avatar, &fighting.0, &super::sheet_of(own.0, own.1)),
        })
        .collect();
    people.sort_unstable_by_key(|person| person.id);
    people
}

fn vehicles(world: &mut World) -> Vec<Vehicle> {
    let level = world.resource::<Static>().0.clone();
    let is_out = |craft: &CraftBody, systems: Option<&CraftSystems>| {
        let def = level.vehicles().vehicle(craft.class);
        def.is_some_and(|def| def.is_disabled(systems))
    };
    let mut rows = world.kept::<(
        Entity,
        &Id,
        &CraftBody,
        &Seats,
        Option<&CraftSystems>,
        Option<&Fighting>,
        Option<&Object>,
    )>();
    let mut vehicles: Vec<Vehicle> = (rows.iter(world))
        .map(
            |(entity, id, craft, seats, systems, fighting, object)| Vehicle {
                entity,
                id: id.0,
                craft: *craft,
                seats: seats.clone(),
                is_out: is_out(craft, systems),
                creature: fighting.map(|fighting| {
                    let sheet = super::sheet_of(None, object);
                    super::side_of(id.0, None, &fighting.0, &sheet)
                }),
            },
        )
        .collect();
    vehicles.sort_unstable_by_key(|vehicle| vehicle.id);
    vehicles
}

/// The seats of `entity`. A craft that never had seats has none.
fn seats_of(world: &World, entity: Entity) -> Seats {
    let seats = world.get::<Seats>(entity).cloned();
    seats.unwrap_or_else(Seats::default)
}

/// Gives every craft as many seats as its record has. A saved game can have more or fewer of them,
/// when a mod was changed or taken away since then. Nobody could get out of a seat without a
/// record, because only the record has its exits.
fn fit_the_seats(world: &mut World) {
    let level = world.resource::<Static>().0.clone();
    let catalog = level.vehicles();
    let mut all = world.kept::<(Entity, &Id, &CraftBody, Option<&Seats>)>();
    let mut changed: Vec<(SimId, Entity, InternId, usize)> = (all.iter(world))
        .filter(|(_, _, craft, _)| catalog.mount(craft.class).is_none())
        .filter_map(|(entity, id, craft, seats)| {
            let def = catalog.vehicle(craft.class);
            let wanted = def.map_or(0, |def| def.seats.len());
            let has = seats.map_or(0, |seats| seats.0.len());
            (has != wanted).then_some((id.0, entity, craft.class, wanted))
        })
        .collect();
    changed.sort_unstable_by_key(|(id, ..)| *id);
    let aim = |class, nth| (catalog.vehicle(class)).map_or([0; 2], |def| def.first_aim(nth));
    for (id, entity, class, wanted) in changed {
        let seats = seats_of(world, entity);
        for (nth, seat) in seats.0.iter().enumerate().skip(wanted) {
            if let (Some(who), Ok(nth)) = (seat.occupant, u8::try_from(nth)) {
                seat_again(world, who, (id, nth));
            }
        }
        let mut seats = seats_of(world, entity);
        seats.0.truncate(wanted);
        let new = (seats.0.len()..wanted).map(|nth| SeatState {
            aim: aim(class, nth),
            ..SeatState::default()
        });
        seats.0.extend(new.collect::<Vec<SeatState>>());
        match wanted {
            0 => world.entity_mut(entity).remove::<Seats>(),
            _ => world.entity_mut(entity).insert(seats),
        };
    }
}

/// The seat `old` of `craft`, in which the character `who` sits, has no record any more. The
/// character takes a free seat of the craft. Without one, it drifts in space, or it stands beside
/// the craft on the ground.
fn seat_again(world: &mut World, who: SimId, (craft, old): (SimId, u8)) {
    let mut people = people(world);
    let mut vehicles = vehicles(world);
    let at = people.iter().position(|person| {
        let on = person.on.filter(|on| on.parent == craft);
        person.id == who && on.is_some_and(|on| on.slot.seat() == Some(old))
    });
    let vehicle = vehicles.iter().find(|vehicle| vehicle.id == craft);
    // `free_the_lost` empties the seat of somebody who is not here.
    let (Some(at), Some(vehicle)) = (at, vehicle) else {
        return;
    };
    let is_aboard = (people[at].on).is_some_and(|on| matches!(on.slot, AttachSlot::Seat(_)));
    let level = world.resource::<Static>().0.clone();
    let def = level.vehicles().vehicle(vehicle.craft.class);
    let seats = def.map_or(&[][..], |def| &def.seats);
    let free = (seats.iter().zip(&vehicle.seats.0)).position(|(seat, state)| {
        let is_open = !seat.is_remote() && !seat.is_locked(state) && seat.entry_check().is_none();
        is_open && state.occupant.is_none()
    });
    if let Some(nth) = free.and_then(|nth| u8::try_from(nth).ok())
        && is_aboard
    {
        let_out(world, who);
        sit(world, who, (craft, nth), true);
        return;
    }
    let is_in_space = world.resource::<CellPhysics>().is_open_space();
    if is_aboard && is_in_space && super::craft_pods::set_adrift(world, who, craft).is_some() {
        return;
    }
    leave(world, &mut people, at, &mut vehicles, true);
}

/// Empties the seats whose characters are gone, and lets go of the characters
/// whose vehicle or seat is gone. Those stay where they are.
fn free_the_lost(world: &mut World, people: &mut [Person], vehicles: &mut [Vehicle]) {
    for person in people.iter_mut() {
        let Some(on) = person.on else { continue };
        let Some(nth) = on.slot.seat() else {
            continue;
        };
        let sits = (vehicles.iter())
            .find(|vehicle| vehicle.id == on.parent)
            .and_then(|vehicle| vehicle.seats.0.get(usize::from(nth)))
            .is_some_and(|seat| seat.occupant == Some(person.id));
        if !sits {
            person.on = None;
            world.entity_mut(person.entity).remove::<Attached>();
        }
    }
    for vehicle in vehicles {
        let mut changed = false;
        for (nth, seat) in vehicle.seats.0.iter_mut().enumerate().take(MAX_SEATS) {
            let Some(who) = seat.occupant else { continue };
            let own = Some(nth as u8);
            let sits = (people.iter()).any(|person| {
                person.id == who
                    && (person.on)
                        .is_some_and(|on| on.parent == vehicle.id && on.slot.seat() == own)
            });
            if !sits {
                seat.seat(None, 0);
                changed = true;
            }
        }
        if changed {
            put_seats(world, vehicle);
        }
    }
}

fn put_seats(world: &mut World, vehicle: &Vehicle) {
    world
        .entity_mut(vehicle.entity)
        .insert(vehicle.seats.clone());
}

/// Whether `person` can sit down in the seat `nth` of `vehicle`. The answer is
/// which of the vehicles that is, and how the person is attached to it then.
/// `body` is where the vehicle is as the person sees it.
fn seat_for(
    world: &World,
    person: &Person,
    vehicles: &[Vehicle],
    (vehicle, nth): (SimId, u8),
    body: Option<&RigidState>,
) -> Result<(usize, Attached), Notice> {
    let (which, on) =
        free_seat(world, person, vehicles, (vehicle, nth)).ok_or(Notice::CannotUse)?;
    let level = &world.resource::<Static>().0;
    let reach = world.resource::<RuleBookRes>().0.vehicles.seats.reach_m;
    let vehicle = &vehicles[which];
    let def = (level.vehicles().vehicle(vehicle.craft.class)).ok_or(Notice::CannotUse)?;
    let seat = (def.seats.get(usize::from(nth))).ok_or(Notice::CannotUse)?;
    if !mod_factions::lets_in(world, person.side, seat.access()) {
        return Err(Notice::NotAMember);
    }
    match person.on.map(|on| (on.parent, on.slot)) {
        // From one seat to another in the same vehicle.
        Some((parent, AttachSlot::Seat(_))) if parent == vehicle.id && !seat.is_remote() => {}
        Some(_) => return Err(Notice::CannotUse),
        None => {
            let from = scale(person.origin, UNIT);
            let has_inside = world.resource::<Insides>().has(vehicle.id);
            let near = match body {
                Some(body) => def.in_reach_inside(usize::from(nth), body, from, reach),
                // Nobody gets in from outside. Who comes from inside is at the
                // seat already.
                None if has_inside && !seat.is_remote() => {
                    let way = sub(from, point(&vehicle.craft.body, seat.record.at));
                    way.iter().all(|part| part.abs() < AT_SEAT_M)
                }
                None => def.in_reach(usize::from(nth), &vehicle.craft.body, from, reach),
            };
            if !near {
                return Err(Notice::OutOfReach);
            }
        }
    }
    Ok((which, on))
}

/// Whether the seat `nth` of `vehicle` is free for `person`, wherever the person is. The answer
/// is that of [`seat_for`].
fn free_seat(
    world: &World,
    person: &Person,
    vehicles: &[Vehicle],
    (vehicle, nth): (SimId, u8),
) -> Option<(usize, Attached)> {
    let which = vehicles.iter().position(|found| found.id == vehicle)?;
    let vehicle = &vehicles[which];
    let level = &world.resource::<Static>().0;
    let def = level.vehicles().vehicle(vehicle.craft.class)?;
    let seat = def.seats.get(usize::from(nth))?;
    let state = vehicle.seats.0.get(usize::from(nth))?;
    let is_dead = seat.is_remote() && vehicle.is_out;
    let taken = state.occupant.is_some() || seat.is_locked(state) || is_dead;
    // A creature that talks to somebody or fights the character does not let
    // it up.
    let talking = &world.resource::<Talking>().0;
    let refuses = vehicle.creature.is_some()
        && (talking.holding(ObjectId(vehicle.id.0)).is_some() || is_enemy(world, vehicle, person));
    if !person.is_free() || taken || refuses {
        return None;
    }
    Some((which, super::ship_fight::seated(vehicle.id, nth, seat)?))
}

/// Whether the seat `nth` of `vehicle` is free for `person` and lets them in, wherever the person
/// is in the cell. Nobody comes from outside into a craft with an inside of its own. Nobody who
/// acts alone tries a seat with a check.
pub(super) fn is_open_to(
    world: &World,
    person: &Person,
    vehicles: &[Vehicle],
    (vehicle, nth): (SimId, u8),
) -> bool {
    let level = &world.resource::<Static>().0;
    let own = vehicles.iter().find(|found| found.id == vehicle);
    let seat = own
        .and_then(|own| level.vehicles().vehicle(own.craft.class))
        .and_then(|def| def.seats.get(usize::from(nth)));
    let lets_in = seat.is_some_and(|seat| {
        seat.entry_check().is_none()
            && !seat.is_remote()
            && mod_factions::lets_in(world, person.side, seat.access())
    });
    lets_in
        && !world.resource::<Insides>().has(vehicle)
        && free_seat(world, person, vehicles, (vehicle, nth)).is_some()
}

/// Sits `people[at]` down in the seat `nth` of `vehicle`, or says why not.
fn enter(
    world: &mut World,
    people: &mut [Person],
    at: usize,
    vehicles: &mut [Vehicle],
    (vehicle, nth): (SimId, u8),
) -> Result<(), Notice> {
    let taken = seat_for(world, &people[at], vehicles, (vehicle, nth), None)?;
    let player = people[at].seat;
    take_or_ask(world, people, at, vehicles, (taken, player));
    Ok(())
}

/// Sits `people[at]` down in a free seat, or has the check of the seat asked first. The player
/// `player` hears when the check lets nobody in.
fn take_or_ask(
    world: &mut World,
    people: &mut [Person],
    at: usize,
    vehicles: &mut [Vehicle],
    ((which, on), player): ((usize, Attached), Option<Seat>),
) {
    let Some(nth) = on.slot.seat() else {
        return;
    };
    let check = seat_of(world, &vehicles[which], nth).and_then(|seat| seat.record.check);
    let Some(check) = check else {
        return take_seat(world, people, at, vehicles, (which, on));
    };
    let (who, craft) = (people[at].id, vehicles[which].id);
    ask(
        world,
        SeatAsk {
            who,
            craft,
            nth,
            check,
            player,
            crosses: false,
            lets_in: false,
        },
    );
}

/// Has the scripts of this cell answer in this tick whether a character can sit down. Only the
/// last wish of a character counts.
pub(crate) fn ask(world: &mut World, ask: SeatAsk) {
    let asks = &mut world.resource_mut::<Scripts>().seat_asks;
    asks.retain(|own| own.who != ask.who);
    asks.push(ask);
}

/// `Stage::StoryApply`: whoever got a yes from the check of a seat sits down, if that is still
/// possible. Those whose seat is in another cell wait for the universe ([`asked_across`]).
pub(super) fn let_in(world: &mut World) {
    let asks = std::mem::take(&mut world.resource_mut::<Scripts>().seat_asks);
    let (across, here): (Vec<_>, Vec<_>) = asks.into_iter().partition(|ask| ask.crosses);
    world.resource_mut::<Scripts>().seat_asks = across;
    let (mut people, mut vehicles) = (people(world), vehicles(world));
    for ask in here {
        let at = people.iter().position(|person| person.id == ask.who);
        let taken = match at.filter(|_| ask.lets_in) {
            Some(at) => {
                let seat = (ask.craft, ask.nth);
                seat_for(world, &people[at], &vehicles, seat, None).map(|taken| (at, taken))
            }
            None => Err(Notice::CannotUse),
        };
        match (taken, ask.player) {
            (Ok((at, taken)), _) => take_seat(world, &mut people, at, &mut vehicles, taken),
            (Err(notice), Some(player)) => {
                world.resource_mut::<Notices>().0.push((player, notice));
            }
            (Err(_), None) => {}
        }
    }
}

/// Those in this cell who want a seat in another one, with the answers of the checks.
pub(crate) fn asked_across(world: &mut World) -> Vec<SeatAsk> {
    let asks = &world.resource::<Scripts>().seat_asks;
    if !asks.iter().any(|ask| ask.crosses) {
        return Vec::new();
    }
    let asks = &mut world.resource_mut::<Scripts>().seat_asks;
    let (across, here) = std::mem::take(asks)
        .into_iter()
        .partition(|ask| ask.crosses);
    *asks = here;
    across
}

/// Sits `people[at]` down in a free seat of `vehicles[which]`, as `on` says.
fn take_seat(
    world: &mut World,
    people: &mut [Person],
    at: usize,
    vehicles: &mut [Vehicle],
    (which, on): (usize, Attached),
) {
    let person = people[at];
    let Some(nth) = on.slot.seat() else {
        return;
    };
    // Who changes the seat inside of the vehicle is there at once.
    let mut enter_ms = seat_of(world, &vehicles[which], nth).map_or(0, |seat| seat.record.enter_ms);
    if let Some(AttachSlot::Seat(old)) = person.on.map(|on| on.slot) {
        vehicles[which].seats.0[usize::from(old)].seat(None, 0);
        enter_ms = 0;
    }
    vehicles[which].seats.0[usize::from(nth)].seat(Some(person.id), enter_ms);
    put_seats(world, &vehicles[which]);
    people[at].on = Some(on);
    settle(world, person.entity, on);
}

/// The seat `nth` of `vehicle` as its record has it.
fn seat_of(world: &World, vehicle: &Vehicle, nth: u8) -> Option<SeatDef> {
    let level = &world.resource::<Static>().0;
    let def = level.vehicles().vehicle(vehicle.craft.class)?;
    def.seats.get(usize::from(nth)).cloned()
}

/// Whether `people[at]` leaves its seat in this tick. `wants` says that it wants to leave from
/// now on.
///
/// A seat with an animation for that keeps the character until the end of it. The exit that is
/// free at the start is the one that everybody sees the character go to. Nobody begins to leave
/// when no exit is free, and nobody who gets in turns around. From a vehicle that is faster than
/// `vehicles.seats.jump_off_m_s` the character jumps off at once.
fn gets_up(
    world: &mut World,
    people: &[Person],
    at: usize,
    vehicles: &mut [Vehicle],
    wants: bool,
) -> bool {
    let person = people[at];
    let (on, nth) = match person.on.map(|on| (on, on.slot)) {
        Some((on, AttachSlot::Seat(nth))) => (on, nth),
        // Nobody gets out of a seat that is used from a distance.
        Some((_, AttachSlot::Remote(_))) => return wants,
        _ => return false,
    };
    let Some(which) = vehicles.iter().position(|vehicle| vehicle.id == on.parent) else {
        return wants;
    };
    let Some(state) = vehicles[which].seats.0.get_mut(usize::from(nth)) else {
        return wants;
    };
    if state.leaving.is_some() {
        if state.is_busy() {
            return false;
        }
        // Whoever finds every exit blocked now stays in the seat.
        state.leaving = None;
        put_seats(world, &vehicles[which]);
        return true;
    }
    if !wants || state.is_busy() {
        return false;
    }
    let leave_ms = seat_of(world, &vehicles[which], nth).map_or(0, |seat| seat.record.leave_ms);
    let vel = vehicles[which].craft.body.vel;
    let fast = world
        .resource::<RuleBookRes>()
        .0
        .vehicles
        .seats
        .jump_off_m_s;
    if leave_ms == 0 || dot(vel, vel) > fast * fast {
        return true;
    }
    if world.resource::<Insides>().has(on.parent) {
        // The universe looks for the way out, because it is in another cell.
        begin_to_leave(world, &mut vehicles[which], nth, (leave_ms, 0));
        return false;
    }
    let exits = exits_of(world, &vehicles[which], nth);
    let body = vehicles[which].craft.body;
    let seat = point(&body, on.local.pos.metres_f32());
    let way = way_out(
        world,
        people,
        person.id,
        vehicles,
        (Some(seat), &body),
        &exits,
    );
    if let Some((_, exit)) = way {
        begin_to_leave(world, &mut vehicles[which], nth, (leave_ms, exit));
    }
    false
}

/// The character in the seat `nth` of `vehicle` begins to get out to the exit `exit`.
fn begin_to_leave(
    world: &mut World,
    vehicle: &mut Vehicle,
    nth: u8,
    (leave_ms, exit): (u16, usize),
) {
    let state = &mut vehicle.seats.0[usize::from(nth)];
    state.busy_ms = leave_ms;
    state.leaving = Some(u8::try_from(exit).unwrap_or(0));
    put_seats(world, vehicle);
}

/// Where the soles of a character are that left the seat `nth` of `vehicle`
/// (`VehicleDef::ways_out`). A seat without a record has those of the first seat.
fn exits_of(world: &World, vehicle: &Vehicle, nth: u8) -> Vec<Vec3> {
    let level = &world.resource::<Static>().0;
    let def = level.vehicles().vehicle(vehicle.craft.class);
    def.map_or_else(Vec::new, |def| {
        let nth = Some(usize::from(nth)).filter(|nth| *nth < def.seats.len());
        def.ways_out(nth.unwrap_or(0))
    })
}

/// Puts the character `who` into the seat `seat` of `craft`, or into the first free one when it
/// is [`InternId::NONE`], because a mod wants that. The character can be anywhere in the cell. It
/// may sit in another seat of the same craft, but not in another craft. Nobody is put into a craft
/// with an inside of its own. The check of a seat is not asked, but only a mod that names such a
/// seat gets it.
pub(super) fn board(
    world: &mut World,
    who: SimId,
    craft: SimId,
    seat: InternId,
) -> Result<(), Refusal> {
    let mut people = people(world);
    let mut vehicles = vehicles(world);
    let at = (people.iter().position(|person| person.id == who)).ok_or(refusals::ACTOR)?;
    let vehicle = vehicles.iter().find(|vehicle| vehicle.id == craft);
    let vehicle = vehicle.ok_or(refusals::VEHICLE)?;
    let sits_elsewhere = people[at].on.is_some_and(|on| on.parent != craft);
    if world.resource::<Insides>().has(craft) || sits_elsewhere || !people[at].is_free() {
        return Err(refusals::NOT_NOW);
    }
    let level = world.resource::<Static>().0.clone();
    let def = level.vehicles().vehicle(vehicle.craft.class);
    let seats_of = def.ok_or(refusals::VEHICLE)?;
    let seats = &seats_of.seats;
    let own = people[at].on.map(|on| on.slot);
    if seat == InternId::NONE && own.is_some() {
        return Ok(());
    }
    let taken = (0..seats.len().min(MAX_SEATS))
        .filter(|nth| match seat {
            InternId::NONE => seats[*nth].entry_check().is_none(),
            seat => InternId::of(&seats[*nth].name) == seat,
        })
        .filter(|nth| {
            let from = people[at].at();
            let is_near = || seats_of.in_reach(*nth, &vehicle.craft.body, from, 0.0);
            !seats[*nth].is_remote() || own.is_none() && is_near()
        })
        .find_map(|nth| free_seat(world, &people[at], &vehicles, (craft, nth as u8)));
    match (taken, own) {
        (Some(taken), _) => {
            take_seat(world, &mut people, at, &mut vehicles, taken);
            Ok(())
        }
        // The character sits in that seat already.
        (None, Some(AttachSlot::Seat(nth) | AttachSlot::Remote(nth)))
            if (seats.get(usize::from(nth))).is_some_and(|own| InternId::of(&own.name) == seat) =>
        {
            Ok(())
        }
        _ => Err(refusals::SEAT),
    }
}

/// Lets the character `who` out of its seat, because a mod wants that. It comes out beside the
/// craft. In a craft with an inside of its own it stands up there in the next tick, or it stays in
/// the seat when there is no room for it (`Universe::stand_up`).
pub(super) fn alight(world: &mut World, who: SimId) -> Result<(), Refusal> {
    let mut people = people(world);
    let mut vehicles = vehicles(world);
    let at = (people.iter().position(|person| person.id == who)).ok_or(refusals::ACTOR)?;
    let on = people[at].on.ok_or(refusals::SEAT)?;
    if let AttachSlot::Seat(nth) = on.slot
        && world.resource::<Insides>().has(on.parent)
    {
        let vehicle = vehicles.iter_mut().find(|vehicle| vehicle.id == on.parent);
        let vehicle = vehicle.filter(|vehicle| usize::from(nth) < vehicle.seats.0.len());
        begin_to_leave(world, vehicle.ok_or(refusals::VEHICLE)?, nth, (0, 0));
        return Ok(());
    }
    leave(world, &mut people, at, &mut vehicles, false);
    match people[at].on {
        None => Ok(()),
        Some(_) => Err(refusals::ROOM),
    }
}

/// The character `entity` sits as `on` says from now on.
fn settle(world: &mut World, entity: Entity, on: Attached) {
    let mut em = world.entity_mut(entity);
    em.insert(on);
    if let Some(mut player) = em.get_mut::<Player>() {
        // Without this the legs would go on with the step they were in, and
        // that step would be heard for the whole ride.
        let body = &mut player.0;
        for part in [&mut body.legs, &mut body.torso] {
            part.anim = Anim::BOTH_STAND1;
            part.timer = 0;
        }
    }
    if let Some(mut fighting) = em.get_mut::<Fighting>() {
        super::modes::end_combat_moves(&mut fighting.0);
        fighting.0.sheath = Sheath::Holstered;
        fighting.0.saber.on = false;
        fighting.0.mind.walker = None;
        // The key that got the character in does not get it out again.
        fighting.0.last_command.buttons |= buttons::USE;
        fighting.0.last_command.extra |= u64::from(vehicle_buttons::EJECT);
    }
}

/// The ship that is closest to the character `who`, with a free seat in it where the character
/// can sleep. It is never the seat of the pilot. A seat from which nobody steers comes before that
/// of a copilot.
pub(super) fn berth(world: &mut World, who: SimId) -> Option<(SimId, u8)> {
    let person = person_of(world, who)?;
    let vehicles = vehicles(world);
    let level = world.resource::<Static>().0.clone();
    let catalog = level.vehicles();
    let from = person.at();
    let far = |vehicle: &Vehicle| {
        let way = sub(from, point(&vehicle.craft.body, [0.0; 3]));
        way.iter().map(|part| part * part).sum::<f32>()
    };
    let mut ships: Vec<(f32, &Vehicle)> = (vehicles.iter())
        .filter(|vehicle| catalog.flies(&vehicle.craft))
        .map(|vehicle| (far(vehicle), vehicle))
        .collect();
    ships.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    ships.iter().find_map(|(_, ship)| {
        let def = catalog.vehicle(ship.craft.class)?;
        let is_free = |nth: usize, seat: &SeatDef| {
            let place = u8::try_from(nth).ok().map(|nth| (ship.id, nth));
            Some(nth) != def.pilot_seat()
                && !seat.is_remote()
                && mod_factions::lets_in(world, person.side, seat.access())
                && place.is_some_and(|at| free_seat(world, &person, &vehicles, at).is_some())
        };
        let (nth, _) = (def.seats.iter().enumerate())
            .filter(|(nth, seat)| is_free(*nth, seat))
            .min_by_key(|(nth, seat)| (seat.steers(), *nth))?;
        Some((ship.id, u8::try_from(nth).ok()?))
    })
}

/// Puts the character `who`, who stands in this cell, into the seat `nth` of `craft`, which
/// is free. Nothing is asked about how far away it is. The character comes from another seat of
/// the craft (`changes`) and is there at once, or it gets in as its seat says.
pub(crate) fn sit(world: &mut World, who: SimId, (craft, nth): (SimId, u8), changes: bool) {
    let level = world.resource::<Static>().0.clone();
    let person = people(world).into_iter().find(|person| person.id == who);
    let vehicle = vehicles(world)
        .into_iter()
        .find(|vehicle| vehicle.id == craft);
    let (Some(person), Some(mut vehicle)) = (person, vehicle) else {
        return;
    };
    let seat = (level.vehicles().vehicle(vehicle.craft.class))
        .and_then(|def| def.seats.get(usize::from(nth)));
    let on = seat.and_then(|seat| super::ship_fight::seated(craft, nth, seat));
    let enter_ms = seat.map_or(0, |seat| seat.record.enter_ms);
    let (Some(on), Some(state)) = (on, vehicle.seats.0.get_mut(usize::from(nth))) else {
        return;
    };
    state.seat(Some(who), if changes { 0 } else { enter_ms });
    put_seats(world, &vehicle);
    settle(world, person.entity, on);
}

fn point(body: &RigidState, at: Vec3) -> Vec3 {
    body.point(at).map(|part| part as f32)
}

/// Lets `people[at]` out of its seat at the first exit that is clear. When none
/// is, only a character that falls out (`falls`) leaves, and it stays where it is.
fn leave(
    world: &mut World,
    people: &mut [Person],
    at: usize,
    vehicles: &mut [Vehicle],
    falls: bool,
) {
    let person = people[at];
    let (on, nth) = match person.on.map(|on| (on, on.slot)) {
        Some((on, AttachSlot::Seat(nth))) => (on, nth),
        Some((_, AttachSlot::Remote(_))) => {
            let_go(world, &person, vehicles);
            people[at].on = None;
            return;
        }
        _ => return,
    };
    let Some(which) = vehicles.iter().position(|vehicle| vehicle.id == on.parent) else {
        return;
    };
    let exits = exits_of(world, &vehicles[which], nth);
    let body = vehicles[which].craft.body;
    let seat = point(&body, on.local.pos.metres_f32());
    let place = way_out(
        world,
        people,
        person.id,
        vehicles,
        (Some(seat), &body),
        &exits,
    );
    // In space there is nothing around the craft that somebody could fall onto.
    if place.is_none() && (!falls || world.resource::<CellPhysics>().is_open_space()) {
        return;
    }
    let vehicle = &mut vehicles[which];
    vehicle.seats.0[usize::from(nth)].seat(None, 0);
    put_seats(world, vehicle);
    people[at].on = None;
    let velocity = match place {
        // A character that jumps off keeps the speed of the place it was at.
        Some((_, exit)) => body.velocity_at(exits[exit]),
        None => body.vel,
    };
    let mut em = world.entity_mut(person.entity);
    em.remove::<Attached>();
    if let Some(mut player) = em.get_mut::<Player>() {
        if let Some((origin, _)) = place {
            player.0.origin = origin;
            people[at].origin = origin;
        }
        player.0.velocity = scale(velocity, 1.0 / UNIT);
        player.0.ground = None;
        // The key that let the character out opens no door next to it.
        player.0.flags |= motion::motion_flags::USE_SPENT;
    }
}

/// Takes the seat that `person` has from a distance away. The character stays where it stands.
fn let_go(world: &mut World, person: &Person, vehicles: &mut [Vehicle]) {
    for vehicle in vehicles.iter_mut() {
        let mut own = vehicle.seats.0.iter_mut();
        if let Some(seat) = own.find(|seat| seat.occupant == Some(person.id)) {
            seat.seat(None, 0);
            put_seats(world, vehicle);
        }
    }
    let mut em = world.entity_mut(person.entity);
    em.remove::<Attached>();
    if let Some(mut player) = em.get_mut::<Player>() {
        // The key that ended this opens no door next to the character.
        player.0.flags |= motion::motion_flags::USE_SPENT;
    }
}

/// The first of `exits` where the character `who` has room to stand, as its
/// origin in units, with the number of the exit. The exits are those of a vehicle that is at
/// `body`. Nothing is in the way from the place `from`, if there is one. `people` and
/// `vehicles` are those of the cell that the exits are in.
fn way_out(
    world: &mut World,
    people: &[Person],
    who: SimId,
    vehicles: &[Vehicle],
    (from, body): (Option<Vec3>, &RigidState),
    exits: &[Vec3],
) -> Option<(Vec3, usize)> {
    let level = world.resource::<Static>().0.clone();
    let hulls: Vec<Hull> = (vehicles.iter())
        .filter_map(|other| {
            let def = level.vehicles().vehicle(other.craft.class)?;
            Some(Hull::of(other.id, def, &other.craft.body))
        })
        .collect();
    let mut objects = world.kept::<&Object>();
    let states = level.states(
        objects
            .iter(world)
            .map(|object| (object.index, &object.state)),
    );
    let half = motion::HALF_WIDTH * UNIT;
    // In space nobody steps out where there is nothing to stand on.
    let mediums = [level.physics().1, world.resource::<CellPhysics>().medium];
    let floats = mediums.contains(&Medium::Vacuum);
    level.with(states.as_deref(), |collision| {
        exits.iter().enumerate().find_map(|(nth, &exit)| {
            let soles = point(body, exit);
            let (origin, on_ground) = stand(collision, from, soles)?;
            if floats && !on_ground {
                return None;
            }
            let (low, high) = standing_at(origin);
            let clear = !hulls.iter().any(|hull| hull.is_in(low, high))
                && !people.iter().any(|person| {
                    let way = sub(scale(person.origin, UNIT), origin);
                    person.id != who
                        && person.able
                        && person.on.is_none()
                        && way[0].abs() < 2.0 * half
                        && way[1].abs() < 2.0 * half
                        && way[2].abs() < high[2] - low[2]
                });
            clear.then(|| (scale(origin, 1.0 / UNIT), nth))
        })
    })
}

/// The box of a character that stands with its origin at `origin`, in metres.
pub(super) fn standing_at(origin: Vec3) -> (Vec3, Vec3) {
    let body = motion::body_box(motion::STAND_HEIGHT);
    (add(origin, body.mins), add(origin, body.maxs))
}

/// Where a character stands when its soles are at `soles`, all in metres, and whether
/// there is ground. It goes down to the ground when that is close. There is no place
/// when a wall is around it, or in the way from the place `from` that it comes from.
fn stand(world: &dyn CollisionWorld, from: Option<Vec3>, soles: Vec3) -> Option<(Vec3, bool)> {
    let mask = Contents::PLAYER_SOLID;
    let body = motion::body_box(motion::STAND_HEIGHT);
    let origin = [soles[0], soles[1], soles[2] - motion::SOLE_Z * UNIT];
    let is_barred = |from: Vec3| world.trace(from, origin, &Extents::POINT, mask).fraction < 1.0;
    if from.is_some_and(is_barred) {
        return None;
    }
    // The ground can be a little higher at the exit than under the vehicle.
    let lifted = [origin[0], origin[1], origin[2] + motion::STEP_HEIGHT * UNIT];
    let body = Shape::Upright(body);
    if world.sweep(lifted, lifted, &body, mask).start_solid {
        return None;
    }
    let below = [origin[0], origin[1], origin[2] - DROP_M];
    let ground = world.sweep(lifted, below, &body, mask);
    Some(match ground.fraction < 1.0 {
        true => (ground.end, true),
        false => (origin, false),
    })
}

/// Where the origin of a character is that is put at `soles` in the empty `level`, in metres.
/// There is no place when something solid is around it, or in the way from the place `from`.
pub(super) fn foothold(level: &crate::world::Level, from: Vec3, soles: Vec3) -> Option<Vec3> {
    let chest = [from[0], from[1], from[2] - motion::SOLE_Z * UNIT];
    let from = (from != soles).then_some(chest);
    let found = level.with(None, |collision| stand(collision, from, soles));
    found.map(|(origin, _)| origin)
}

/// Where the soles of a character are that is put at `soles` in the empty `level`, in metres.
/// There is no place when something solid is around it, or when there is no ground under it.
pub fn standing_room(level: &crate::world::Level, soles: Vec3) -> Option<Vec3> {
    let found = level.with(None, |collision| stand(collision, None, soles));
    let ([x, y, z], _) = found.filter(|(_, on_ground)| *on_ground)?;
    Some([x, y, z + motion::SOLE_Z * UNIT])
}

/// Whether a way leads from one place of the empty `level` to another. Both are places of soles,
/// in metres. Closed doors are not in the way.
#[cfg(feature = "probes")]
pub fn way_between(level: &crate::world::Level, from: Vec3, to: Vec3) -> bool {
    let origin = |[x, y, z]: Vec3| scale([x, y, z - motion::SOLE_Z * UNIT], 1.0 / UNIT);
    let doors = |_| crate::ObjectState {
        state: collision::GONE,
        ..Default::default()
    };
    crate::walk::leads(level, origin(from), origin(to), &doors)
}

/// The crafts in whose seats the characters of players sit.
pub(crate) fn with_players(world: &mut World) -> BTreeSet<SimId> {
    let mut all = world.kept_filtered::<&Attached, With<Avatar>>();
    let seated = (all.iter(world)).filter(|on| matches!(on.slot, AttachSlot::Seat(_)));
    seated.map(|on| on.parent).collect()
}

/// The crafts whose middle is at most `near_m` metres away from the character of a player who sits
/// nowhere.
pub(crate) fn near_players(world: &mut World, near_m: f32) -> BTreeSet<SimId> {
    let mut on_foot = world.kept_filtered::<&Player, (With<Avatar>, Without<Attached>)>();
    let people: Vec<Vec3> = (on_foot.iter(world))
        .map(|player| scale(player.0.origin, UNIT))
        .collect();
    let is_near = |at: Vec3| {
        let mut ways = people.iter().map(|person| sub(*person, at));
        ways.any(|way| dot(way, way) <= near_m * near_m)
    };
    let mut crafts = world.kept::<(&Id, &CraftBody)>();
    (crafts.iter(world))
        .filter(|(_, craft)| is_near(craft.body.pos.metres_f32()))
        .map(|(id, _)| id.0)
        .collect()
}

/// The character that the player `seat` moves in this cell.
pub(crate) fn person(world: &mut World, seat: Seat) -> Option<Person> {
    (people(world).into_iter()).find(|person| person.seat == Some(seat))
}

/// Whether `person`, who is inside of `craft`, can sit down in the seat `nth` of
/// it. `world` is the cell that the craft is in. The answer is where the
/// character's origin is in that cell once it is at the seat, in units.
pub(crate) fn sits_down(
    world: &mut World,
    person: &Person,
    (craft, nth): (SimId, u8),
) -> Result<Vec3, Notice> {
    let vehicles = vehicles(world);
    let level = world.resource::<Static>().0.clone();
    let vehicle = vehicles.iter().find(|vehicle| vehicle.id == craft);
    let def = vehicle.and_then(|vehicle| level.vehicles().vehicle(vehicle.craft.class));
    // The place of the seat is measured from the craft as somebody in the inside sees it.
    let inside = def.map_or_else(RigidState::default, |def| def.seen_inside());
    let (which, on) = seat_for(world, person, &vehicles, (craft, nth), Some(&inside))?;
    let at = point(&vehicles[which].craft.body, on.local.pos.metres_f32());
    Ok(scale(at, 1.0 / UNIT))
}

/// Whether `person`, who is inside of another craft, can sit down in the seat `nth` of
/// `craft`, which is at the port `port` of that other craft, in metres of its inside.
/// `world` is the cell that both crafts are in. The answer is that of [`sits_down`].
pub(crate) fn sits_behind(
    world: &mut World,
    person: &Person,
    port: Vec3,
    (craft, nth): (SimId, u8),
) -> Result<Vec3, Notice> {
    let reach = world.resource::<RuleBookRes>().0.vehicles.seats.reach_m;
    let way = sub(scale(person.origin, UNIT), port);
    if way[0] * way[0] + way[1] * way[1] + way[2] * way[2] > reach * reach {
        return Err(Notice::OutOfReach);
    }
    let vehicles = vehicles(world);
    let vehicle = (vehicles.iter()).find(|vehicle| vehicle.id == craft);
    let vehicle = vehicle.ok_or(Notice::CannotUse)?;
    let level = Arc::clone(world.resource::<Static>().0.vehicles());
    let seat = (level.vehicle(vehicle.craft.class))
        .and_then(|def| def.seats.get(usize::from(nth)))
        .ok_or(Notice::CannotUse)?;
    // The way through the port is as good as standing beside the seat.
    let at = point(&vehicle.craft.body, seat.record.at);
    let beside = Person {
        origin: scale(at, 1.0 / UNIT),
        ..*person
    };
    let (which, on) = seat_for(world, &beside, &vehicles, (craft, nth), None)?;
    let at = point(&vehicles[which].craft.body, on.local.pos.metres_f32());
    Ok(scale(at, 1.0 / UNIT))
}

/// The question to the script of the seat `nth` of `craft`, which is in this cell, when the seat
/// has a check. The character `who` is in another cell and is not let in yet.
pub(crate) fn question(
    world: &mut World,
    who: SimId,
    (craft, nth): (SimId, u8),
    player: Seat,
) -> Option<SeatAsk> {
    let vehicles = vehicles(world);
    let vehicle = vehicles.iter().find(|vehicle| vehicle.id == craft)?;
    let check = seat_of(world, vehicle, nth)?.record.check?;
    Some(SeatAsk {
        who,
        craft,
        nth,
        check,
        player: Some(player),
        crosses: true,
        lets_in: false,
    })
}

/// The characters in the seats of `craft`. Those who have a seat from a distance are not in it.
pub(crate) fn seated(world: &mut World, craft: SimId) -> Vec<SimId> {
    let level = world.resource::<Static>().0.clone();
    let mut all = world.kept::<(&Id, &CraftBody, &Seats)>();
    let Some((_, body, seats)) = all.iter(world).find(|(id, ..)| id.0 == craft) else {
        return Vec::new();
    };
    let vehicle = level.vehicles().vehicle(body.class);
    let is_in = |nth: usize| {
        let seat = vehicle.and_then(|vehicle| vehicle.seats.get(nth));
        !seat.is_some_and(SeatDef::is_remote)
    };
    (seats.0.iter().enumerate())
        .filter(|(nth, _)| is_in(*nth))
        .filter_map(|(_, seat)| seat.occupant)
        .collect()
}

/// Everybody who says that they are in a seat of `craft`, by rising number. The craft does not
/// have to agree. Those who have a seat from a distance are not in it.
pub(crate) fn riders(world: &mut World, craft: SimId) -> Vec<(SimId, Attached)> {
    let mut all = world.kept_filtered::<(&Id, &Attached), With<Player>>();
    let mut riders: Vec<(SimId, Attached)> = (all.iter(world))
        .filter(|(_, on)| on.parent == craft && matches!(on.slot, AttachSlot::Seat(_)))
        .map(|(id, on)| (id.0, *on))
        .collect();
    riders.sort_unstable_by_key(|(id, _)| *id);
    riders
}

/// The seat with the channel `channel` in which the character `who` sits.
pub(super) fn seat_with(world: &World, who: SimId, channel: &str) -> Option<ActionSeat> {
    let mut all = world.try_query::<(&Id, &CraftBody, &Seats)>()?;
    let (id, body, nth) =
        (all.iter(world)).find_map(|(id, body, seats)| Some((id.0, body, seats.of(who)?)))?;
    let level = &world.resource::<Static>().0;
    let vehicle = level.vehicles().vehicle(body.class)?;
    let seat = vehicle.seats.get(usize::from(nth))?;
    seat.controls(channel).then(|| ActionSeat {
        craft: id.0,
        place: u32::from(nth),
        seat: InternId::of(&seat.name).0,
    })
}

/// Every character of a cell.
pub(crate) fn everybody(world: &mut World) -> Vec<SimId> {
    let mut all = world.kept_filtered::<&Id, (With<Player>, With<Fighting>)>();
    all.iter(world).map(|id| id.0).collect()
}

/// Where the origin of a character is whose soles are at `soles`, in metres.
pub(crate) fn origin_over([x, y, z]: Vec3) -> Vec3 {
    [x, y, z - motion::SOLE_Z * UNIT]
}

/// A character that is about to stand up from a seat.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rising {
    pub id: SimId,
    /// The player who moves the character now.
    pub seat: Option<Seat>,
    pub nth: u8,
    /// Where the seat is, seen from the middle of the craft.
    pub at: RigidState,
    /// It is dead or knocked out, and does not stay in the seat.
    pub falls: bool,
}

/// The character `who`, if it is in this cell.
pub(crate) fn person_of(world: &mut World, who: SimId) -> Option<Person> {
    people(world).into_iter().find(|person| person.id == who)
}

/// How the character `who` stands up from the seat that it has now.
pub(crate) fn seated_as(world: &mut World, who: SimId) -> Option<Rising> {
    let on = person_of(world, who)?.on?;
    let AttachSlot::Seat(nth) = on.slot else {
        return None;
    };
    Some(Rising {
        id: who,
        seat: None,
        nth,
        at: on.local,
        falls: false,
    })
}

/// The number of the seat `place` of `craft`, and where it is in units, when the companion
/// `person` can sit down there. It does not matter how far away the companion is.
pub(crate) fn place_for(
    world: &mut World,
    person: &Person,
    (craft, place): (SimId, InternId),
) -> Result<(u8, Vec3), Notice> {
    let vehicles = vehicles(world);
    let vehicle = vehicles.iter().find(|vehicle| vehicle.id == craft);
    let level = &world.resource::<Static>().0;
    let nth = vehicle.and_then(|vehicle| seat_for_companion(level, vehicle, place));
    let nth = nth.ok_or(Notice::CannotUse)?;
    Ok((nth, place_at(world, person, (craft, nth))?))
}

/// Where the seat `nth` of `craft` is in units, when the companion `person` can sit down there.
pub(crate) fn place_at(
    world: &mut World,
    person: &Person,
    (craft, nth): (SimId, u8),
) -> Result<Vec3, Notice> {
    let vehicles = vehicles(world);
    let vehicle = vehicles.iter().find(|vehicle| vehicle.id == craft);
    let vehicle = vehicle.ok_or(Notice::CannotUse)?;
    let level = world.resource::<Static>().0.clone();
    free_seat(world, person, &vehicles, (craft, nth)).ok_or(Notice::CannotUse)?;
    let def = level.vehicles().vehicle(vehicle.craft.class);
    let seat = def.and_then(|def| def.seats.get(usize::from(nth)));
    let seat = seat.ok_or(Notice::CannotUse)?;
    if !mod_factions::lets_in(world, person.side, seat.access()) {
        return Err(Notice::NotAMember);
    }
    let at = point(&vehicle.craft.body, seat.record.at);
    Ok(scale(at, 1.0 / UNIT))
}

/// Who stands up from a seat of `craft` now. `pressed` are the players that hold
/// the use key, and `asked` those that want to sit down somewhere. Whoever leaves through a
/// port (`at_once`) does it without an animation.
pub(crate) fn rising(
    world: &mut World,
    craft: SimId,
    (pressed, asked): (&[Seat], &[Seat]),
    at_once: bool,
) -> Vec<Rising> {
    let people = people(world);
    let is_aboard = |person: &Person| person.on.is_some_and(|on| on.parent == craft);
    // Most ships are empty in most ticks.
    if !people.iter().any(is_aboard) {
        return Vec::new();
    }
    let mut vehicles = vehicles(world);
    (0..people.len())
        .filter_map(|at| {
            let person = people[at];
            let on = person.on.filter(|on| on.parent == craft)?;
            let AttachSlot::Seat(nth) = on.slot else {
                return None;
            };
            let presses =
                (person.seat).is_some_and(|seat| pressed.contains(&seat) && !asked.contains(&seat));
            let falls = !person.able;
            let wants = presses && !person.used_before;
            let goes = falls
                || match at_once {
                    true => wants,
                    false => gets_up(world, &people, at, &mut vehicles, wants),
                };
            goes.then_some(Rising {
                id: person.id,
                seat: person.seat,
                nth,
                at: on.local,
                falls,
            })
        })
        .collect()
}

/// Where the character `one` stands inside of its craft, a `def`, after it stood
/// up, as its origin in units. `world` is the cell inside of the craft. Something can stand
/// between the seat and its exits, such as the back of the chair or the floor under a turret.
pub(crate) fn way_inside(world: &mut World, def: &VehicleDef, one: &Rising) -> Option<Vec3> {
    let (people, vehicles) = (people(world), vehicles(world));
    let ship = def.seen_inside();
    let exits = def.exits_inside(usize::from(one.nth));
    Some(way_out(world, &people, one.id, &vehicles, (None, &ship), &exits)?.0)
}

/// Takes the character `who`, who drifts in space, into a free seat of `craft`, however far away
/// it is. A seat from which nobody steers comes first. The answer is no when no seat is free for
/// this character. Seats that are locked, have a check or belong to a faction that the character
/// is not in stay free.
pub(crate) fn take_aboard(world: &mut World, who: SimId, craft: SimId) -> bool {
    let level = world.resource::<Static>().0.clone();
    let person = people(world).into_iter().find(|person| person.id == who);
    let ship = vehicles(world).into_iter().find(|ship| ship.id == craft);
    let (Some(person), Some(ship)) = (person, ship) else {
        return false;
    };
    let Some(def) = level.vehicles().vehicle(ship.craft.class) else {
        return false;
    };
    let is_free = |nth: usize, seat: &SeatDef| {
        let state = ship.seats.0.get(nth);
        state.is_some_and(|state| state.occupant.is_none() && !seat.is_locked(state))
            && seat.entry_check().is_none()
            && !seat.is_remote()
            && mod_factions::lets_in(world, person.side, seat.access())
    };
    let free = (def.seats.iter().enumerate())
        .filter(|(nth, seat)| is_free(*nth, seat))
        .min_by_key(|(nth, seat)| (seat.steers(), *nth))
        .and_then(|(nth, _)| u8::try_from(nth).ok());
    let Some(nth) = free else {
        return false;
    };
    let_out(world, who);
    sit(world, who, (craft, nth), true);
    true
}

/// Takes the character `who` out of its seat. It stays at the place of the seat.
pub(crate) fn let_out(world: &mut World, who: SimId) {
    let Some(person) = people(world).into_iter().find(|person| person.id == who) else {
        return;
    };
    let Some(on) = person.on else { return };
    world.entity_mut(person.entity).remove::<Attached>();
    let seats = vehicles(world)
        .into_iter()
        .find(|craft| craft.id == on.parent);
    if let (Some(mut vehicle), Some(nth)) = (seats, on.slot.seat())
        && let Some(seat) = vehicle.seats.0.get_mut(usize::from(nth))
    {
        seat.seat(None, 0);
        put_seats(world, &vehicle);
    }
}

/// As [`let_out`], when the universe does it between two steps of the cells. The mods and the
/// scripts hear of it, which they otherwise do only for what a step changes.
pub(crate) fn rise(world: &mut World, who: SimId) {
    let person = people(world).into_iter().find(|person| person.id == who);
    if let Some(on) = person.and_then(|person| person.on) {
        super::craft_news::after_change(world, on.parent, |world| let_out(world, who));
    }
}

/// As [`sit`], when the universe does it between two steps of the cells. The mods and the scripts
/// hear of it.
pub(crate) fn sit_between_steps(
    world: &mut World,
    who: SimId,
    (craft, nth): (SimId, u8),
    changes: bool,
) {
    super::craft_news::after_change(world, craft, |world| {
        if changes {
            let_out(world, who);
        }
        sit(world, who, (craft, nth), changes);
    });
}

/// Takes everybody out of the seats of `craft`. They stay at the places of their seats.
pub(crate) fn empty(world: &mut World, craft: SimId) {
    let is_on = |person: &Person| person.on.is_some_and(|on| on.parent == craft);
    let all: Vec<SimId> = (people(world).iter())
        .filter(|person| is_on(person))
        .map(|person| person.id)
        .collect();
    for who in all {
        let_out(world, who);
    }
}

/// Puts the character `who`, who has just come into this cell, at `origin`, in
/// units. It stands still there.
pub(crate) fn put_down(world: &mut World, who: SimId, origin: Vec3) {
    let mut all = world.kept::<(&Id, &mut Player)>();
    for (id, mut player) in all.iter_mut(world) {
        if id.0 == who {
            player.0.origin = origin;
            player.0.velocity = [0.0; 3];
            player.0.ground = None;
            // The key that let the character out opens no door next to it.
            player.0.flags |= motion::motion_flags::USE_SPENT;
        }
    }
}

/// Whether a character has room with its origin at `origin`, in metres, in this cell.
/// Only what does not move counts.
pub(crate) fn fits(world: &mut World, origin: Vec3) -> bool {
    let level = world.resource::<Static>().0.clone();
    let mut objects = world.kept::<&Object>();
    let states = level.states(
        objects
            .iter(world)
            .map(|object| (object.index, &object.state)),
    );
    is_free(&level, states.as_deref(), origin)
}

/// The same in an area with the level `level`, whose doors stand as `states` says
/// (`Level::states`).
pub(crate) fn is_free(level: &Level, states: Option<&[u8]>, origin: Vec3) -> bool {
    let body = Shape::Upright(motion::body_box(motion::STAND_HEIGHT));
    level.with(states, |collision| {
        let hit = collision.sweep(origin, origin, &body, Contents::PLAYER_SOLID);
        !hit.start_solid
    })
}

/// Where the character `who`, who comes into this cell, stands: at the first of
/// `origins` where there is room, on the ground under it. The origins are in metres, and
/// the answer is in units.
pub(crate) fn room_at(world: &mut World, who: SimId, origins: &[Vec3]) -> Option<Vec3> {
    let (people, vehicles) = (people(world), vehicles(world));
    let soles: Vec<Vec3> = (origins.iter())
        .map(|&[x, y, z]| [x, y, z + motion::SOLE_Z * UNIT])
        .collect();
    let here = (None, &RigidState::default());
    Some(way_out(world, &people, who, &vehicles, here, &soles)?.0)
}

/// Puts the character `who`, who has just come into this cell, at `origin`, in units. It
/// walks on from there.
pub(crate) fn put_beside(world: &mut World, who: SimId, origin: Vec3) {
    let mut all = world.kept::<(&Id, &mut Player)>();
    for (id, mut player) in all.iter_mut(world) {
        if id.0 == who {
            player.0.origin = origin;
            player.0.ground = None;
        }
    }
}
