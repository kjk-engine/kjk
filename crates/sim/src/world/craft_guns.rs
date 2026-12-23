//! The guns of crafts, their shots and what these do.
//!
//! A seat fires the guns whose hardpoints are in one of its groups
//! (`vehicle_api::SeatDef::guns`). A shot is no entity. It keeps where and when
//! it was fired ([`CraftShot`]), and everybody works out from that where it is.
//! In every tick the way of each shot is tested against the level, the crafts and
//! the characters. What is hit first stops it.
//!
//! A client that runs ahead of the host fires the guns that its own player holds
//! the button for. It lets all shots fly on and stop, but only the authority
//! takes points away.

use bevy_ecs::prelude::{Query, Res, ResMut, With};
use bevy_ecs::system::{ParamSet, SystemParam};
use sim_core::math::{Vec3, fclamp, fmax, fmin, mad, scale, sub};
use sim_core::{CraftPos, SimId};
use sim_world::craft::{
    AttachSlot, Attached, CraftBody, CraftHit, CraftHits, CraftShot, CraftShots, CraftSystems,
    MAX_SHOTS, RigidState, Seats,
};
use sim_world::{Clock, Fighting, Hit, Hits, Id, SHOT, Targets, body, in_party, object_bulk};
use vehicle_api::{VehicleCatalog, VehicleDef};

use super::scripts::Scripts;
use super::{Avatar, Inputs, Object, Player, RuleBookRes, Static, StepReason, door_states};
use crate::combat::damage::Source;
use crate::world::objects::Battering;

/// What the shots of a cell can meet, and where it is noted.
#[derive(SystemParam)]
pub(super) struct Met<'w, 's> {
    hits: ResMut<'w, Hits>,
    battering: ResMut<'w, Battering>,
    craft_hits: ResMut<'w, CraftHits>,
    objects: Query<'w, 's, &'static Object>,
    crafts: Query<'w, 's, CraftParts>,
    actors: Query<'w, 's, ActorParts>,
}

type CraftParts = (
    &'static Id,
    &'static CraftBody,
    Option<&'static Attached>,
    Option<&'static Seats>,
);

type ActorParts = (
    &'static Id,
    Option<&'static Avatar>,
    Option<&'static Object>,
    &'static Player,
    &'static Fighting,
    Option<&'static Attached>,
);

/// The guns of a cell, and who is at them.
#[derive(SystemParam)]
pub(super) struct Guns<'w, 's> {
    inputs: Res<'w, Inputs>,
    scripts: Res<'w, Scripts>,
    crafts: Query<
        'w,
        's,
        (
            &'static Id,
            &'static CraftBody,
            &'static Seats,
            &'static mut CraftSystems,
        ),
    >,
    people: Query<'w, 's, (&'static Id, Option<&'static Avatar>), With<Attached>>,
}

/// `Stage::CombatVehicleWeapons`: the shots fly on, and then the guns fire.
pub(super) fn vehicle_weapons(
    (clock, level, rulebook): (Res<Clock>, Res<Static>, Res<RuleBookRes>),
    mut shots: ResMut<CraftShots>,
    mut both: ParamSet<(Met<'_, '_>, Guns<'_, '_>)>,
) {
    if clock.msec == 0 {
        return;
    }
    if !shots.0.is_empty() {
        fly(&clock, &level, &rulebook, &mut shots, both.p0());
    }
    fire(&clock, &level, &rulebook, &mut shots, both.p1());
}

