//! Tells the mods what happens to vehicles (`sim_core::events::topics`), and how ships dock and
//! what their sensors find.
//!
//! The simulation looks at the crafts at the start of a tick and at its end, and what is
//! different becomes an event. Only what nobody can see afterwards is noted in between, such as
//! who hit whom. Without a mod or a host that listens, none of this happens.
//!
//! The records of vehicles can name scripts of the games for the same events
//! (`vehicle_api::scripts`). They run in the next step.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::{Resource, World};
use script_ncs::vm::ObjectId;
use sim_core::craft::CraftHarm;
use sim_core::events::{fact, topics};
use sim_core::math::dot;
use sim_core::{CraftPos, InternId, SimId};
use sim_world::contacts::{ContactLevel, SensorContact};
use sim_world::craft::{
    AttachSlot, Attached, Cargo, Contact, CraftBody, CraftHit, CraftPilot, CraftSystems, Order,
    Presence, Seats,
};
use sim_world::{Clock, Id};
use vehicle_api::{VehicleCatalog, VehicleDef, scripts};

use super::scripts::Scripts;
use super::{RuleBookRes, Static, StepReason, craft_seats, mod_campaign};
use crate::components::ModComponentTables;
use crate::events::{KeptEvents, Told, is_heard};
use crate::hooks::Hooks;
use crate::script::{Pending, State, last};

/// How well a part works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Works {
    Well,
    Worse,
    Not,
}

impl Works {
    fn of(integrity: u16, worn_at: u16) -> Self {
        match integrity {
            0 => Self::Not,
            points if points < worn_at => Self::Worse,
            _ => Self::Well,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Well => "working",
            Self::Worse => "worn",
            Self::Not => "broken",
        }
    }
}

/// What the events of a craft are about.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Look {
    class: InternId,
    is_out: bool,
    /// Who sits in each seat, and whether the player of that character lost the connection.
    seats: Vec<(Option<SimId>, bool)>,
    /// Each hardpoint with a part, and how well that part works.
    parts: Vec<(InternId, Works)>,
    /// The craft at whose port it is, the number of that port, and whether it is there by
    /// force.
    dock: Option<(SimId, u8, bool)>,
    /// The place that its AI pilot was sent to, when it is there.
    there: Option<CraftPos>,
}

/// What the sensors of the craft `own` learned about `other`. None stands for a craft that they
/// do not see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sighting {
    own: SimId,
    other: SimId,
    was: Option<ContactLevel>,
    now: Option<ContactLevel>,
}

/// All hits of one craft on another in a tick.
#[derive(Debug, Clone, PartialEq)]
struct Dealt {
    craft: SimId,
    attacker: SimId,
    shield: i32,
    hull: i32,
    overkill: i32,
    /// The hit that took the most points away, and how many.
    strongest: (i32, CraftHit),
    /// The craft went out of action with one of the hits.
    fells: bool,
    /// The hardpoints whose parts work worse because of one of the hits.
    breaks: Vec<InternId>,
}

/// What the tick has to tell. Between two ticks there is nothing in it.
#[derive(Resource, Debug, Default)]
pub(crate) struct CraftNews {
    /// The crafts at the start of the tick, when somebody listens.
    before: Option<BTreeMap<SimId, Look>>,
    dealt: Vec<Dealt>,
    told: Vec<Told>,
    /// The crafts whose sensors are of interest, when somebody listens to what they find.
    seers: BTreeSet<SimId>,
    sightings: Vec<Sighting>,
}

impl CraftNews {
    /// Whether somebody listens in this tick.
    pub fn is_heard(&self) -> bool {
        self.before.is_some()
    }

