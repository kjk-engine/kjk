//! What the shots of crafts can hit in one tick.
//!
//! A [`Range`] has the crafts and the characters of a cell with the way that each
//! of them goes in a tick. For the tick that runs now it comes from the cell
//! itself. For a tick of the past it comes from what the cell remembers, so that a
//! player with a slow connection hits what that player saw.

use bevy_ecs::prelude::{Query, Without};
use sim_core::math::{Vec3, fclamp, fmax, fmin, mad, scale, sub};
use sim_core::{CraftPos, SimId};
use sim_world::craft::{
    AttachSlot, Attached, CraftBody, CraftMissile, CraftShot, CraftSystems, RigidState, Seats,
};
use sim_world::craft_history::Moment;
use sim_world::{Fighting, History, Id, SHOT, Targets, body, in_party, object_bulk};
use vehicle_api::{Blow, ShotDef, VehicleCatalog, VehicleDef};

use super::craft_detail::SimpleCrafts;
use super::craft_stages::MAX_DEPTH;
use super::{Avatar, Object, Player};
use crate::combat::FriendlyFire;

pub(super) type CraftParts = (
    &'static Id,
    &'static CraftBody,
    Option<&'static Attached>,
    Option<&'static Seats>,
    Option<&'static CraftSystems>,
);

/// The crafts of a cell without the missiles.
pub(super) type Crafts<'w, 's> = Query<'w, 's, CraftParts, Without<CraftMissile>>;

pub(super) type ActorParts = (
    &'static Id,
    Option<&'static Avatar>,
    Option<&'static Object>,
    &'static Player,
    &'static Fighting,
    Option<&'static Attached>,
);

/// How much further a shot looks for what it can hit than it has to, in metres. It is more
/// than the rounding of the exact test, so the search misses nothing.
const SPARE_M: f32 = 0.1;

/// Something that a shot can hit, with the box that it can be in during the tick.
struct Span<T> {
    min: Vec3,
    max: Vec3,
    what: T,
}

/// Everything of one kind that a shot can hit, sorted along the X axis. A shot
/// is tested only against what has a box that the shot's own box touches.
struct Spans<T> {
    list: Vec<Span<T>>,
    /// The width of the widest one along the X axis.
    widest: f32,
}

/// The box around a way from one end to the other one that is `radius` wide.
fn box_of([from, to]: [Vec3; 2], radius: f32) -> [Vec3; 2] {
    [
        std::array::from_fn(|axis| fmin(from[axis], to[axis]) - radius),
        std::array::from_fn(|axis| fmax(from[axis], to[axis]) + radius),
    ]
}

impl<T> Spans<T> {
    fn new(mut list: Vec<Span<T>>) -> Self {
        // The sort keeps the order of equal ones, so it is the same everywhere.
        list.sort_by(|a, b| a.min[0].total_cmp(&b.min[0]));
        let widest = list
            .iter()
            .fold(0.0, |widest, span| fmax(widest, span.max[0] - span.min[0]));
        Self { list, widest }
    }

    /// What can be on the way between the two `ends` of something that is `radius` wide.
    fn near(&self, ends: [Vec3; 2], radius: f32) -> impl Iterator<Item = &T> {
        let [min, max] = box_of(ends, radius + SPARE_M);
        let first = (self.list).partition_point(|span| span.min[0] < min[0] - self.widest);
        (self.list[first..].iter())
            .take_while(move |span| span.min[0] <= max[0])
            .filter(move |span| {
                (0..3).all(|axis| span.max[axis] >= min[axis] && span.min[axis] <= max[axis])
            })
            .map(|span| &span.what)
    }
}

/// A craft that shots can hit.
#[derive(Clone)]
struct Craft<'a> {
    id: SimId,
    /// The craft that holds it, directly or through others, or itself.
    root: SimId,
    vehicle: &'a VehicleDef,
    /// Where it is at the start and at the end of the tick.
    way: [RigidState; 2],
    crew: Vec<SimId>,
    /// A shot meets the ball of the vehicle and not the hull.
    is_simple: bool,
    /// The places on parts that the craft does not have, because it has other parts.
    bare: Vec<usize>,
}