/// Every gun whose seat holds its button fires when it is ready.
fn fire(
    clock: &Clock,
    level: &Static,
    rulebook: &RuleBookRes,
    shots: &mut CraftShots,
    guns: Guns<'_, '_>,
) {
    let Guns {
        inputs,
        scripts,
        mut crafts,
        people,
    } = guns;
    let catalog = &**level.0.vehicles();
    let rules = &rulebook.0.vehicles.guns;
    let own: Option<Vec<SimId>> = (clock.reason == StepReason::Predict).then(|| {
        let lent = super::lent(&scripts.state.party);
        (people.iter())
            .filter(|(id, avatar)| {
                super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent)
                    .is_some_and(|seat| inputs.0.get(seat).is_some())
            })
            .map(|(id, _)| id.0)
            .collect()
    });
    let mut crafts: Vec<_> = crafts.iter_mut().collect();
    crafts.sort_unstable_by_key(|(id, ..)| id.0);
    for (id, craft, seats, systems) in &mut crafts {
        let Some(vehicle) = catalog.vehicle(craft.class) else {
            continue;
        };
        if systems.parts.is_empty() {
            continue;
        }
        let is_disabled = vehicle.is_disabled(Some(&**systems));
        let held = triggers_held(vehicle, seats, own.as_deref());
        for nth in 0..systems.parts.len() {
            let part = systems.parts[nth];
            let Some(gun) = catalog.gun(part.part) else {
                continue;
            };
            let Some(hardpoint) = (vehicle.hardpoints.iter()).find(|h| h.id == part.hardpoint)
            else {
                continue;
            };
            let gunner = (held.iter())
                .find(|(group, _)| *group == hardpoint.record.group)
                .map(|(_, gunner)| *gunner)
                .filter(|_| part.on && part.integrity > 0 && !is_disabled);
            let msec = u16::try_from(clock.msec).unwrap_or(u16::MAX);
            // A gun that is ready in the middle of the tick keeps the rest of
            // the tick for the next shot, so it fires as fast with long ticks as
            // with short ones.
            let is_ready = part.wait_ms < msec;
            let spare = msec.saturating_sub(part.wait_ms);
            let mut wait_ms = part.wait_ms.saturating_sub(msec);
            if let Some(gunner) = gunner.filter(|_| is_ready && shots.0.len() < MAX_SHOTS) {
                let [at, turn_deg] = [hardpoint.record.at, hardpoint.record.turn_deg];
                let along = vehicle_api::turned(turn_deg).turn_f32([1.0, 0.0, 0.0]);
                let along = craft.body.rot.turn_f32(along);
                let speed = gun.shot.record.speed_m_s;
                if let Some(from) = CraftPos::from_metres(craft.body.point(at)) {
                    shots.0.push(CraftShot {
                        kind: gun.shot.id,
                        shooter: id.0,
                        gun: nth as u8,
                        gunner,
                        from,
                        vel: mad(craft.body.velocity_at(at), speed, along),
                        start_ms: clock.time_ms,
                    });
                }
                let worn = worn(part.integrity, rules.worn_at, rules.worn_delay);
                let interval = (f32::from(gun.interval_ms) * worn) as u16;
                wait_ms = interval.saturating_sub(spare).max(1);
            }
            if wait_ms != part.wait_ms {
                systems.parts[nth].wait_ms = wait_ms;
            }
        }
    }
}

/// The groups of guns whose button is held now, each with the character that
/// holds it. An AI pilot fires from a seat with nobody in it. `own` has the
/// characters whose guns this client may fire. When two seats fire the same
/// group, the first seat has the guns.
fn triggers_held(
    vehicle: &VehicleDef,
    seats: &Seats,
    own: Option<&[SimId]>,
) -> Vec<(u8, Option<SimId>)> {
    let mut held: Vec<(u8, Option<SimId>)> = Vec::new();
    for (seat, state) in vehicle.seats.iter().zip(&seats.0) {
        let gunner = state.occupant;
        let is_ours = own.is_none_or(|own| gunner.is_some_and(|gunner| own.contains(&gunner)));
        if state.fires == 0 || !is_ours {
            continue;
        }
        for (nth, group) in seat.guns().take(u8::BITS as usize).enumerate() {
            let is_held = state.fires & 1 << nth != 0;
            if is_held && !held.iter().any(|(own, _)| *own == group) {
                held.push((group, gunner));
            }
        }
    }
    held
}

/// How many times as long a gun with this `integrity` needs between two shots.
fn worn(integrity: u16, from: u16, most: f32) -> f32 {
    if integrity >= from {
        return 1.0;
    }
    let lost = f32::from(from - integrity) / f32::from(from);
    1.0 + (most - 1.0) * lost
}

/// Something that a shot can hit, with the part of the X axis that it can be in
/// during the tick.
struct Span<T> {
    low: f32,
    high: f32,
    what: T,
}

/// Everything of one kind that a shot can hit, sorted along the X axis. A shot
/// is tested only against what is near it on this axis.
struct Spans<T> {
    list: Vec<Span<T>>,
    /// The width of the widest one.
    widest: f32,
}

impl<T> Spans<T> {
    fn new(mut list: Vec<Span<T>>) -> Self {
        // The sort keeps the order of equal ones, so it is the same everywhere.
        list.sort_by(|a, b| a.low.total_cmp(&b.low));
        let widest = list
            .iter()
            .fold(0.0, |widest, span| fmax(widest, span.high - span.low));
        Self { list, widest }
    }

    fn near(&self, low: f32, high: f32) -> impl Iterator<Item = &T> {
        let first = (self.list).partition_point(|span| span.low < low - self.widest);
        (self.list[first..].iter())
            .take_while(move |span| span.low <= high)
            .filter(move |span| span.high >= low)
            .map(|span| &span.what)
    }
}