    /// Notes what a hit did: `harm`, the points of damage that the hull had none left for, and
    /// whether the craft went out of action. A part works worse below `worn_at`.
    pub fn note(
        &mut self,
        hit: &CraftHit,
        harm: &CraftHarm,
        (overkill, fells): (i32, bool),
        vehicle: &VehicleDef,
        worn_at: u16,
    ) {
        let (craft, attacker) = (hit.craft, hit.shot.shooter);
        let same = |dealt: &Dealt| dealt.craft == craft && dealt.attacker == attacker;
        let at = (self.dealt.iter().position(same)).unwrap_or_else(|| {
            self.dealt.push(Dealt {
                craft,
                attacker,
                shield: 0,
                hull: 0,
                overkill: 0,
                strongest: (-1, *hit),
                fells: false,
                breaks: Vec::new(),
            });
            self.dealt.len() - 1
        });
        let dealt = &mut self.dealt[at];
        dealt.shield = dealt.shield.saturating_add(harm.shield);
        dealt.hull = dealt.hull.saturating_add(harm.hull);
        dealt.overkill = dealt.overkill.saturating_add(overkill);
        dealt.fells |= fells;
        let points = harm.shield.saturating_add(harm.hull);
        if points > dealt.strongest.0 {
            dealt.strongest = (points, *hit);
        }
        let left = harm.part_left.saturating_sub(harm.integrity);
        if Works::of(harm.part_left, worn_at) != Works::of(left, worn_at) {
            let place = harm
                .part
                .and_then(|nth| vehicle.hardpoints.get(usize::from(nth)));
            dealt.breaks.extend(place.map(|place| place.id));
        }
    }

    pub fn tell(&mut self, told: Told) {
        self.told.push(told);
    }

    /// Notes what the sensors of `own` know now, and what they knew before. Both lists are by
    /// rising number of the other crafts.
    pub fn compare(&mut self, own: SimId, known: &[SensorContact], found: &[SensorContact]) {
        if !self.seers.contains(&own) {
            return;
        }
        let level = |list: &[SensorContact], other: SimId| {
            let at = list.binary_search_by_key(&other, |contact| contact.craft);
            Some(list[at.ok()?].level)
        };
        let gone = (known.iter()).filter(|contact| level(found, contact.craft).is_none());
        let changed =
            (found.iter()).filter(|contact| level(known, contact.craft) != Some(contact.level));
        let sightings = gone.chain(changed).map(|contact| Sighting {
            own,
            other: contact.craft,
            was: level(known, contact.craft),
            now: level(found, contact.craft),
        });
        self.sightings.extend(sightings);
    }
}

/// How the crafts are now, or only the craft `only`.
fn looks(world: &mut World, only: Option<SimId>) -> BTreeMap<SimId, Look> {
    let level = world.resource::<Static>().0.clone();
    let book = &world.resource::<RuleBookRes>().0;
    let (worn_at, arrive_m) = (book.vehicles.guns.worn_at, book.vehicles.orders.arrive_m);
    let mut crafts = world.query::<(
        &Id,
        &CraftBody,
        Option<&CraftSystems>,
        Option<&Seats>,
        Option<&Attached>,
        Option<&CraftPilot>,
    )>();
    let mut looks = BTreeMap::new();
    for (id, craft, systems, seats, on, pilot) in crafts.iter(world) {
        if only.is_some_and(|only| only != id.0) {
            continue;
        }
        let sent = pilot.and_then(|pilot| match pilot.order {
            Order::Hold(place) | Order::Go(place) => Some(place),
            _ => None,
        });
        let vehicle = level.vehicles().vehicle(craft.class);
        let seats = seats.into_iter().flat_map(|seats| &seats.0);
        let parts = systems.into_iter().flat_map(|systems| &systems.parts);
        let look = Look {
            class: craft.class,
            is_out: vehicle.is_some_and(|vehicle| vehicle.is_disabled(systems)),
            seats: seats
                .map(|seat| (seat.occupant, matches!(seat.player, Presence::Away(_))))
                .collect(),
            parts: parts
                .map(|part| (part.hardpoint, Works::of(part.integrity, worn_at)))
                .collect(),
            dock: match (craft.contact, on.map(|on| on.slot)) {
                (Contact::Docked(parent, port), Some(AttachSlot::Dock(_))) => {
                    Some((parent, port, false))
                }
                (Contact::Docked(parent, port), Some(AttachSlot::Held(_))) => {
                    Some((parent, port, true))
                }
                _ => None,
            },
            there: sent.filter(|place| {
                let way = place.minus(craft.body.pos);
                dot(way, way) <= arrive_m * arrive_m
            }),
        };
        looks.insert(id.0, look);
    }
    looks
}