impl Craft<'_> {
    /// The two ends of a shot's way in the tick, as the craft sees them.
    fn sees(&self, way: &Way) -> [Vec3; 2] {
        std::array::from_fn(|end| {
            let [start, stop] = &self.way;
            let body = start.between(stop, way.shares[end]);
            body.rot.inverse().turn_f32(way.ends[end].minus(body.pos))
        })
    }

    fn span(self) -> Span<Self> {
        let ends = [0, 1].map(|end| self.way[end].pos.metres_f32());
        let [min, max] = box_of(ends, self.vehicle.reach);
        Span {
            min,
            max,
            what: self,
        }
    }
}

/// A character that shots can hit.
#[derive(Clone)]
struct Person {
    id: SimId,
    /// The box around it at the end of the tick.
    min: Vec3,
    max: Vec3,
    /// How far it went in the tick, in metres.
    moved: Vec3,
    /// The outermost craft that it rides on.
    root: Option<SimId>,
}

impl Person {
    fn span(self) -> Span<Self> {
        Span {
            min: std::array::from_fn(|axis| self.min[axis] - fmax(self.moved[axis], 0.0)),
            max: std::array::from_fn(|axis| self.max[axis] - fmin(self.moved[axis], 0.0)),
            what: self,
        }
    }
}

/// What a shot has hit first.
pub(super) enum Struck {
    Level(Option<u32>),
    /// A craft, and where it was hit.
    Craft(SimId, Blow),
    Person(SimId),
}

/// The part of its way that a shot goes in one tick.
pub(super) struct Way {
    pub ends: [CraftPos; 2],
    /// When the shot is at the two ends, from 0 at the start of the tick to 1 at
    /// its end.
    shares: [f64; 2],
}

impl Way {
    /// The way of `shot` in the tick from `start_ms` to `end_ms`. There is none
    /// when the shot leaves the reach of the cell. The shot is gone at `ends_ms`.
    pub fn of(shot: &CraftShot, [start_ms, end_ms]: [u64; 2], ends_ms: u64) -> Option<Self> {
        let from_ms = start_ms.max(shot.from_ms()).min(end_ms);
        let to_ms = end_ms.min(ends_ms).max(from_ms);
        let long = (end_ms - start_ms).max(1) as f64;
        Some(Self {
            ends: [shot.at(from_ms)?, shot.at(to_ms)?],
            shares: [from_ms, to_ms].map(|at| (at - start_ms) as f64 / long),
        })
    }

    /// The way of something that flies from the first place to the second one in
    /// the whole tick.
    pub const fn whole(ends: [CraftPos; 2]) -> Self {
        Self {
            ends,
            shares: [0.0, 1.0],
        }
    }

    pub fn metres(&self) -> [Vec3; 2] {
        self.ends.map(CraftPos::metres_f32)
    }
}

/// Who a cell has for shots, with what holds for them now.
pub(super) struct Range<'c> {
    crafts: Spans<Craft<'c>>,
    people: Spans<Person>,
}

/// Which craft is held by which, by the rising number of the held one. A craft that is held
/// by force or that stands on a deck is not among them, because the shots of the two hit each
/// other.
pub(super) struct Holders(Vec<(SimId, SimId)>);

impl Holders {
    pub fn of(crafts: &Crafts<'_, '_>) -> Self {
        let mut holders: Vec<_> = (crafts.iter())
            .filter_map(|(id, _, on, ..)| Some((id.0, on?)))
            .filter(|(_, on)| !matches!(on.slot, AttachSlot::Held(_) | AttachSlot::Deck))
            .map(|(id, on)| (id, on.parent))
            .collect();
        holders.sort_unstable();
        Self(holders)
    }

