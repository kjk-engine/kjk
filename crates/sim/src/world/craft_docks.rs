//! How crafts dock at each other and leave the port again.
//!
//! The pilot asks with the key `vehicle_buttons::DOCK`. When a port of the
//! pilot's craft is close enough to a port of another craft, looks at it and is
//! slow enough, the other craft catches it. From then on it is attached to the
//! other craft ([`Attached`]) and its own handling rests. The port draws it in
//! until the two ports are at the same place. When the pilot asks again, the port
//! lets go and pushes the craft away. A port does not take a craft of the enemy
//! unless that port belongs to a craft that is out of action.
//!
//! A craft with a tractor beam docks another one by force. While the beam is on it
//! takes hold of an enemy or of a craft that is out of action, pulls it to a free
//! port and keeps it there ([`AttachSlot::Held`]). Only the pilot of the craft with
//! the beam can let it go again, which ends the beam. A boarding pod does the reverse.
//! Its port breaks
//! through the hull at a hardpoint of the kind `breach`, and it docks there like at
//! any other port.
//!
//! A docked craft with an AI pilot waits at its carrier. When an enemy is within the range of
//! the carrier's sensors, the carrier lets its crafts go one after the other ([`launches`]).
//!
//! A client that runs ahead of the host docks the craft that its own player
//! steers in the same way. Only the host takes hold of a craft with a beam.

use std::cell::LazyCell;
use std::sync::Arc;

use bevy_ecs::prelude::{Entity, Has, With, World};
use sim_core::events::topics;
use sim_core::math::{self, fmax_f64};
use sim_core::quat::{DVec3, dot};
use sim_core::{CraftPos, DetQuat, SimId};
use sim_world::craft::{
    AttachSlot, Attached, Choice, Contact, CraftBody, CraftPilot, CraftSystems, Order, RigidState,
    Seats, vehicle_buttons,
};
use sim_world::travel::Travel;
use sim_world::{Clock, Id};
use vehicle_api::{Beam, DockPort, HardpointDef, Ramp, VehicleCatalog, VehicleDef};

use super::craft_fittings::Fittings;
use super::craft_news::CraftNews;
use super::craft_sky::{Flight, flight_now};
use super::craft_stages::MAX_DEPTH;
use super::scripts::Scripts;
use super::{Avatar, Inputs, RuleBookRes, Static, StepReason, mod_campaign, mod_factions};
use crate::components::ModComponentTables;
use crate::events::Told;
use crate::input::Seat;
use crate::kept::KeepsQueries as _;
use crate::notice::{Notice, Notices};
use crate::script::mods::{Refusal, refusals};

/// A craft as docking sees it.
#[derive(Clone, Copy)]
pub(super) struct Craft {
    entity: Entity,
    pub id: SimId,
    pub craft: CraftBody,
    pub on: Option<Attached>,
    /// The character that steers it.
    pub pilot: Option<SimId>,
    pub is_disabled: bool,
    /// The tractor beam that is on now.
    beam: Option<Beam>,
}

/// How a craft is held by another one.
#[derive(Clone, Copy)]
struct Hold {
    parent: SimId,
    /// The port of the other craft.
    theirs: u8,
    /// The port of the craft itself.
    own: u8,
    by_force: bool,
}

impl Craft {
    fn asks(&self) -> bool {
        self.craft.control.buttons & vehicle_buttons::DOCK != 0
    }

    fn held(&self) -> Option<Hold> {
        let slot = self.on?.slot;
        let (Contact::Docked(parent, theirs), Some(own)) = (self.craft.contact, slot.port()) else {
            return None;
        };
        Some(Hold {
            parent,
            theirs,
            own,
            by_force: matches!(slot, AttachSlot::Held(_)),
        })
    }

    /// The craft that holds this one by force.
    fn captor(&self) -> Option<SimId> {
        self.held()
            .filter(|hold| hold.by_force)
            .map(|hold| hold.parent)
    }

    fn vehicle<'c>(&self, catalog: &'c VehicleCatalog) -> Option<&'c VehicleDef> {
        catalog.vehicle(self.craft.class)
    }
}