/// A craft that shots can hit.
struct Craft<'a> {
    id: SimId,
    /// The craft that holds it, directly or through others, or itself.
    root: SimId,
    vehicle: &'a VehicleDef,
    /// Where it is at the start and at the end of the tick.
    way: [RigidState; 2],
    crew: Vec<SimId>,
}

impl Craft<'_> {
    /// `points` of the frame at the start and at the end of the tick, as the
    /// craft sees them.
    fn sees(&self, points: [CraftPos; 2]) -> [Vec3; 2] {
        std::array::from_fn(|end| {
            let body = &self.way[end];
            let apart = points[end].minus(body.pos);
            body.rot.inverse().turn_f32(apart)
        })
    }
}

/// A character that shots can hit.
struct Person {
    id: SimId,
    min: Vec3,
    max: Vec3,
    /// How far it went in this tick, in metres.
    moved: Vec3,
    /// The outermost craft that it rides on.
    root: Option<SimId>,
}

/// What a shot has hit first.
enum Struck {
    Level(Option<u32>),
    Craft(SimId, Option<usize>),
    Person(SimId),
}

/// The shots fly on, and what they meet first stops them.
fn fly(
    clock: &Clock,
    level: &Static,
    rulebook: &RuleBookRes,
    shots: &mut CraftShots,
    met: Met<'_, '_>,
) {
    let Met {
        mut hits,
        mut battering,
        mut craft_hits,
        objects,
        crafts,
        actors,
    } = met;
    let catalog = &**level.0.vehicles();
    let seconds = clock.msec as f32 / 1_000.0;
    let holders: Vec<(SimId, SimId)> = {
        let mut holders: Vec<_> = (crafts.iter())
            .filter_map(|(id, _, on, _)| Some((id.0, on?.parent)))
            .collect();
        holders.sort_unstable();
        holders
    };
    let root = |craft: SimId| root_of(&holders, craft);
    let sides = Targets::of(
        level.0.friendly_fire(),
        actors
            .iter()
            .map(|(id, avatar, object, player, fighting, _)| {
                (
                    id.0,
                    &player.0,
                    object_bulk(object),
                    fighting.0.alive(),
                    in_party(avatar, &fighting.0),
                )
            }),
    );
    let targets = crafts_in(catalog, &crafts, clock.msec, root);
    let people = people_in(catalog, &crafts, &actors, seconds, root);
    let depth = rulebook.0.vehicles.guns.part_depth_m;
    let states = door_states(&level.0, &objects);
    let now = clock.time_ms;
    let before = now - u64::from(clock.msec);
    let authority = clock.reason != StepReason::Predict;
    let mut found: Vec<(CraftShot, Vec3, Struck)> = Vec::new();
    level.0.with(states.as_deref(), |world| {
        shots.0.retain(|shot| {
            let Some(kind) = catalog.shot(shot.kind) else {
                return false;
            };
            let ends = shot.start_ms + u64::from(kind.record.life_ms);
            let from = shot.at(before.max(shot.start_ms));
            let Some((from, to)) = from.zip(shot.at(now.min(ends))) else {
                return false;
            };
            let way = [from.metres_f32(), to.metres_f32()];
            let radius = kind.record.radius_m;
            let trace = world.trace(
                way[0],
                way[1],
                &collision::Extents::POINT,
                collision::Contents(SHOT.0 & !collision::Contents::BODY.0),
            );
            let mut first = (trace.fraction < 1.0 || trace.start_solid)
                .then_some((trace.fraction, Struck::Level(trace.entity)));
            let own = root(shot.shooter);
            let (low, high) = (
                fmin(way[0][0], way[1][0]) - radius,
                fmax(way[0][0], way[1][0]) + radius,
            );
            let gunner = shot.gunner.unwrap_or(shot.shooter);
            for craft in targets.near(low, high) {
                if craft.root == own || craft.crew.iter().any(|who| !sides.meets(gunner, *who)) {
                    continue;
                }
                let [start, end] = craft.sees([from, to]);
                if !passes(start, end, craft.vehicle.reach + radius) {
                    continue;
                }
                let Some(struck) = craft.vehicle.struck(start, end, radius, depth) else {
                    continue;
                };
                if first
                    .as_ref()
                    .is_none_or(|(least, _)| struck.fraction < *least)
                {
                    first = Some((struck.fraction, Struck::Craft(craft.id, struck.part)));
                }
            }
            for person in people.near(low, high) {
                if person.root == Some(own) || !sides.meets(gunner, person.id) {
                    continue;
                }
                let start = mad(way[0], 1.0, person.moved);
                let Some(fraction) = enters(person.min, person.max, start, way[1], radius) else {
                    continue;
                };
                if first.as_ref().is_none_or(|(least, _)| fraction < *least) {
                    first = Some((fraction, Struck::Person(person.id)));
                }
            }
            let Some((fraction, struck)) = first else {
                return now < ends;
            };
            let point = mad(way[0], fraction, sub(way[1], way[0]));
            found.push((*shot, point, struck));
            false
        });
    });
    if !authority {
        return;
    }
    for (shot, point, struck) in found {
        let Some(kind) = catalog.shot(shot.kind) else {
            continue;
        };
        let damage_type = catalog.damage_type(kind);
        let share = damage_type.map_or(1_000, |kind| kind.crew_thousandths);
        let source = Source::Script {
            damage: part_of(kind.record.damage, share),
            damage_type: damage_type.and_then(|kind| kind.row),
            cast: false,
            shot: None,
            staged: false,
        };
        let attacker = shot.gunner.unwrap_or(shot.shooter);
        match struck {
            Struck::Level(entity) => battering.shot(entity, attacker, source),
            Struck::Craft(craft, part) => craft_hits.0.push(CraftHit { craft, part, shot }),
            Struck::Person(target) => {
                let long = shot.vel.iter().map(|part| part * part).sum::<f32>().sqrt();
                hits.0.push(Hit {
                    attacker,
                    target,
                    source,
                    point: Some(scale(point, 1.0 / collision::UNIT)),
                    direction: (long > 0.0).then(|| scale(shot.vel, 1.0 / long)),
                });
            }
        }
    }
}

