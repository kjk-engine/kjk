//! Tow lines: how a ship takes a wreck, an empty ship or an object along with it.
//!
//! A tow line is a part with the effect `tow_line`. When the pilot presses its key, the line takes
//! hold of the craft that the missiles are being locked on, or else of the nearest one that can be
//! towed. The next press lets it go. The ship has a [`Tow`] in the meantime.
//!
//! The line keeps the two crafts at a distance from each other. It pulls when they are farther
//! apart and pushes when they are closer. It can only do so much force, and both crafts feel it, so
//! a heavy wreck makes the ship slow. What is towed has no handling of its own
//! (`craft_stages::vehicles`), and its nose turns to the ship.
//!
//! A line has no place of its own, only the number of the craft at its end. A move of the origin of
//! the cell thus changes nothing about it. Two crafts with a line between them stay in one cell
//! (`universe_space`).
//!
//! Only the host takes hold of a craft and lets it go. A client that runs ahead of the host moves
//! the two crafts when its own player steers the ship.

use bevy_ecs::prelude::{Entity, Without, World};
use sim_core::events::topics;
use sim_core::math::{fmax_f64, fmin_f64};
use sim_core::quat::{DVec3, cross, dot};
use sim_core::{DetQuat, SimId};
use sim_world::craft::{
    Attached, CellPhysics, Contact, CraftBody, CraftMissile, CraftPilot, CraftStats, CraftSystems,
    RigidState, Seats, Tow,
};
use sim_world::travel::Travel;
use sim_world::{Clock, Id};
use vehicle_api::{TowLine, VehicleCatalog, VehicleDef};

use super::craft_news::CraftNews;
use super::{RuleBookRes, Static, StepReason, craft_docks};
use crate::events::Told;
use crate::kept::KeepsQueries as _;
use crate::notice::{Notice, Notices};

/// Two directions are the same when the sine of half the angle between them is less than this.
const SAME_WAY: f64 = 1e-4;

/// A craft as a tow line sees it.
struct Thing<'c> {
    entity: Entity,
    id: SimId,
    body: RigidState,
    vehicle: &'c VehicleDef,
    mass_kg: f64,
    /// Nothing else holds or moves it.
    is_free: bool,
    /// It is a wreck, an empty ship or an object that its record lets others tow.
    can_be_towed: bool,
    /// The character that steers it, and what the missiles of this seat are locked on.
    pilot: Option<SimId>,
    lock: Option<SimId>,
    tow: Option<Tow>,
    /// The tow line of the craft, if it has one that works.
    line: Option<TowLine>,
    /// Its pilot pressed the key for the line in this tick.
    asks: bool,
}

impl Thing<'_> {
    /// The way from the middle of this craft to that of `other`, in metres.
    fn way(&self, other: &Self) -> DVec3 {
        other.body.pos.minus(self.body.pos).map(f64::from)
    }

    /// How far the two are apart when nothing of one can touch the other, in metres.
    fn both_reach(&self, other: &Self) -> f64 {
        f64::from(self.vehicle.reach) + f64::from(other.vehicle.reach)
    }

    /// How much room is between the two, in metres.
    fn gap(&self, other: &Self) -> f64 {
        let way = self.way(other);
        dot(way, way).sqrt() - self.both_reach(other)
    }
}

/// The lines of the cell: ships take hold of something or let it go, and what is on a line comes
/// along (`craft_stages::vehicle_systems`).
pub(super) fn run(world: &mut World) {
    let clock = *world.resource::<Clock>();
    if clock.msec == 0 {
        return;
    }
    let predicts = clock.reason == StepReason::Predict;
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let has_line = world.kept::<&Tow>().iter(world).next().is_some();
    if !has_line && (predicts || !anybody_asks(world, catalog, clock.msec)) {
        return;
    }
    let mut things = things(world, catalog, clock.msec);
    if !predicts {
        change(world, &mut things);
    }
    let rules = world.resource::<RuleBookRes>().0.vehicles.tow.clone();
    let own: Option<Vec<SimId>> = predicts.then(|| {
        let players = craft_docks::players(world);
        players.into_iter().map(|(id, _)| id).collect()
    });
    let seconds = f64::from(clock.msec) / 1_000.0;
    for at in 0..things.len() {
        let ship = &things[at];
        let (Some(tow), Some(line)) = (ship.tow, ship.line) else {
            continue;
        };
        let is_own = |own: &Vec<SimId>| ship.pilot.is_some_and(|pilot| own.contains(&pilot));
        if !own.as_ref().is_none_or(is_own) {
            continue;
        }
        let Some(other) = find(&things, tow.craft) else {
            continue;
        };
        let (front, rear) = pulled((ship, &things[other]), &line, &rules, seconds);
        (things[at].body, things[other].body) = (front, rear);
        for thing in [&things[at], &things[other]] {
            if let Some(mut craft) = world.get_mut::<CraftBody>(thing.entity) {
                craft.body = thing.body;
            }
        }
    }
}