/// Crafts dock and leave their ports (`craft_stages::vehicle_systems`).
pub(super) fn docks(world: &mut World) {
    let clock = *world.resource::<Clock>();
    if clock.msec == 0 {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let mut crafts = crafts(world, catalog);
    let is_busy = |craft: &Craft| craft.asks() || craft.held().is_some() || craft.beam.is_some();
    if !crafts.iter().any(is_busy) {
        return;
    }
    let players = players(world);
    let seat_of = |craft: &Craft| {
        let pilot = craft.pilot?;
        let at = players.iter().position(|(id, _)| *id == pilot)?;
        Some(players[at].1)
    };
    let predicting = clock.reason == StepReason::Predict;
    let rules = world.resource::<RuleBookRes>().0.vehicles.dock.clone();
    let limits = Limits::of(&rules);
    let seconds = f64::from(clock.msec) / 1_000.0;
    // The crafts that hold another one by force. Their dock key only lets that one go.
    let captors: Vec<SimId> = crafts.iter().filter_map(Craft::captor).collect();
    let is_captor = |craft: &Craft| captors.contains(&craft.id);
    let asks = |craft: &Craft| craft.asks() && craft.on.is_none() && !is_captor(craft);
    let beams = |craft: &Craft| craft.beam.is_some() && craft.on.is_none() && !is_captor(craft);
    // A client does not know what every other crew stands for.
    let looks = !predicting && crafts.iter().any(|craft| asks(craft) || beams(craft));
    let launched = match predicting {
        true => Vec::new(),
        false => launches(world, level.vehicles(), &crafts, clock),
    };
    let mut fittings = Fittings::default();
    let flight = looks.then(|| flight_now(world, level.vehicles(), &mut fittings));
    for at in 0..crafts.len() {
        let craft = crafts[at];
        let seat = seat_of(&craft);
        if predicting && seat.is_none() {
            continue;
        }
        let mut refused = None;
        let mut held = false;
        let changed = match craft.held() {
            Some(hold) => {
                let parent = crafts.iter().find(|other| other.id == hold.parent);
                if hold.by_force && craft.asks() {
                    refused = Some(Notice::CannotUse);
                    held = true;
                }
                match launched.contains(&craft.id) {
                    true => {
                        let speed = f64::from(rules.push_m_s);
                        Some(pushed(catalog, &craft, (parent, hold), speed))
                    }
                    false => stays(catalog, &craft, (parent, hold), &rules, seconds),
                }
            }
            None if asks(&craft) => {
                tell(world, catalog, &craft, None);
                let takes = |port: Port<'_>| state_of(world, port) < TAKES_NOBODY;
                // A client does not know who is a member of a faction.
                let lets_in = |port: Port<'_>| {
                    predicting || mod_factions::lets_dock(world, craft.id, port.1.access())
                };
                let asked = (&limits, &takes as AsksPort<'_>, &lets_in as AsksPort<'_>);
                let caught = caught(catalog, &crafts, (at, flight.as_ref()), asked);
                caught.map_err(|notice| refused = Some(notice)).ok()
            }
            None => None,
        };
        if let Some(notice) = &refused {
            let why = if held { "held" } else { word(notice) };
            tell(world, catalog, &craft, Some(why));
        }
        if let (false, Some((seat, notice))) = (predicting, seat.zip(refused)) {
            world.resource_mut::<Notices>().0.push((seat, notice));
        }
        if let Some(now) = changed {
            crafts[at] = now;
            put(world, &now);
        }
    }
    // A beam that stays on would take hold of the same craft again.
    for craft in crafts
        .iter()
        .filter(|craft| craft.asks() && is_captor(craft))
    {
        let is_own = !predicting || seat_of(craft).is_some();
        if let (true, Some(_)) = (is_own, craft.beam)
            && let Some(mut systems) = world.get_mut::<CraftSystems>(craft.entity)
        {
            catalog.end_beam(&mut systems);
        }
    }
    let Some(flight) = flight else {
        return;
    };
    for at in 0..crafts.len() {
        let Some(beam) = crafts[at].beam.filter(|_| beams(&crafts[at])) else {
            continue;
        };
        let limits = (f64::from(beam.reach_m), f64::from(rules.beam_speed_m_s));
        let takes = |port: Port<'_>| state_of(world, port) < TAKES_NOBODY;
        let pulled = pulled(catalog, &crafts, (at, &flight), limits, &takes);
        if let Some((taken, now)) = pulled {
            crafts[taken] = now;
            put(world, &now);
        }
    }
}