/// The craft at the end of the chain of crafts that hold `craft`. `holders` has
/// each held craft with the one that holds it, by rising number.
fn root_of(holders: &[(SimId, SimId)], craft: SimId) -> SimId {
    let mut at = craft;
    for _ in 0..super::craft_stages::MAX_DEPTH {
        match holders.binary_search_by_key(&at, |(held, _)| *held) {
            Ok(found) => at = holders[found].1,
            Err(_) => break,
        }
    }
    at
}

fn crafts_in<'c>(
    catalog: &'c VehicleCatalog,
    crafts: &Query<CraftParts>,
    msec: u32,
    root: impl Fn(SimId) -> SimId,
) -> Spans<Craft<'c>> {
    let mut list: Vec<Craft<'c>> = (crafts.iter())
        .filter_map(|(id, craft, on, seats)| {
            let vehicle = catalog.vehicle(craft.class)?;
            Some(Craft {
                id: id.0,
                root: root(id.0),
                vehicle,
                way: way_of(&craft.body, on.is_some(), msec),
                crew: (seats.iter())
                    .flat_map(|seats| &seats.0)
                    .filter_map(|seat| seat.occupant)
                    .collect(),
            })
        })
        .collect();
    list.sort_unstable_by_key(|craft| craft.id);
    let spans = list.into_iter().map(|craft| {
        let [start, end] = [0, 1].map(|end| craft.way[end].pos.metres_f32()[0]);
        Span {
            low: fmin(start, end) - craft.vehicle.reach,
            high: fmax(start, end) + craft.vehicle.reach,
            what: craft,
        }
    });
    Spans::new(spans.collect())
}

/// Where a craft is at the start and at the end of the tick. A craft that flies by
/// itself has moved already. One that is held is moved later in the tick, and
/// until then it is where it was.
fn way_of(body: &RigidState, is_held: bool, msec: u32) -> [RigidState; 2] {
    let seconds = f64::from(msec) / 1_000.0;
    let sign = if is_held { 1.0 } else { -1.0 };
    let by = body.vel.map(|speed| f64::from(speed) * seconds * sign);
    let mut other = *body;
    other.pos = body.pos.past(by).unwrap_or(body.pos);
    if body.spin != [0.0; 3] {
        other.rot = (body.rot).turned(body.spin.map(f64::from), seconds * sign);
    }
    if is_held {
        [*body, other]
    } else {
        [other, *body]
    }
}