/// Whether a pilot pressed the key for a tow line in this tick of `msec`.
fn anybody_asks(world: &mut World, catalog: &VehicleCatalog, msec: u32) -> bool {
    let mut all = world.kept::<&CraftSystems>();
    all.iter(world)
        .any(|systems| catalog.throws_line(systems, msec))
}

/// Every craft of the cell but the missiles, by rising number.
fn things<'c>(world: &mut World, catalog: &'c VehicleCatalog, msec: u32) -> Vec<Thing<'c>> {
    let mut all = world.kept_filtered::<(
        Entity,
        &Id,
        &CraftBody,
        (Option<&Attached>, Option<&Travel>, Option<&Tow>),
        (Option<&Seats>, Option<&CraftPilot>),
        (Option<&CraftSystems>, Option<&CraftStats>),
    ), Without<CraftMissile>>();
    let mut things: Vec<Thing<'c>> = (all.iter(world))
        .filter_map(
            |(entity, id, craft, (on, travel, tow), (seats, pilot), (systems, stats))| {
                let vehicle = catalog.vehicle(craft.class)?;
                let is_out = vehicle.is_disabled(systems);
                let mut crew = seats.into_iter().flat_map(|seats| &seats.0);
                let is_empty = pilot.is_none() && crew.all(|seat| seat.occupant.is_none());
                let steers = seats.and_then(|seats| seats.0.get(vehicle.steering(seats)?));
                let mass_kg = stats.map_or(vehicle.record.mass_kg, |stats| stats.mass_kg);
                let works = systems.filter(|_| !is_out);
                Some(Thing {
                    entity,
                    id: id.0,
                    body: craft.body,
                    vehicle,
                    mass_kg: fmax_f64(f64::from(mass_kg), 1.0),
                    is_free: on.is_none()
                        && craft.contact == Contact::Free
                        && !travel.is_some_and(Travel::is_on_way),
                    can_be_towed: match &vehicle.object {
                        Some(object) => object.towable && !is_out,
                        None => !vehicle.is_fixed() && (is_out || is_empty),
                    },
                    pilot: steers.and_then(|seat| seat.occupant),
                    lock: steers.and_then(|seat| seat.lock),
                    tow: tow.copied(),
                    line: works.and_then(|systems| catalog.tow_line(systems)),
                    asks: works.is_some_and(|systems| catalog.throws_line(systems, msec)),
                })
            },
        )
        .collect();
    things.sort_unstable_by_key(|thing| thing.id);
    things
}