/// Whether a mod or a host listens to one of `topics`.
fn anybody_listens(world: &World, topics: &[&str]) -> bool {
    let is_kept = world.resource::<KeptEvents>().0.is_some();
    let hooks = world.resource::<Hooks>();
    is_kept
        || !hooks.event_hooks.is_empty()
            && (topics.iter()).any(|topic| is_heard(hooks, false, topic))
}

/// Whether the records of vehicles have scripts for what happens to them, and the level has
/// scripts at all.
fn scripts_listen(world: &World) -> bool {
    let level = &world.resource::<Static>().0;
    level.vehicles().has_scripts() && level.scripts().is_some()
}

/// The crafts with a player on board, those with an inside where players can be, and those with
/// a component of a mod.
fn seers(world: &mut World) -> BTreeSet<SimId> {
    let mut crafts = world.query::<(&Id, &Seats)>();
    let is_player = |seats: &Seats| (seats.0.iter()).any(|seat| seat.player != Presence::Never);
    let mut seers: BTreeSet<SimId> = (crafts.iter(world))
        .filter(|(_, seats)| is_player(seats))
        .map(|(id, _)| id.0)
        .collect();
    seers.extend(world.resource::<craft_seats::Insides>().crafts());
    let tables = world.resource::<ModComponentTables>();
    for table in 0..tables.descriptors().len() {
        let rows = tables.table_rows(table).into_iter().flatten();
        seers.extend(rows.map(|(id, _)| *id));
    }
    seers
}

/// The first stage of the vehicles looks at the crafts, before anybody does anything.
pub(super) fn look(world: &mut World) {
    let is_authority = world.resource::<Clock>().reason != StepReason::Predict;
    let hears_sensors = is_authority && anybody_listens(world, &topics::OF_CONTACTS);
    let hears = hears_sensors
        || is_authority
            && (scripts_listen(world)
                || anybody_listens(world, &topics::OF_VEHICLES)
                || anybody_listens(world, &topics::OF_DOCKS)
                || anybody_listens(world, &topics::OF_OBJECTS));
    let before = hears.then(|| looks(world, None));
    let seers = match hears_sensors {
        true => seers(world),
        false => BTreeSet::new(),
    };
    let mut news = world.resource_mut::<CraftNews>();
    (news.before, news.seers) = (before, seers);
}

/// Every event of the tick, in the order of the crafts. The stage of the mods' events asks for
/// them.
pub(super) fn events(world: &mut World) -> Vec<Told> {
    let news = std::mem::take(&mut *world.resource_mut::<CraftNews>());
    let Some(before) = news.before else {
        return Vec::new();
    };
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let mut told = Vec::new();
    for dealt in &news.dealt {
        let class = before.get(&dealt.craft).map(|look| look.class);
        if let Some(vehicle) = class.and_then(|class| catalog.vehicle(class)) {
            told.push(hit(topics::VEHICLE_DAMAGED, catalog, vehicle, dealt));
        }
    }
    told.extend(news.told);
    let after = looks(world, None);
    for (id, now) in &after {
        if let Some(was) = before.get(id) {
            different(world, catalog, *id, (was, now), &news.dealt, &mut told);
        }
    }
    let class = |id: SimId| {
        let look = after.get(&id).or_else(|| before.get(&id))?;
        catalog.vehicle(look.class)
    };
    for sighting in &news.sightings {
        if let Some(own) = class(sighting.own) {
            seen(world, own, (sighting, class(sighting.other)), &mut told);
        }
    }
    told
}

/// Does `change` to the craft `id` after the events of the tick were gathered, and tells the mods
/// what is different with it now.
pub(super) fn after_change<R>(
    world: &mut World,
    id: SimId,
    change: impl FnOnce(&mut World) -> R,
) -> R {
    let hears = scripts_listen(world)
        || anybody_listens(world, &topics::OF_VEHICLES)
        || anybody_listens(world, &topics::OF_DOCKS);
    if !hears {
        return change(world);
    }
    let before = looks(world, Some(id));
    let done = change(world);
    let after = looks(world, Some(id));
    let level = world.resource::<Static>().0.clone();
    let mut told = Vec::new();
    if let (Some(was), Some(now)) = (before.get(&id), after.get(&id)) {
        different(world, level.vehicles(), id, (was, now), &[], &mut told);
    }
    for told in told {
        mod_campaign::tell(world, told);
    }
    done
}