    /// The craft at the end of the chain of crafts that hold `craft`.
    pub fn root(&self, craft: SimId) -> SimId {
        let mut at = craft;
        for _ in 0..MAX_DEPTH {
            match self.0.binary_search_by_key(&at, |(held, _)| *held) {
                Ok(found) => at = self.0[found].1,
                Err(_) => break,
            }
        }
        at
    }
}

/// Which characters a shot of whom can hit.
pub(super) fn sides(friendly_fire: FriendlyFire, actors: &Query<ActorParts>) -> Targets {
    Targets::of(
        friendly_fire,
        (actors.iter()).map(|(id, avatar, object, player, fighting, _)| {
            (
                id.0,
                &player.0,
                object_bulk(object),
                fighting.0.alive(),
                in_party(avatar, &fighting.0),
            )
        }),
    )
}

impl<'c> Range<'c> {
    /// Who can be hit in the tick that runs now.
    pub fn now(
        (catalog, simple): (&'c VehicleCatalog, &SimpleCrafts),
        (crafts, actors): (&Crafts<'_, '_>, &Query<ActorParts>),
        holders: &Holders,
        msec: u32,
    ) -> Self {
        let seconds = msec as f32 / 1_000.0;
        Self {
            crafts: crafts_in((catalog, simple), crafts, msec, holders),
            people: people_in(catalog, crafts, actors, seconds, holders),
        }
    }

    /// The same crafts and characters as they were in a tick of the past. `poses`
    /// has the characters. Who was not there yet, or was down, cannot be hit.
    pub fn then(&self, [start, end]: [&Moment; 2], poses: &History) -> Self {
        let crafts = (self.crafts.list.iter()).filter_map(|span| {
            let craft = &span.what;
            let way = [start.craft(craft.id)?, end.craft(craft.id)?];
            Some(Craft {
                way,
                ..craft.clone()
            })
        });
        let people = (self.people.list.iter()).filter_map(|span| {
            let person = &span.what;
            let stood = poses.body_at(end.tick, person.id)?;
            let before = poses.body_at(start.tick, person.id).unwrap_or(stood);
            Some(Person {
                min: stood.min,
                max: stood.max,
                moved: sub(stood.min, before.min),
                ..person.clone()
            })
        });
        Self {
            crafts: Spans::new(crafts.map(Craft::span).collect()),
            people: Spans::new(people.map(Person::span).collect()),
        }
    }

    /// The first craft that something with this `radius` meets on its `way`, and where on it,
    /// from 0 to 1. `gunner` has fired it, and `own` is the outermost craft that the gunner
    /// belongs to. Only a craft that it meets before `least` counts.
    pub fn craft_met(
        &self,
        (gunner, own, radius): (SimId, SimId, f32),
        way: &Way,
        least: Option<f32>,
        (sides, depth): (&Targets, f32),
    ) -> Option<(f32, SimId, Blow)> {
        let mut first: Option<(f32, SimId, Blow)> = None;
        for craft in self.crafts.near(way.metres(), radius) {
            if craft.root == own || craft.crew.iter().any(|who| !sides.meets(gunner, *who)) {
                continue;
            }
            let [start, end] = craft.sees(way);
            if !passes(start, end, craft.vehicle.reach + radius) {
                continue;
            }
            let ball = (craft.vehicle.ball.as_ref()).filter(|_| craft.is_simple);
            let struck = match ball {
                Some(ball) => ball.struck(start, end, radius),
                None => (craft.vehicle).struck_on((start, end), radius, depth, &craft.bare),
            };
            let least = first.as_ref().map(|(fraction, ..)| *fraction).or(least);
            if let Some(struck) =
                struck.filter(|struck| least.is_none_or(|least| struck.fraction < least))
            {
                let blow = Blow {
                    at: mad(start, struck.fraction, sub(end, start)),
                    part: struck.part,
                };
                first = Some((struck.fraction, craft.id, blow));
            }
        }
        first
    }

    /// What `shot` meets first on its `way`, and where on it, from 0 to 1. `own`
    /// is the outermost craft that the gun belongs to. A shot does not hit that
    /// one or who is on it.
    pub fn first_met(
        &self,
        world: &dyn collision::CollisionWorld,
        (shot, kind): (&CraftShot, &ShotDef),
        way: &Way,
        own: SimId,
        (sides, depth): (&Targets, f32),
    ) -> Option<(f32, Struck)> {
        let [from, to] = way.metres();
        let radius = kind.record.radius_m;
        let trace = world.trace(
            from,
            to,
            &collision::Extents::POINT,
            collision::Contents(SHOT.0 & !collision::Contents::BODY.0),
        );
        let mut first = (trace.fraction < 1.0 || trace.start_solid)
            .then_some((trace.fraction, Struck::Level(trace.entity)));
        let gunner = shot.gunner.unwrap_or(shot.shooter);
        let least = first.as_ref().map(|(fraction, _)| *fraction);
        if let Some((fraction, craft, blow)) =
            self.craft_met((gunner, own, radius), way, least, (sides, depth))
        {
            first = Some((fraction, Struck::Craft(craft, blow)));
        }
        let is_first = |first: &Option<(f32, Struck)>, fraction: f32| {
            first.as_ref().is_none_or(|(least, _)| fraction < *least)
        };
        for person in self.people.near([from, to], radius) {
            if person.root == Some(own) || !sides.meets(gunner, person.id) {
                continue;
            }
            // The box stays where it is at the end of the tick, and the shot comes
            // from further away by as much as the character still goes.
            let [start, end] = [(from, way.shares[0]), (to, way.shares[1])]
                .map(|(at, share)| mad(at, 1.0 - share as f32, person.moved));
            let met = enters(person.min, person.max, start, end, radius);
            if let Some(fraction) = met.filter(|fraction| is_first(&first, *fraction)) {
                first = Some((fraction, Struck::Person(person.id)));
            }
        }
        first
    }
}

fn crafts_in<'c>(
    (catalog, simple): (&'c VehicleCatalog, &SimpleCrafts),
    crafts: &Crafts<'_, '_>,
    msec: u32,
    holders: &Holders,
) -> Spans<Craft<'c>> {
    let mut list: Vec<Craft<'c>> = (crafts.iter())
        .filter_map(|(id, craft, on, seats, systems)| {
            let vehicle = catalog.vehicle(craft.class)?;
            Some(Craft {
                id: id.0,
                root: holders.root(id.0),
                is_simple: simple.has(id.0),
                vehicle,
                way: way_of(&craft.body, on.is_some(), msec),
                bare: vehicle.bare(systems),
                crew: (seats.iter())
                    .flat_map(|seats| &seats.0)
                    .filter_map(|seat| seat.occupant)
                    .collect(),
            })
        })
        .collect();
    list.sort_unstable_by_key(|craft| craft.id);
    Spans::new(list.into_iter().map(Craft::span).collect())
}