fn find(things: &[Thing<'_>], id: SimId) -> Option<usize> {
    things.binary_search_by_key(&id, |thing| thing.id).ok()
}

/// Lines end, and pilots who press the key take hold of something or let it go.
fn change(world: &mut World, things: &mut [Thing<'_>]) {
    let is_in_space = world.resource::<CellPhysics>().is_open_space();
    let rules = world.resource::<RuleBookRes>().0.vehicles.tow.clone();
    for at in 0..things.len() {
        if let Some(tow) = things[at].tow {
            let Some(why) = over(things, (at, tow), is_in_space, &rules) else {
                continue;
            };
            things[at].tow = None;
            world.entity_mut(things[at].entity).remove::<Tow>();
            tell(
                world,
                (&things[at], find(things, tow.craft).map(|nth| &things[nth])),
                Some(why),
            );
        } else if things[at].asks {
            match (things[at].line)
                .filter(|_| is_in_space)
                .and_then(|line| nearest(things, at, &line, f64::from(rules.speed_m_s)))
            {
                Some(nth) => {
                    let tow = Tow {
                        craft: things[nth].id,
                    };
                    things[at].tow = Some(tow);
                    world.entity_mut(things[at].entity).insert(tow);
                    tell(world, (&things[at], Some(&things[nth])), None);
                }
                None => refuse(world, things[at].pilot),
            }
        }
    }
}

/// The pilot reads that nothing is in reach.
fn refuse(world: &mut World, pilot: Option<SimId>) {
    let players = craft_docks::players(world);
    let seat = players.into_iter().find(|(id, _)| Some(*id) == pilot);
    if let Some((_, seat)) = seat {
        let mut notices = world.resource_mut::<Notices>();
        notices.0.push((seat, Notice::OutOfReach));
    }
}

/// Why the line of the ship at `at` ends now, as the mods read it. There is none when it stays.
fn over(
    things: &[Thing<'_>],
    (at, tow): (usize, Tow),
    is_in_space: bool,
    rules: &rules::VehiclesTowRules,
) -> Option<&'static str> {
    let ship = &things[at];
    let Some(other) = find(things, tow.craft).map(|nth| &things[nth]) else {
        return Some("gone");
    };
    let Some(line) = &ship.line else {
        return Some("broken");
    };
    let longest = f64::from(line.reach_m) * f64::from(rules.tears_share);
    if ship.asks {
        Some("let_go")
    } else if !is_in_space || !ship.is_free || !other.is_free {
        Some("moved")
    } else if !other.can_be_towed {
        // An object that cannot be towed any more was destroyed.
        Some(if other.vehicle.object.is_some() {
            "gone"
        } else {
            "manned"
        })
    } else {
        (ship.gap(other) > longest).then_some("torn")
    }
}

/// The craft that the line of the ship at `at` takes hold of, by its place in `things`.
fn nearest(things: &[Thing<'_>], at: usize, line: &TowLine, most_m_s: f64) -> Option<usize> {
    let ship = &things[at];
    let is_towed = |id: SimId| {
        let mut lines = things.iter().filter_map(|thing| thing.tow);
        lines.any(|tow| tow.craft == id)
    };
    if !ship.is_free || is_towed(ship.id) {
        return None;
    }
    let reaches = |nth: usize| {
        let other = &things[nth];
        let is_wanted = nth != at && other.can_be_towed && other.is_free && other.tow.is_none();
        let speed: DVec3 = std::array::from_fn(|axis| {
            f64::from(other.body.vel[axis]) - f64::from(ship.body.vel[axis])
        });
        let gap = ship.gap(other);
        let is_near = gap <= f64::from(line.reach_m) && dot(speed, speed) <= most_m_s * most_m_s;
        (is_wanted && is_near && !is_towed(other.id)).then_some(gap)
    };
    let locked = ship.lock.and_then(|lock| find(things, lock));
    locked.filter(|nth| reaches(*nth).is_some()).or_else(|| {
        let all = (0..things.len()).filter_map(|nth| Some((reaches(nth)?, nth)));
        all.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, nth)| nth)
    })
}

/// The bodies of the ship and of what it tows after `seconds` on the line.
fn pulled(
    (ship, other): (&Thing<'_>, &Thing<'_>),
    line: &TowLine,
    rules: &rules::VehiclesTowRules,
    seconds: f64,
) -> (RigidState, RigidState) {
    let (mut front, mut rear) = (ship.body, other.body);
    let way = ship.way(other);
    let far = dot(way, way).sqrt();
    if far <= 0.0 {
        return (front, rear);
    }
    let way = way.map(|part| part / far);
    let long = f64::from(line.length_m) + ship.both_reach(other);
    let most = f64::from(line.pull_m_s);
    let wanted = fmin_f64(
        fmax_f64((long - far) * f64::from(rules.follow_share_s), -most),
        most,
    );
    let speed: DVec3 =
        std::array::from_fn(|axis| f64::from(rear.vel[axis]) - f64::from(front.vel[axis]));
    let along = dot(speed, way);
    let calms = fmin_f64(f64::from(rules.calm_share_s) * seconds, 1.0);
    // How the speed of one seen from the other has to change.
    let change: DVec3 = std::array::from_fn(|axis| {
        let aside = speed[axis] - way[axis] * along;
        way[axis] * (wanted - along) - aside * calms
    });
    let both = 1.0 / (1.0 / ship.mass_kg + 1.0 / other.mass_kg);
    let push = change.map(|part| part * both);
    let hard = dot(push, push).sqrt();
    let most = f64::from(line.strength_kn) * 1_000.0 * seconds;
    let share = if hard > most { most / hard } else { 1.0 };
    for (axis, push) in push.into_iter().enumerate() {
        front.vel[axis] -= (push * share / ship.mass_kg) as f32;
        rear.vel[axis] += (push * share / other.mass_kg) as f32;
    }
    rear.spin = rear.spin.map(|part| part * (1.0 - calms) as f32);
    let turn = f64::from(rules.turn_deg_s).to_radians() * seconds;
    rear.rot = faces(rear.rot, way.map(|part| -part), turn);
    (front, rear)
}

/// `rot` with its nose closer to `way`, by `turn` radians at most.
fn faces(rot: DetQuat, way: DVec3, turn: f64) -> DetQuat {
    let nose = rot.turn([1.0, 0.0, 0.0]);
    let along = fmin_f64(fmax_f64(dot(nose, way), -1.0), 1.0);
    let [half_sin, half_cos] = [1.0 - along, 1.0 + along].map(|part| (part / 2.0).sqrt());
    if half_sin < SAME_WAY {
        return rot;
    }
    let axis = match half_cos < SAME_WAY {
        // It looks the other way and turns around its own upright axis.
        true => rot.turn([0.0, 0.0, 1.0]),
        false => cross(nose, way),
    };
    let there = DetQuat::about(axis, half_sin, half_cos).after(rot);
    let left = rot.apart(there);
    rot.towards(there, if left > turn { turn / left } else { 1.0 })
}

/// Tells the mods that the line of a ship took hold of something, or why it let go of it.
fn tell(world: &mut World, (ship, other): (&Thing<'_>, Option<&Thing<'_>>), why: Option<&str>) {
    let mut news = world.resource_mut::<CraftNews>();
    if !news.is_heard() {
        return;
    }
    let mut facts = vec![("vehicle", ship.vehicle.name.as_str())];
    facts.extend(other.map(|other| ("to", other.vehicle.name.as_str())));
    facts.extend(why.map(|why| ("reason", why)));
    let topic = match why {
        Some(_) => topics::SPACE_TOW_ENDED,
        None => topics::SPACE_TOW_BEGAN,
    };
    let who = [Some(ship.id.0), other.map(|other| other.id.0)];
    news.tell(Told::new(topic, who, &facts));
}