/// The crafts that leave their carriers in this tick. A carrier lets one craft go every
/// `vehicles.dock.launch_every_ms`, and the one in its first port goes first.
///
/// The AI pilot of the craft wants to fight, and somebody whom it attacks is within the range of
/// the carrier's sensors. A pilot with the order to attack somebody leaves at any distance. A
/// boarding pod that broke through a hull stays there, and so does a craft that is held by force.
fn launches(
    world: &mut World,
    catalog: &Arc<VehicleCatalog>,
    crafts: &[Craft],
    clock: Clock,
) -> Vec<SimId> {
    let rules = &world.resource::<RuleBookRes>().0.vehicles.dock;
    let every_ms = rules.launch_every_ms.max(1);
    let msec = u64::from(clock.msec);
    // Every carrier has a time of its own, so that not all of them do it in the same tick.
    let is_due = |carrier: SimId| {
        let now = clock.time_ms + u64::from(carrier.0) * 397;
        now / every_ms != now.saturating_sub(msec) / every_ms
    };
    let mut waiting: Vec<(SimId, u8, SimId)> = (crafts.iter())
        // Whoever sits at the controls decides it.
        .filter(|craft| !craft.is_disabled && craft.pilot.is_none())
        .filter_map(|craft| {
            let hold = craft.held().filter(|hold| !hold.by_force)?;
            is_due(hold.parent).then_some((hold.parent, hold.theirs, craft.id))
        })
        .filter(|(carrier, port, _)| {
            let carrier = crafts.iter().find(|other| other.id == *carrier);
            let vehicle = carrier.and_then(|carrier| carrier.vehicle(catalog));
            let port = vehicle.and_then(|vehicle| vehicle.dock(*port));
            port.is_some_and(|port| !port.is_breach)
        })
        .collect();
    if waiting.is_empty() {
        return Vec::new();
    }
    let mut all = world.kept::<(&Id, &CraftPilot)>();
    let pilots: Vec<(SimId, CraftPilot)> = (all.iter(world))
        .filter(|(id, _)| waiting.iter().any(|(.., craft)| *craft == id.0))
        .filter(|(_, pilot)| {
            let wants = matches!(pilot.choice, Choice::Fight | Choice::CallForHelp);
            let may = pilot.order.is_free() || matches!(pilot.order, Order::Attack(_));
            wants && may && !pilot.stands_in
        })
        .map(|(id, pilot)| (id.0, *pilot))
        .collect();
    if pilots.is_empty() {
        return Vec::new();
    }
    let mut fittings = Fittings::default();
    let flight = flight_now(world, catalog, &mut fittings);
    waiting.retain(|(carrier, _, craft)| {
        let pilot = pilots.iter().find(|(id, _)| id == craft);
        let both = flight.find(*craft).zip(flight.find(*carrier));
        let (Some((_, pilot)), Some((own, carrier))) = (pilot, both) else {
            return false;
        };
        if let Order::Attack(target) = pilot.order {
            return flight.find(target).is_some();
        }
        let reach = f64::from(carrier.seen.vehicle.record.sensors_m);
        flight.list.iter().any(|other| {
            let way = other.seen.body.pos.minus(carrier.seen.body.pos);
            let way = way.map(f64::from);
            dot(way, way) <= reach * reach && !other.seen.is_disabled && flight.attacks(own, other)
        })
    });
    waiting.sort_unstable();
    waiting.dedup_by_key(|(carrier, ..)| *carrier);
    waiting.into_iter().map(|(.., craft)| craft).collect()
}

/// Docks each of `ships` at one of `carriers` at once. A ship gets the first free port that takes
/// it. A ship for which there is no port stays where it is.
pub(crate) fn berth(world: &mut World, ships: &[SimId], carriers: &[SimId]) {
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let mut crafts = crafts(world, catalog);
    for ship in ships {
        let Some(at) = crafts.iter().position(|craft| craft.id == *ship) else {
            continue;
        };
        let berth = carriers.iter().find_map(|carrier| {
            let nth = crafts.iter().position(|craft| craft.id == *carrier)?;
            let (own, theirs) = (crafts[at].vehicle(catalog)?, crafts[nth].vehicle(catalog)?);
            if !may_hold(&crafts, nth, *ship) {
                return None;
            }
            let is_free = |port: &DockPort| !is_taken(&crafts, *carrier, port.number);
            let free = theirs.docks().filter(|port| !port.is_breach);
            free.filter(is_free).find_map(|port| {
                let mine = own.docks().find(|mine| port.takes(mine))?;
                let local = mine.held_by(&port)?;
                let body = crafts[nth].craft.body.carry(&local)?;
                let on = Attached {
                    parent: *carrier,
                    slot: AttachSlot::Dock(mine.number),
                    local,
                };
                Some((on, port.number, body))
            })
        });
        let Some((on, port, body)) = berth else {
            continue;
        };
        let craft = &mut crafts[at];
        craft.craft.contact = Contact::Docked(on.parent, port);
        craft.craft.body = body;
        craft.on = Some(on);
        put(world, &crafts[at]);
    }
}

/// Why no port took a craft, as the mods read it.
fn word(notice: &Notice) -> &'static str {
    match notice {
        Notice::OutOfReach => "out_of_reach",
        Notice::NotAMember => "no_clearance",
        _ => "badly_placed",
    }
}

