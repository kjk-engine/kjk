//! Free places on the ground of an area, near one of its things. Somebody who
//! puts a new character into an area needs a position at which the character
//! stands on the floor, does not stand in anybody's way, and is on the same
//! side of a wall as the thing.

use asset_odyssey::module::{AreaIr, Instance, Kind};
use collision::nav::NavMesh;
use serde_json::{Value, json};

use crate::mod_find::{Fields, Look, Search, round, rounded};

type Point = [f32; 3];

/// The distances from the thing at which places are looked for, in metres,
/// with the best first. A conversation starts well at 2 metres.
const RINGS: [f32; 7] = [2.0, 2.5, 1.5, 3.0, 4.0, 5.0, 6.5];
/// How many directions from the thing each distance is tried in.
const TURNS: usize = 16;
/// The most places of one answer.
const MOST: usize = 6;
/// How far two places are from each other at least.
const APART: f32 = 1.5;
/// How far around a place kjk looks for the end of the free floor.
const FAR: f32 = 3.0;
/// A place with this much free floor around it is as good as one with more.
/// Below it, a place with half a metre more comes first.
const ENOUGH: f32 = 1.5;
const BETTER: f32 = 0.5;
/// How far the floor reaches from a place at least, in every direction.
const FLOOR: f32 = 0.6;
/// How far a place is from the middle of another thing at least.
const FROM_A_THING: f32 = 1.2;
/// How far a place is from a door at least, so that nobody blocks it.
const FROM_A_DOOR: f32 = 2.0;
/// How far the line from a place to the thing stays from a door. A door
/// stands between two rooms.
const LINE_FROM_A_DOOR: f32 = 1.0;
/// The length of a step along that line, and away from a place.
const STEP: f32 = 0.25;
/// How much the floor can rise or fall in one step.
const RISE: f32 = 0.4;

/// What the places are near.
struct Near {
    /// The place of the thing in the list of the area. The entry of the area
    /// is not a thing.
    index: Option<usize>,
    name: Value,
    position: Point,
    /// The direction that the thing looks in.
    facing: [f32; 2],
}

fn flat(a: Point, b: Point) -> f32 {
    let (x, y) = (a[0] - b[0], a[1] - b[1]);
    (x * x + y * y).sqrt()
}

/// The free places near the thing that `wanted` names. Without a name, and for
/// the word "entry", they are near the entry of the area.
pub(crate) fn near(look: &Look, wanted: &Search) -> Result<Vec<Fields>, String> {
    let ground = look.ground()?;
    let area = ground.area();
    let entry = || Near {
        index: None,
        name: "the entry of the area".into(),
        position: ground.module.entry_position,
        facing: ground.module.entry_direction,
    };
    let thing = match named(look, area, wanted) {
        _ if wanted.is_empty() => entry(),
        // Few areas have a thing with such a name.
        Err(_) if wanted.is_one_of(&["entry", "entrance"]) => entry(),
        found => found?,
    };
    let reach = RINGS.iter().fold(0.0, |most: f32, ring| most.max(*ring)) + FAR + FLOOR;
    let faces: Vec<[Point; 3]> = (ground.collision.nav_faces().into_iter())
        .filter(|face| touches(face, thing.position, reach))
        .collect();
    let floor = Floor {
        mesh: NavMesh::build(&faces, 0.0),
        area,
        thing: &thing,
    };
    let mut all: Vec<(Point, f32)> = Vec::new();
    for ring in RINGS {
        for turn in 0..TURNS {
            // The first place is in front of the thing. The next ones are to
            // its two sides in turn, and the last one is behind it.
            let side = if turn % 2 == 0 { -1.0 } else { 1.0 };
            let angle = side * turn.div_ceil(2) as f32 * std::f32::consts::TAU / TURNS as f32;
            let (sin, cos) = angle.sin_cos();
            let [x, y] = thing.facing;
            let at = [
                thing.position[0] + ring * (x * cos - y * sin),
                thing.position[1] + ring * (x * sin + y * cos),
                thing.position[2],
            ];
            all.extend(floor.free(at).map(|at| (at, floor.around(at))));
        }
    }
    // The places with the same amount of free floor stay in their order.
    let tight = |free: f32| ((ENOUGH - free).max(0.0) / BETTER).ceil() as u32;
    all.sort_by_key(|(_, free)| tight(*free));
    let mut places: Vec<(Point, f32)> = Vec::new();
    for (at, free) in all {
        let apart = (places.iter()).all(|(other, _)| flat(*other, at) >= APART);
        if places.len() < MOST && apart {
            places.push((at, free));
        }
    }
    Ok(places
        .into_iter()
        .map(|(at, free)| {
            let distance = flat(at, thing.position);
            let toward = [0, 1].map(|axis| (thing.position[axis] - at[axis]) / distance);
            Fields::from_iter([
                ("near".to_string(), thing.name.clone()),
                ("position".to_string(), rounded(at)),
                ("facing".to_string(), rounded(toward)),
                ("distance".to_string(), round(distance)),
                ("free".to_string(), round(free)),
            ])
        })
        .collect())
}