/// The characters that shots can hit. Nothing hits a character in a closed seat.
#[allow(clippy::type_complexity)]
fn people_in(
    catalog: &VehicleCatalog,
    crafts: &Query<CraftParts>,
    actors: &Query<ActorParts>,
    seconds: f32,
    root: impl Fn(SimId) -> SimId,
) -> Spans<Person> {
    let is_open = |on: &Attached| {
        let AttachSlot::Seat(seat) = on.slot else {
            return true;
        };
        let craft = crafts.iter().find(|(id, ..)| id.0 == on.parent);
        craft
            .and_then(|(_, craft, ..)| catalog.vehicle(craft.class))
            .and_then(|vehicle| vehicle.seats.get(usize::from(seat)))
            .is_none_or(|seat| seat.record.open)
    };
    let mut list: Vec<Person> = (actors.iter())
        .filter(|(.., fighting, on)| fighting.0.alive() && on.is_none_or(is_open))
        .map(|(id, _, object, player, _, on)| {
            let stands = body(id.0, &player.0, object_bulk(object));
            Person {
                id: id.0,
                min: stands.min,
                max: stands.max,
                moved: scale(player.0.velocity, seconds * collision::UNIT),
                root: on.map(|on| root(on.parent)),
            }
        })
        .collect();
    list.sort_unstable_by_key(|person| person.id);
    let spans = list.into_iter().map(|person| Span {
        low: person.min[0] - fmax(person.moved[0], 0.0),
        high: person.max[0] - fmin(person.moved[0], 0.0),
        what: person,
    });
    Spans::new(spans.collect())
}

/// Whether the way from `from` to `to` comes as close as `reach` to the origin.
fn passes(from: Vec3, to: Vec3, reach: f32) -> bool {
    let dot = |a: Vec3, b: Vec3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let way = sub(to, from);
    let long = dot(way, way);
    let share = if long > 0.0 {
        fclamp(-dot(from, way) / long, 0.0, 1.0)
    } else {
        0.0
    };
    let nearest = mad(from, share, way);
    dot(nearest, nearest) <= reach * reach
}

/// Where a shot of `radius` on its way from `from` to `to` enters the box from
/// `min` to `max`, as a fraction of the way.
fn enters(min: Vec3, max: Vec3, from: Vec3, to: Vec3, radius: f32) -> Option<f32> {
    let (mut first, mut last) = (0.0_f32, 1.0_f32);
    for axis in 0..3 {
        let (low, high) = (min[axis] - radius, max[axis] + radius);
        let way = to[axis] - from[axis];
        if way == 0.0 {
            if from[axis] < low || from[axis] > high {
                return None;
            }
            continue;
        }
        let (a, b) = ((low - from[axis]) / way, (high - from[axis]) / way);
        first = fmax(first, fmin(a, b));
        last = fmin(last, fmax(a, b));
    }
    (first <= last).then_some(first)
}

/// `thousandths` of `points`.
fn part_of(points: u16, thousandths: u16) -> u16 {
    let part = u32::from(points) * u32::from(thousandths) / 1_000;
    u16::try_from(part).unwrap_or(u16::MAX)
}

/// `Stage::HitVehicles`: the hulls and the parts that were hit lose points. Only
/// the authority does this. Something whose record has no hull points cannot be
/// damaged.
pub(super) fn vehicle_hits(
    (clock, level): (Res<Clock>, Res<Static>),
    mut hits: ResMut<CraftHits>,
    mut crafts: Query<(&Id, &CraftBody, &mut CraftSystems)>,
) {
    let hits = std::mem::take(&mut hits.0);
    if hits.is_empty() || clock.reason == StepReason::Predict {
        return;
    }
    let catalog = &**level.0.vehicles();
    for hit in hits {
        let Some((_, craft, mut systems)) = crafts.iter_mut().find(|(id, ..)| id.0 == hit.craft)
        else {
            continue;
        };
        let (Some(vehicle), Some(shot)) =
            (catalog.vehicle(craft.class), catalog.shot(hit.shot.kind))
        else {
            continue;
        };
        if vehicle.record.hull_points == 0 {
            continue;
        }
        let kind = catalog.damage_type(shot);
        let points = |share: Option<u16>| part_of(shot.record.damage, share.unwrap_or(1_000));
        let hull = points(kind.map(|kind| kind.hull_thousandths));
        systems.hull = (systems.hull - i32::from(hull)).max(0);
        let Some(hardpoint) = hit.part.and_then(|nth| vehicle.hardpoints.get(nth)) else {
            continue;
        };
        let lost = points(kind.map(|kind| kind.part_thousandths));
        if let Some(part) = (systems.parts.iter_mut()).find(|part| part.hardpoint == hardpoint.id) {
            let most = catalog.part(part.part).map_or(1, |part| part.record.points);
            let share = u32::from(lost) * 1_000 / u32::from(most.max(1));
            let share = u16::try_from(share).unwrap_or(u16::MAX);
            part.integrity = part.integrity.saturating_sub(share);
        }
    }
}