/// The craft `id` asks for a port, because a mod wants that. It is the same as when its pilot
/// presses the key. The events of the tick were gathered already.
pub(super) fn dock(world: &mut World, id: SimId) -> Result<(), Refusal> {
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let crafts = crafts(world, catalog);
    let at = (crafts.iter().position(|craft| craft.id == id)).ok_or(refusals::VEHICLE)?;
    let craft = crafts[at];
    if craft.on.is_some() || crafts.iter().any(|other| other.captor() == Some(id)) {
        return Err(refusals::NOT_NOW);
    }
    let limits = Limits::of(&world.resource::<RuleBookRes>().0.vehicles.dock);
    let mut fittings = Fittings::default();
    let flight = flight_now(world, level.vehicles(), &mut fittings);
    let takes = |port: Port<'_>| state_of(world, port) < TAKES_NOBODY;
    let lets_in = |port: Port<'_>| mod_factions::lets_dock(world, id, port.1.access());
    let asked_for = (&limits, &takes as AsksPort<'_>, &lets_in as AsksPort<'_>);
    let caught = caught(catalog, &crafts, (at, Some(&flight)), asked_for);
    mod_campaign::tell(world, asked(catalog, &craft, None));
    match caught {
        Ok(now) => {
            put(world, &now);
            Ok(())
        }
        Err(notice) => {
            let why = word(&notice);
            mod_campaign::tell(world, asked(catalog, &craft, Some(why)));
            Err(refusals::RANGE)
        }
    }
}

/// The craft `id` leaves its port, because a mod wants that. A craft that is held by force stays.
/// One that holds another by force lets that one go.
pub(super) fn undock(world: &mut World, id: SimId) -> Result<(), Refusal> {
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let crafts = crafts(world, catalog);
    let own = crafts.iter().find(|craft| craft.id == id);
    let own = own.ok_or(refusals::VEHICLE)?;
    let goes = match own.held() {
        Some(hold) if hold.by_force => return Err(refusals::NOT_NOW),
        Some(_) => own,
        None => {
            (crafts.iter().find(|other| other.captor() == Some(id))).ok_or(refusals::NOT_NOW)?
        }
    };
    let hold = goes.held().ok_or(refusals::NOT_NOW)?;
    let parent = crafts.iter().find(|other| other.id == hold.parent);
    let push_m_s = world.resource::<RuleBookRes>().0.vehicles.dock.push_m_s;
    let gone = pushed(catalog, goes, (parent, hold), f64::from(push_m_s));
    put(world, &gone);
    if goes.id != id
        && let Some(mut systems) = world.get_mut::<CraftSystems>(own.entity)
    {
        catalog.end_beam(&mut systems);
    }
    Ok(())
}

/// `craft` free again, pushed out of the port that held it.
fn pushed(
    catalog: &VehicleCatalog,
    craft: &Craft,
    (parent, hold): (Option<&Craft>, Hold),
    speed: f64,
) -> Craft {
    let Some(parent) = parent else {
        return let_go(*craft, [0.0; 3]);
    };
    let port = parent
        .vehicle(catalog)
        .and_then(|vehicle| vehicle.dock(hold.theirs));
    let out = port.map_or([0.0; 3], |port| port.out());
    let push = parent.craft.body.rot.turn(out);
    let_go(*craft, push.map(|part| part * speed))
}

/// Tells the mods that a craft asked for a port, or why no port took it.
fn tell(world: &mut World, catalog: &VehicleCatalog, craft: &Craft, refused: Option<&str>) {
    let mut news = world.resource_mut::<CraftNews>();
    if news.is_heard() {
        news.tell(asked(catalog, craft, refused));
    }
}

/// The event that a craft asked for a port, or that no port took it because of `refused`.
fn asked(catalog: &VehicleCatalog, craft: &Craft, refused: Option<&str>) -> Told {
    let name = craft.vehicle(catalog).map_or("", |vehicle| &vehicle.name);
    let mut facts = vec![("vehicle", name)];
    facts.extend(refused.map(|why| ("reason", why)));
    let topic = match refused {
        Some(_) => topics::SPACE_DOCK_REFUSED,
        None => topics::SPACE_DOCK_REQUESTED,
    };
    Told::new(topic, [Some(craft.id.0), None], &facts)
}

pub(super) fn put(world: &mut World, craft: &Craft) {
    let mut em = world.entity_mut(craft.entity);
    em.insert(craft.craft);
    match craft.on {
        Some(on) => em.insert(on),
        None => em.remove::<Attached>(),
    };
}