/// Where a craft is at the start and at the end of the tick. A craft that flies by
/// itself has moved already. One that is held is moved later in the tick, and
/// until then it is where it was.
pub(super) fn way_of(body: &RigidState, is_held: bool, msec: u32) -> [RigidState; 2] {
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
fn people_in(
    catalog: &VehicleCatalog,
    crafts: &Crafts<'_, '_>,
    actors: &Query<ActorParts>,
    seconds: f32,
    holders: &Holders,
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
                root: on
                    .filter(|on| !matches!(on.slot, AttachSlot::Remote(_)))
                    .map(|on| holders.root(on.parent)),
            }
        })
        .collect();
    list.sort_unstable_by_key(|person| person.id);
    Spans::new(list.into_iter().map(Person::span).collect())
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

/// The check `close shots` of `large battles` in `vehicle_probes`.
#[cfg(feature = "probes")]
pub mod probes {
    use sim_core::SimRng;

    use super::*;

    /// How many crafts and shots a case has, and how far they are spread out, in metres.
    const CASES: [(u32, usize, u32); 3] =
        [(300, 4_096, 6_000), (300, 4_096, 1_500), (40, 1_000, 60)];

    /// How far a shot goes in a tick at most, in metres.
    const FAST_M: u32 = 48;

    /// What the search of a case has found.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Tested {
        /// The pairs of a shot and a craft.
        pub pairs: usize,
        /// The pairs that are close to each other along the X axis.
        pub along: usize,
        /// The pairs that got the exact test.
        pub close: usize,
        /// The pairs in which the shot comes into the reach of the craft.
        pub met: usize,
    }

    /// The place `at` in metres. Every place of the cases is inside of a cell.
    fn place_of(at: [f64; 3]) -> CraftPos {
        CraftPos::from_metres(at).unwrap_or_else(CraftPos::default)
    }

    fn place(dice: &mut SimRng, spread: u32) -> [f64; 3] {
        std::array::from_fn(|_| f64::from(dice.below(spread * 8)) / 8.0 - f64::from(spread) / 2.0)
    }

    /// The search along the axis finds each craft that a test of every craft finds. `catalog`
    /// has the vehicles. Returns the counts of each case.
    pub fn the_list_finds_what_is_close(catalog: &VehicleCatalog) -> Result<Vec<Tested>, String> {
        let vehicles: Vec<&VehicleDef> = catalog.vehicles().collect();
        let mut dice = SimRng::new(1_387, 1);
        CASES
            .iter()
            .map(|&(crafts, shots, spread)| {
                let list: Vec<Craft<'_>> = (0..crafts)
                    .map(|nth| {
                        let mut craft = Craft {
                            id: SimId(nth),
                            root: SimId(nth),
                            vehicle: vehicles[nth as usize % vehicles.len()],
                            way: [RigidState::default(); 2],
                            crew: Vec::new(),
                            bare: Vec::new(),
                            is_simple: false,
                        };
                        let from = place(&mut dice, spread);
                        let by = place(&mut dice, FAST_M);
                        let to = std::array::from_fn(|axis| from[axis] + by[axis]);
                        for (body, at) in craft.way.iter_mut().zip([from, to]) {
                            body.pos = CraftPos::from_metres(at).unwrap_or(body.pos);
                        }
                        craft
                    })
                    .collect();
                let spans = Spans::new(list.iter().cloned().map(Craft::span).collect());
                let mut tested = Tested::default();
                for shot in 0..shots {
                    let from = place(&mut dice, spread);
                    let by = place(&mut dice, FAST_M);
                    let to = std::array::from_fn(|axis| from[axis] + by[axis]);
                    let ends = [from, to].map(place_of);
                    let way = Way::whole(ends);
                    let radius = dice.below(8) as f32 / 4.0;
                    let meets = |craft: &Craft<'_>| {
                        let [start, end] = craft.sees(&way);
                        passes(start, end, craft.vehicle.reach + radius)
                    };
                    let mut every: Vec<SimId> = (list.iter())
                        .filter(|craft| meets(craft))
                        .map(|craft| craft.id)
                        .collect();
                    let near: Vec<&Craft<'_>> = spans.near(way.metres(), radius).collect();
                    let mut found: Vec<SimId> = (near.iter())
                        .filter(|craft| meets(craft))
                        .map(|craft| craft.id)
                        .collect();
                    every.sort_unstable();
                    found.sort_unstable();
                    if every != found {
                        return Err(format!(
                            "shot {shot} meets {every:?}, and the list finds {found:?}"
                        ));
                    }
                    let [low, high] = box_of(way.metres(), radius);
                    tested.pairs += list.len();
                    tested.along += (spans.list.iter())
                        .filter(|span| span.max[0] >= low[0] && span.min[0] <= high[0])
                        .count();
                    tested.close += near.len();
                    tested.met += every.len();
                }
                Ok(tested)
            })
            .collect()
    }
}