/// The name of the event of a record's scripts for `topic`, and whether both crafts of the event
/// have it.
fn script_event(topic: &str) -> Option<(&'static str, bool)> {
    Some(match topic {
        topics::VEHICLE_ENTERED => (scripts::ENTERED, false),
        topics::VEHICLE_LEFT => (scripts::LEFT, false),
        topics::VEHICLE_DAMAGED => (scripts::DAMAGED, false),
        topics::VEHICLE_DISABLED => (scripts::DISABLED, false),
        topics::VEHICLE_DESTROYED | topics::SPACE_OBJECT_DESTROYED => (scripts::DESTROYED, false),
        topics::SPACE_OBJECT_INTERACTED => (scripts::USED, false),
        topics::SPACE_DOCK_GRANTED => (scripts::DOCKED, true),
        topics::SPACE_UNDOCKED => (scripts::UNDOCKED, true),
        _ => return None,
    })
}

/// Queues the scripts that the records of vehicles name for what happened. They run in the next
/// step, each with its vehicle as the caller.
pub(super) fn queue_scripts(world: &mut World, told: &[Told]) {
    if told.is_empty() || !scripts_listen(world) {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let state = &mut world.resource_mut::<Scripts>().into_inner().state;
    for told in told {
        let Some((event, is_for_both)) = script_event(told.topic) else {
            continue;
        };
        let named = |fact_name: &str| {
            let name = fact(&told.payload, fact_name)?;
            catalog.vehicle(InternId::of(name))
        };
        let [first, second] = told.actors;
        let ends = match event {
            scripts::USED => [(second, first, named("object")), (None, None, None)],
            _ => [
                (first, second, named("vehicle").or_else(|| named("object"))),
                (second, first, named("to").filter(|_| is_for_both)),
            ],
        };
        for (own, other, vehicle) in ends {
            let script = vehicle.and_then(|vehicle| vehicle.script(event));
            if let (Some(own), Some(script)) = (own, script) {
                queue_script(state, (own, other), (event, script), &told.payload);
            }
        }
    }
}

/// Queues `script` for what happened to the craft `own`, and notes who was the `other` in it.
fn queue_script(
    state: &mut State,
    (own, other): (SimId, Option<SimId>),
    (event, script): (&str, &str),
    payload: &[u8],
) {
    let points = |name| fact(payload, name).and_then(|value| value.parse::<i32>().ok());
    let roles: &[u8] = match event {
        scripts::USED => &[last::USED],
        scripts::DAMAGED => &[last::DAMAGER, last::ATTACKER],
        scripts::DISABLED | scripts::DESTROYED => &[last::KILLER],
        _ => &[],
    };
    for role in roles {
        match other {
            Some(other) => state.last.insert((own.0, *role), other.0),
            None => state.last.remove(&(own.0, *role)),
        };
    }
    if event == scripts::DAMAGED {
        let lost = ["shield", "hull"].into_iter().filter_map(points);
        let lost = lost.fold(0i32, i32::saturating_add);
        let lost = u32::try_from(lost).unwrap_or(0);
        state.last.insert((own.0, last::DAMAGE), lost);
    }
    let mut pending = Pending::new(script, ObjectId(own.0));
    pending.entering = other.map(|other| ObjectId(other.0));
    pending.origin_cell = state.current_cell;
    state.pending.push_back(pending);
}

/// What is different about the craft `id`, which was as `was` says and is as `now` says.
fn different(
    world: &mut World,
    catalog: &VehicleCatalog,
    id: SimId,
    (was, now): (&Look, &Look),
    dealt: &[Dealt],
    told: &mut Vec<Told>,
) {
    let Some(vehicle) = catalog.vehicle(now.class).filter(|_| was != now) else {
        return;
    };
    crew(world, (id, vehicle), was, now, told);
    parts(world, (id, vehicle), was, now, dealt, told);
    if was.dock != now.dock {
        let ends = [
            (topics::SPACE_UNDOCKED, was.dock),
            (topics::SPACE_DOCK_GRANTED, now.dock),
        ];
        for (topic, dock) in ends {
            told.extend(dock.map(|dock| at_port(world, topic, catalog, (id, vehicle), dock)));
        }
    }
    if now.is_out && !was.is_out {
        let by = dealt.iter().find(|dealt| dealt.craft == id && dealt.fells);
        told.push(match by {
            Some(dealt) => hit(topics::VEHICLE_DISABLED, catalog, vehicle, dealt),
            None => plain(topics::VEHICLE_DISABLED, id, vehicle),
        });
    }
    if now.there.is_some() && now.there != was.there {
        told.push(plain(topics::VEHICLE_ARRIVED, id, vehicle));
    }
}

/// An event that is only about the craft `id`.
fn plain(topic: &'static str, id: SimId, vehicle: &VehicleDef) -> Told {
    Told::new(topic, [Some(id.0), None], &[("vehicle", &vehicle.name)])
}

/// An event about the craft `id` at the port `dock` of another one.
fn at_port(
    world: &mut World,
    topic: &'static str,
    catalog: &VehicleCatalog,
    (id, vehicle): (SimId, &VehicleDef),
    (parent, port, by_force): (SimId, u8, bool),
) -> Told {
    let own = ("vehicle", vehicle.name.as_str());
    let mut crafts = world.query::<(&Id, &CraftBody)>();
    let other = (crafts.iter(world))
        .find(|(id, _)| id.0 == parent)
        .and_then(|(_, craft)| catalog.vehicle(craft.class));
    let Some(other) = other else {
        return Told::new(topic, [Some(id.0), None], &[own]);
    };
    let port = other.hardpoints.get(usize::from(port));
    let facts = [
        own,
        ("to", other.name.as_str()),
        ("port", port.map_or("", |port| &port.name)),
        ("by", if by_force { "beam" } else { "port" }),
    ];
    Told::new(topic, [Some(id.0), Some(parent.0)], &facts)
}

/// What the sensors of a craft of the kind `own` learned about another one.
fn seen(
    world: &mut World,
    own: &VehicleDef,
    (sighting, other): (&Sighting, Option<&VehicleDef>),
    told: &mut Vec<Told>,
) {
    let Sighting { was, now, .. } = *sighting;
    let actors = [Some(sighting.own.0), Some(sighting.other.0)];
    let mut facts = vec![("vehicle", own.name.as_str())];
    let Some(now) = now else {
        told.push(Told::new(topics::SPACE_CONTACT_LOST, actors, &facts));
        return;
    };
    facts.push((
        "level",
        match now {
            ContactLevel::Detected => "detected",
            ContactLevel::Identified => "identified",
            ContactLevel::Scanned => "scanned",
        },
    ));
    if let Some(other) = other.filter(|_| now >= ContactLevel::Identified) {
        facts.push(("contact", other.name.as_str()));
    }
    if was.is_none() {
        told.push(Told::new(topics::SPACE_CONTACT_DETECTED, actors, &facts));
    }
    if now == ContactLevel::Scanned && was != Some(now) {
        let mut pilots = world.query::<(&Id, &CraftPilot)>();
        let pilot = pilots.iter(world).find(|(id, _)| id.0 == sighting.other);
        let cargo = match pilot
            .map(|(_, pilot)| pilot.cargo)
            .unwrap_or_else(Cargo::default)
        {
            Cargo::None => "none",
            Cargo::Own => "own",
            Cargo::Dropped => "dropped",
            Cargo::Loot => "loot",
        };
        facts.push(("cargo", cargo));
        told.push(Told::new(topics::SPACE_CONTACT_SCANNED, actors, &facts));
    }
}

/// Who took a seat and who left one.
fn crew(
    world: &mut World,
    (id, vehicle): (SimId, &VehicleDef),
    was: &Look,
    now: &Look,
    told: &mut Vec<Told>,
) {
    let mut tell = |topic, who: SimId, more: (&str, &str)| {
        let facts = [("vehicle", vehicle.name.as_str()), more];
        told.push(Told::new(topic, [Some(id.0), Some(who.0)], &facts));
    };
    let seats = vehicle.seats.iter().enumerate();
    let changes = seats.map(|(nth, seat)| {
        let of = |look: &Look| {
            look.seats
                .get(nth)
                .copied()
                .unwrap_or_else(Default::default)
        };
        (nth, seat, of(was), of(now))
    });
    let changes: Vec<_> = changes.filter(|(.., was, now)| was != now).collect();
    for (nth, seat, (was, was_away), (now, is_away)) in &changes {
        let name = ("seat", seat.name.as_str());
        if was != now
            && let Some(who) = was
        {
            tell(topics::VEHICLE_LEFT, *who, name);
        }
        let Some(who) = was.filter(|_| vehicle.pilot_seat() == Some(*nth)) else {
            continue;
        };
        let reason = match was != now {
            true if craft_seats::is_able(world, who) == Some(false) => "dead",
            true => "left",
            false if *is_away && !was_away => "disconnected",
            false => continue,
        };
        tell(topics::VEHICLE_PILOT_LEFT, who, ("reason", reason));
    }
    for (_, seat, (was, _), (now, _)) in &changes {
        if was != now
            && let Some(who) = now
        {
            let name = ("seat", seat.name.as_str());
            tell(topics::VEHICLE_ENTERED, *who, name);
        }
    }
}

/// Which parts work better or worse. A part that was put in or taken out is not one of them.
fn parts(
    world: &mut World,
    (id, vehicle): (SimId, &VehicleDef),
    was: &Look,
    now: &Look,
    dealt: &[Dealt],
    told: &mut Vec<Told>,
) {
    let mut changed = Vec::new();
    for (hardpoint, works) in &now.parts {
        let before = was.parts.iter().find(|(own, _)| own == hardpoint);
        if let Some((_, before)) = before.filter(|(_, before)| before != works) {
            changed.push((*hardpoint, *before, *works));
        }
    }
    if changed.is_empty() {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let mut crafts = world.query::<(&Id, &CraftSystems)>();
    let own = crafts.iter(world).find(|(own, _)| own.0 == id);
    let Some((_, systems)) = own else {
        return;
    };
    for (hardpoint, was, now) in changed {
        let place = vehicle.hardpoints.iter().find(|own| own.id == hardpoint);
        let part = systems
            .parts
            .iter()
            .find(|part| part.hardpoint == hardpoint);
        let (Some(place), Some(part)) = (place, part) else {
            continue;
        };
        let record = level.vehicles().part(part.part);
        let by = (dealt.iter().rev())
            .find(|dealt| dealt.craft == id && dealt.breaks.contains(&hardpoint));
        told.push(Told::new(
            topics::VEHICLE_PART_CHANGED,
            [Some(id.0), by.map(|dealt| dealt.attacker.0)],
            &[
                ("vehicle", &vehicle.name),
                ("part", &place.name),
                ("record", record.map_or("", |part| &part.name)),
                ("instance", &part.instance.0.to_string()),
                ("was", was.word()),
                ("now", now.word()),
            ],
        ));
    }
}

/// An event about the hits of one craft on another.
fn hit(topic: &'static str, catalog: &VehicleCatalog, vehicle: &VehicleDef, dealt: &Dealt) -> Told {
    let CraftHit { at, part, shot, .. } = &dealt.strongest.1;
    let mut facts: Vec<(&str, String)> = vec![
        ("vehicle", vehicle.name.clone()),
        ("shield", dealt.shield.to_string()),
        ("hull", dealt.hull.to_string()),
        ("overkill", dealt.overkill.to_string()),
    ];
    if let Some(kind) = catalog.shot(shot.kind) {
        facts.push(("weapon", kind.name.clone()));
        let named = kind.record.damage_type.clone();
        facts.extend(named.map(|name| ("type", name)));
    }
    facts.extend(shot.gunner.map(|id| ("gunner", id.0.to_string())));
    if let Some((nth, own)) = part.and_then(|nth| Some((nth, vehicle.hardpoints.get(nth)?))) {
        facts.push(("part", own.name.clone()));
        facts.push(("part_index", nth.to_string()));
    }
    for (name, metres) in ["x", "y", "z"].into_iter().zip(centimetres(*at)) {
        facts.push((name, metres.to_string()));
    }
    let facts: Vec<(&str, &str)> = (facts.iter())
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    Told::new(topic, [Some(dealt.craft.0), Some(dealt.attacker.0)], &facts)
}

/// A place on a vehicle in whole centimetres.
pub(super) fn centimetres(at: [f32; 3]) -> [i32; 3] {
    at.map(|metres| (metres * 100.0).round() as i32)
}