/// The craft `craft` one tick later, which `parent` holds as `hold` says. It is drawn to its
/// place or gets free again. The answer is none when nothing changes.
fn stays(
    catalog: &VehicleCatalog,
    craft: &Craft,
    (parent, hold): (Option<&Craft>, Hold),
    rules: &rules::VehiclesDockRules,
    seconds: f64,
) -> Option<Craft> {
    // The other craft is gone.
    let Some(parent) = parent else {
        return Some(let_go(*craft, [0.0; 3]));
    };
    let asked = match hold.by_force {
        true => parent.asks(),
        false => craft.asks(),
    };
    if asked {
        let speed = f64::from(rules.push_m_s);
        return Some(pushed(catalog, craft, (Some(parent), hold), speed));
    }
    let place = held_at(catalog, craft, parent, (hold.theirs, hold.own));
    let is_there = craft.on.map(|on| on.local) == place;
    let (mut way, mut turn) = (f64::from(rules.draw_m_s), rules.turn_deg_s);
    if hold.by_force {
        match parent.beam {
            _ if parent.is_disabled => return Some(let_go(*craft, [0.0; 3])),
            // The beam has ended on the way to the port.
            None if !is_there => return Some(let_go(*craft, [0.0; 3])),
            Some(beam) if far(craft, place) > f64::from(rules.reach_m) => {
                (way, turn) = (f64::from(beam.pull_m_s), rules.beam_turn_deg_s);
            }
            _ => {}
        }
    }
    let place = place.filter(|_| !is_there)?;
    let turn = f64::from(turn).to_radians();
    Some(drawn(*craft, &place, [way * seconds, turn * seconds]))
}

/// How far `craft` is from `place`, in metres.
fn far(craft: &Craft, place: Option<RigidState>) -> f64 {
    let Some((on, place)) = craft.on.zip(place) else {
        return 0.0;
    };
    let way = place.pos.minus(on.local.pos).map(f64::from);
    dot(way, way).sqrt()
}

pub(super) fn crafts(world: &mut World, catalog: &VehicleCatalog) -> Vec<Craft> {
    let mut rows = world.kept::<(
        Entity,
        &Id,
        &CraftBody,
        Option<&Attached>,
        Option<&Seats>,
        Option<&CraftSystems>,
    )>();
    let mut crafts: Vec<Craft> = (rows.iter(world))
        .map(|(entity, id, craft, on, seats, systems)| {
            let vehicle = catalog.vehicle(craft.class);
            let is_disabled = vehicle.is_some_and(|vehicle| vehicle.is_disabled(systems));
            Craft {
                entity,
                id: id.0,
                craft: *craft,
                on: on.copied(),
                pilot: (vehicle.zip(seats))
                    .and_then(|(vehicle, seats)| seats.0[vehicle.steering(seats)?].occupant),
                is_disabled,
                beam: (systems.filter(|_| !is_disabled)).and_then(|systems| catalog.beam(systems)),
            }
        })
        .collect();
    crafts.sort_unstable_by_key(|craft| craft.id);
    crafts
}

/// The characters that a player with a command moves in this tick.
pub(super) fn players(world: &mut World) -> Vec<(SimId, Seat)> {
    let lent = super::lent(&world.resource::<Scripts>().state.party);
    let mut rows = world.kept::<(&Id, Option<&Avatar>, &Attached)>();
    let inputs = &world.resource::<Inputs>().0;
    (rows.iter(world))
        .filter_map(|(id, avatar, _)| {
            let seat = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent)?;
            inputs.get(seat).map(|_| (id.0, seat))
        })
        .collect()
}

/// `craft` free again, with `push` in metres per second on top of its speed.
pub(super) fn let_go(mut craft: Craft, push: DVec3) -> Craft {
    craft.on = None;
    craft.craft.contact = Contact::Free;
    for (own, push) in craft.craft.body.vel.iter_mut().zip(push) {
        *own += push as f32;
    }
    craft
}

/// Where `craft` is at last, seen from `parent`. A craft whose record has no
/// such port stays where it is.
fn held_at(
    catalog: &VehicleCatalog,
    craft: &Craft,
    parent: &Craft,
    (theirs, own): (u8, u8),
) -> Option<RigidState> {
    let own = craft.vehicle(catalog)?.dock(own)?;
    own.held_by(&parent.vehicle(catalog)?.dock(theirs)?)
}

/// `craft` one tick closer to `held`. It gets to its place and to its direction
/// at the same time. `step` is how far it goes in this tick in metres, and how
/// far it turns in radians.
fn drawn(mut craft: Craft, held: &RigidState, [way, turn]: [f64; 2]) -> Craft {
    let Some(on) = &mut craft.on else {
        return craft;
    };
    let apart = held.pos.minus(on.local.pos).map(f64::from);
    let left = fmax_f64(
        dot(apart, apart).sqrt() / fmax_f64(way, f64::MIN_POSITIVE),
        on.local.rot.apart(held.rot) / fmax_f64(turn, f64::MIN_POSITIVE),
    );
    on.local = match on.local.pos.past(apart.map(|part| part / left)) {
        Some(pos) if left > 1.0 => RigidState::at(pos, on.local.rot.towards(held.rot, 1.0 / left)),
        _ => *held,
    };
    craft
}