/// The thing of `area` that fits `wanted` best.
fn named(look: &Look, area: &AreaIr, wanted: &Search) -> Result<Near, String> {
    let things = area.instances.iter().enumerate();
    let stands = |kind| !matches!(kind, Kind::Trigger | Kind::Sound | Kind::Encounter);
    let best = things
        .filter(|(_, thing)| stands(thing.kind))
        .filter_map(|(index, thing)| {
            let fields = look.thing(thing);
            Some((wanted.fits(&fields)?, index, thing, fields))
        })
        .min_by_key(|(how, index, ..)| (*how, *index));
    let (_, index, thing, fields) = best.ok_or(
        "The area has no character, container, door, shop or waypoint with this text. kjk mod find characters, objects and waypoints list them.",
    )?;
    let (sin, cos) = collision_odyssey::turn(thing.direction);
    let name = |key: &str| fields.get(key).filter(|name| name.as_str() != Some(""));
    let name = name("tag").or(name("template")).cloned();
    Ok(Near {
        index: Some(index),
        name: name.unwrap_or(json!(null)),
        position: thing.position,
        facing: [cos, sin],
    })
}

/// Whether `face` is within `reach` of `point`, by the box around it.
fn touches(face: &[Point; 3], point: Point, reach: f32) -> bool {
    [0, 1].into_iter().all(|axis| {
        let along = face.map(|corner| corner[axis]);
        let low = along.into_iter().fold(f32::INFINITY, f32::min);
        let high = along.into_iter().fold(f32::NEG_INFINITY, f32::max);
        low <= point[axis] + reach && high >= point[axis] - reach
    })
}

/// The ground around a thing.
struct Floor<'a> {
    mesh: NavMesh,
    area: &'a AreaIr,
    thing: &'a Near,
}

impl Floor<'_> {
    /// `at` on the floor, when a new character can stand there.
    fn free(&self, at: Point) -> Option<Point> {
        let height = |at: Point, rise: f32| self.mesh.height(at, rise, rise);
        let at = [at[0], at[1], height(at, 1.5)?];
        let around = (0..8).all(|turn| {
            let (sin, cos) = (turn as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            height([at[0] + FLOOR * cos, at[1] + FLOOR * sin, at[2]], RISE).is_some()
        });
        let clear = (self.others()).all(|thing| {
            let least = match thing.kind {
                Kind::Door => FROM_A_DOOR,
                Kind::Creature | Kind::Placeable => FROM_A_THING,
                _ => return !leads_away(thing, at),
            };
            flat(thing.position, at) >= least
        });
        (around && clear && self.in_sight(at)).then_some(at)
    }

    /// How far the free floor reaches from `at` in every direction, up to
    /// [`FAR`]. It ends at a wall, at a drop, and at the middle of another
    /// thing.
    fn around(&self, at: Point) -> f32 {
        let floor = (0..TURNS).map(|turn| {
            let (sin, cos) = (turn as f32 * std::f32::consts::TAU / TURNS as f32).sin_cos();
            let (mut height, mut free) = (at[2], 0.0);
            while free < FAR {
                let next = free + STEP;
                let point = [at[0] + next * cos, at[1] + next * sin, height];
                let Some(there) = self.mesh.height(point, RISE, RISE) else {
                    break;
                };
                (height, free) = (there, next);
            }
            free
        });
        let solid =
            |thing: &&Instance| matches!(thing.kind, Kind::Door | Kind::Creature | Kind::Placeable);
        let things = self.others().filter(solid);
        let things = things.map(|thing| flat(thing.position, at));
        floor.chain(things).fold(FAR, f32::min)
    }

    /// The things of the area, without the thing itself.
    fn others(&self) -> impl Iterator<Item = &Instance> {
        let things = self.area.instances.iter().enumerate();
        things
            .filter(|(index, _)| Some(*index) != self.thing.index)
            .map(|(_, thing)| thing)
    }

    /// Whether there is floor, and no door, from `at` to the thing.
    fn in_sight(&self, at: Point) -> bool {
        let to = self.thing.position;
        let distance = flat(at, to);
        // The thing itself can stand where no floor is, such as a container.
        let steps = ((distance - FROM_A_THING) / STEP).max(0.0) as usize;
        let mut height = at[2];
        (1..=steps).all(|step| {
            let part = step as f32 * STEP / distance;
            let on = |axis: usize| at[axis] + (to[axis] - at[axis]) * part;
            let point = [on(0), on(1), height];
            let doors = self.others().filter(|thing| thing.kind == Kind::Door);
            let floor = self.mesh.height(point, RISE, RISE);
            height = floor.unwrap_or(height);
            floor.is_some()
                && doors
                    .into_iter()
                    .all(|door| flat(door.position, point) >= LINE_FROM_A_DOOR)
        })
    }
}

/// Whether `thing` is a trigger around `at` that takes the player to another
/// area.
fn leads_away(thing: &Instance, at: Point) -> bool {
    let leads = (thing.linked_to.as_ref()).is_some_and(|(module, _)| !module.is_empty());
    let corners = &thing.geometry;
    let (x, y) = (at[0] - thing.position[0], at[1] - thing.position[1]);
    let crossed = (0..corners.len()).filter(|&corner| {
        let ([ax, ay, _], [bx, by, _]) = (corners[corner], corners[(corner + 1) % corners.len()]);
        (ay > y) != (by > y) && x < ax + (y - ay) / (by - ay) * (bx - ax)
    });
    leads && crossed.count() % 2 == 1
}