/// When a port catches a ship.
struct Limits {
    reach_m: f64,
    /// The cosine of the largest angle.
    least_cos: f64,
    speed_m_s: f64,
}

impl Limits {
    fn of(rules: &rules::VehiclesDockRules) -> Self {
        Self {
            reach_m: f64::from(rules.reach_m),
            least_cos: f64::from(collision::trig::sin_cos_deg(rules.angle_deg).1),
            speed_m_s: f64::from(rules.speed_m_s),
        }
    }
}

/// Whether another craft is at the port `port` of the craft `id`.
fn is_taken(crafts: &[Craft], id: SimId, port: u8) -> bool {
    (crafts.iter()).any(|other| {
        other.held().is_some_and(|hold| {
            (hold.parent, hold.theirs) == (id, port) || (other.id, hold.own) == (id, port)
        })
    })
}

/// Whether the crews of the crafts `a` and `b` are enemies.
fn are_enemies(flight: &Flight<'_>, a: SimId, b: SimId) -> bool {
    let both = flight.find(a).zip(flight.find(b));
    both.is_some_and(|(a, b)| flight.is_against(a, b) || flight.is_against(b, a))
}

/// A port, with the craft that has it.
type Port<'a> = (SimId, &'a HardpointDef);

/// An answer for a port.
type AsksPort<'a> = &'a dyn Fn(Port<'_>) -> bool;

/// The craft at `at` in the port that catches it. Of several ports the nearest
/// one does. `flight` is none on a client, which does not know who is an enemy. `takes` says
/// whether a port joins with any other at all, and `lets_in` whether this port of another craft
/// takes the craft.
fn caught(
    catalog: &VehicleCatalog,
    crafts: &[Craft],
    (at, flight): (usize, Option<&Flight<'_>>),
    (limits, takes, lets_in): (&Limits, AsksPort<'_>, AsksPort<'_>),
) -> Result<Craft, Notice> {
    let craft = crafts[at];
    let own = craft.vehicle(catalog).ok_or(Notice::CannotUse)?;
    let mut nearest: Option<(f64, usize, DockPort, DockPort)> = None;
    let mut is_member = true;
    for mine in own
        .docks()
        .filter(|port| !is_taken(crafts, craft.id, port.number))
        .filter(|port| takes((craft.id, &own.hardpoints[usize::from(port.number)])))
    {
        let here = craft.craft.body.point(mine.at.pos.metres_f32());
        for (nth, other) in crafts.iter().enumerate() {
            let Some(vehicle) = other.vehicle(catalog).filter(|_| nth != at) else {
                continue;
            };
            for theirs in vehicle.docks() {
                let there = other.craft.body.point(theirs.at.pos.metres_f32());
                let way: DVec3 = std::array::from_fn(|axis| there[axis] - here[axis]);
                let far = dot(way, way);
                let closer = nearest.as_ref().is_none_or(|(least, ..)| far < *least);
                let is_in_reach = far <= limits.reach_m * limits.reach_m;
                if !closer || !is_in_reach || !theirs.takes(&mine) {
                    continue;
                }
                // The crew of the other craft opens its ports only to friends.
                let is_shut = !theirs.is_breach
                    && !other.is_disabled
                    && flight.is_some_and(|flight| are_enemies(flight, craft.id, other.id));
                let is_free = !is_taken(crafts, other.id, theirs.number);
                if is_shut || !is_free || !may_hold(crafts, nth, craft.id) {
                    continue;
                }
                let port = (other.id, &vehicle.hardpoints[usize::from(theirs.number)]);
                if !other.is_disabled && !(takes(port) && lets_in(port)) {
                    is_member = false;
                    continue;
                }
                nearest = Some((far, nth, mine, theirs));
            }
        }
    }
    let (_, nth, mine, theirs) = nearest.ok_or(match is_member {
        true => Notice::OutOfReach,
        false => Notice::NotAMember,
    })?;
    let (own, other) = (&craft.craft.body, &crafts[nth].craft.body);
    let along = |body: &RigidState, way: DVec3| body.rot.turn(way);
    let facing = -dot(along(own, mine.out()), along(other, theirs.out()));
    let upright = dot(along(own, mine.up()), along(other, theirs.up()));
    let [mine_vel, their_vel] = [(own, &mine), (other, &theirs)]
        .map(|(body, port)| body.velocity_at(port.at.pos.metres_f32()));
    let speed: DVec3 =
        std::array::from_fn(|axis| f64::from(mine_vel[axis]) - f64::from(their_vel[axis]));
    let slow = dot(speed, speed) <= limits.speed_m_s * limits.speed_m_s;
    if facing < limits.least_cos || upright < limits.least_cos || !slow {
        return Err(Notice::CannotUse);
    }
    let local = seen_from(other, own).ok_or(Notice::CannotUse)?;
    let mut now = craft;
    now.craft.contact = Contact::Docked(crafts[nth].id, theirs.number);
    now.on = Some(Attached {
        parent: crafts[nth].id,
        slot: AttachSlot::Dock(mine.number),
        local,
    });
    Ok(now)
}

/// The craft that the tractor beam of the craft at `at` takes hold of, with its place in
/// `crafts`. It is the one that the missiles of the pilot are being locked on, or else the
/// nearest enemy, craft out of action or object that nobody flies. It flies in front of a port that takes one of its
/// own ports, not farther than `reach_m` away and not faster than `most_m_s` seen from the
/// craft with the beam. `takes` says whether a port of the craft with the beam joins with any
/// other at all.
fn pulled(
    catalog: &VehicleCatalog,
    crafts: &[Craft],
    (at, flight): (usize, &Flight<'_>),
    (reach_m, most_m_s): (f64, f64),
    takes: AsksPort<'_>,
) -> Option<(usize, Craft)> {
    let captor = &crafts[at];
    let own = &captor.craft.body;
    let lock = flight.find(captor.id)?.lock;
    let vehicle = captor.vehicle(catalog)?;
    let ports: Vec<DockPort> = (vehicle.docks())
        .filter(|port| !port.is_breach && !is_taken(crafts, captor.id, port.number))
        .filter(|port| takes((captor.id, &vehicle.hardpoints[usize::from(port.number)])))
        .collect();
    let mut nearest: Option<(f64, usize, DockPort, DockPort)> = None;
    for (nth, other) in crafts.iter().enumerate() {
        let is_free = other.on.is_none() && other.craft.contact == Contact::Free;
        if nth == at || !is_free || lock.is_some_and(|lock| lock != other.id) {
            continue;
        }
        let Some(kind) = other.vehicle(catalog) else {
            continue;
        };
        // This goes through all crafts, so it is only asked for one that is close enough.
        let may_take = LazyCell::new(|| {
            let is_wanted = lock.is_some()
                || other.is_disabled
                || kind.object.is_some()
                || are_enemies(flight, captor.id, other.id);
            is_wanted && may_hold(crafts, at, other.id)
        });
        let speed: DVec3 = std::array::from_fn(|axis| {
            f64::from(other.craft.body.vel[axis]) - f64::from(own.vel[axis])
        });
        if dot(speed, speed) > most_m_s * most_m_s {
            continue;
        }
        for port in &ports {
            let here = own.point(port.at.pos.metres_f32());
            let out = own.rot.turn(port.out());
            for theirs in kind.docks().filter(|theirs| port.takes(theirs)) {
                let there = other.craft.body.point(theirs.at.pos.metres_f32());
                let way: DVec3 = std::array::from_fn(|axis| there[axis] - here[axis]);
                let far = dot(way, way);
                let closer = nearest.as_ref().is_none_or(|(least, ..)| far < *least);
                let is_in_reach = far <= reach_m * reach_m && dot(way, out) > 0.0;
                if closer && is_in_reach && *may_take && !is_taken(crafts, other.id, theirs.number)
                {
                    nearest = Some((far, nth, *port, theirs));
                }
            }
        }
    }
    let (_, nth, port, theirs) = nearest?;
    let mut now = crafts[nth];
    now.craft.contact = Contact::Docked(captor.id, port.number);
    now.on = Some(Attached {
        parent: captor.id,
        slot: AttachSlot::Held(theirs.number),
        local: seen_from(own, &now.craft.body)?,
    });
    Some((nth, now))
}

/// Whether the craft at `at` can hold `craft`: it is not held by `craft` itself,
/// and the chain of crafts that hold each other does not get too long.
pub(super) fn may_hold(crafts: &[Craft], at: usize, craft: SimId) -> bool {
    // The craft with everything that holds it, from the inside to the outside.
    let chain = |from: &Craft| -> Vec<SimId> {
        let next = |on: &Craft| {
            let parent = on.on?.parent;
            crafts.iter().find(|other| other.id == parent).copied()
        };
        std::iter::successors(Some(*from), next)
            .take(MAX_DEPTH)
            .map(|on| on.id)
            .collect()
    };
    let above = chain(&crafts[at]);
    let below = (crafts.iter())
        .filter_map(|other| chain(other).iter().position(|id| *id == craft))
        .fold(0, usize::max);
    !above.contains(&craft) && above.len() + below < MAX_DEPTH
}

/// `body` as `parent` sees it, standing still there.
pub(super) fn seen_from(parent: &RigidState, body: &RigidState) -> Option<RigidState> {
    let into = parent.rot.inverse();
    let way = into.turn(body.pos.minus(parent.pos).map(f64::from));
    let pos = CraftPos::from_metres(way)?;
    let rot: DetQuat = into.after(body.rot);
    Some(RigidState::at(pos, rot))
}

/// The crafts of the cell that let down their ramps, each with its ramps, by rising
/// number. They stand still on the ground and do not get ready to take off.
pub(crate) fn ramps_down(world: &mut World) -> Vec<(SimId, Vec<Ramp>)> {
    let level = world.resource::<Static>().0.clone();
    let most = world.resource::<RuleBookRes>().0.vehicles.dock.ramp_m_s;
    let mut all = world.kept::<(&Id, &CraftBody, Has<Travel>, Has<Attached>)>();
    let mut down: Vec<(SimId, Vec<Ramp>)> = (all.iter(world))
        .filter(|(_, craft, travels, is_held)| {
            let speed = craft.body.vel;
            let stands = craft.contact == Contact::Ground && math::length(speed) <= most;
            stands && !travels && !is_held
        })
        .filter_map(|(id, craft, ..)| {
            let vehicle = level.vehicles().vehicle(craft.class)?;
            Some((id.0, vehicle.ramps().collect()))
        })
        .filter(|(_, ramps): &(SimId, Vec<Ramp>)| !ramps.is_empty())
        .collect();
    down.sort_unstable_by_key(|(id, _)| *id);
    down
}

/// Two crafts that are joined at their ports, for the doorway between their
/// insides. A craft that is still drawn in is not among them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Joined {
    pub craft: SimId,
    pub port: DockPort,
    pub parent: SimId,
    pub parent_port: DockPort,
    /// One of the two was joined to the other one by force: with a tractor beam, or by
    /// boarders who broke through its hull.
    pub by_force: bool,
    /// A mod has shut one of the two ports, so nobody walks through.
    pub is_shut: bool,
}

/// Nobody walks through the doorway of a port with this state or a higher one.
const SHUT: u8 = 1;

/// A port with this state or a higher one takes no ship.
const TAKES_NOBODY: u8 = 2;

/// What a component of a mod says about the port `port` of the craft `craft`
/// (`HardpointRecord::shut_by`). It is 0 when no mod says anything.
fn state_of(world: &World, (craft, port): (SimId, &HardpointDef)) -> u8 {
    let tables = world.get_resource::<ModComponentTables>();
    said_of(tables, port.record.shut_by.as_deref(), craft)
}

/// The first byte that the craft `craft` has in the component `name` of a mod, such as
/// `my_mod:hatch`. It is 0 when no mod says anything.
pub(super) fn said_of(tables: Option<&ModComponentTables>, name: Option<&str>, craft: SimId) -> u8 {
    let Some((owner, own)) = name.and_then(vehicle_api::component) else {
        return 0;
    };
    let Some(tables) = tables else {
        return 0;
    };
    let mut all = tables.descriptors().iter();
    let table = all.position(|of| of.mod_id == owner && of.component_id == own);
    let row = table.and_then(|table| tables.get(table, craft));
    row.and_then(|row| row.first().copied()).unwrap_or(0)
}

/// Every craft of the cell that is in its place at a port, by rising number.
pub(crate) fn joined(world: &mut World) -> Vec<Joined> {
    let mut held = world.kept_filtered::<&Attached, With<CraftBody>>();
    if !held.iter(world).any(|on| on.slot.port().is_some()) {
        return Vec::new();
    }
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let crafts = crafts(world, catalog);
    (crafts.iter())
        .filter_map(|craft| {
            let hold = craft.held()?;
            let parent = crafts.iter().find(|other| other.id == hold.parent)?;
            let port = craft.vehicle(catalog)?.dock(hold.own)?;
            let parent_port = parent.vehicle(catalog)?.dock(hold.theirs)?;
            let there = port.held_by(&parent_port)?;
            let is_shut = [(craft, port.number), (parent, parent_port.number)]
                .into_iter()
                .any(|(of, number)| {
                    let vehicle = of.vehicle(catalog);
                    let port = vehicle.and_then(|own| own.hardpoints.get(usize::from(number)));
                    port.is_some_and(|port| state_of(world, (of.id, port)) >= SHUT)
                });
            (craft.on?.local == there).then_some(Joined {
                craft: craft.id,
                port,
                parent: parent.id,
                parent_port,
                by_force: hold.by_force || parent_port.is_breach,
                is_shut,
            })
        })
        .collect()
}
