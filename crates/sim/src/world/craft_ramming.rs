//! What happens to a character on foot when a vehicle drives into it.
//!
//! The vehicle hurts the character, knocks it down and throws it out of the way. How fast
//! the hull comes at the character decides how much damage it takes. A slower vehicle only
//! pushes the character aside. A character that already lies on the ground is not hurt, and
//! the vehicle passes over it. The numbers are in the section `run_over` of
//! `data/rules/vehicles.toml`.
//!
//! Only the authority does this. A creature that somebody rides moves as every character
//! does, so it hurts nobody. The driver of the vehicle counts as the attacker, and so the
//! rules for friendly fire are those for the shots of the driver.

use bevy_ecs::prelude::{Mut, Query, Res, ResMut};
use bevy_ecs::system::SystemParam;
use collision::player::body_extents;
use collision::{CollisionWorld, Contents, Extents, UNIT};
use sim_core::SimId;
use sim_core::math::{Vec3, add, dot, fmax, fmin, mad, scale, sub};
use sim_world::craft::{Attached, RigidState};
use sim_world::{Clock, Hit, Hits, Id, Targets};
use vehicle_api::VehicleDef;

use super::craft_around::room;
use super::craft_range::{Crafts, way_of};
use super::modes::ActiveSimModes;
use super::scene::{self, HeldExt as _};
use super::scripts::Scripts;
use super::{
    Avatar, Fighting, Object, Player, RuleBookRes, Static, StepReason, Talking, body_with,
    door_states, in_party, object_bulk, slide,
};
use crate::combat::Fighter;
use crate::combat::damage::Source;
use crate::motion::{self, MotionState};

/// What a character meets when it is pushed out of the way of a vehicle. Other characters
/// and vehicles do not hold it.
const STOPS_A_PUSH: Contents = Contents(Contents::PLAYER_SOLID.0 & !Contents::BODY.0);

/// In how many directions, and how far apart in metres, a free place is looked for beside
/// a vehicle that stands on a character.
const DIRECTIONS: [[f32; 2]; 8] = {
    const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
    [
        [1.0, 0.0],
        [HALF, HALF],
        [0.0, 1.0],
        [-HALF, HALF],
        [-1.0, 0.0],
        [-HALF, -HALF],
        [0.0, -1.0],
        [HALF, -HALF],
    ]
};
const LOOKS_M: f32 = 0.25;

/// A vehicle that can drive into somebody.
struct Rammer<'c> {
    id: SimId,
    vehicle: &'c VehicleDef,
    /// Where it is at the start and at the end of the tick.
    way: [RigidState; 2],
    /// Who is to blame for what it does.
    attacker: SimId,
}

/// The body of a character on foot as a column of spheres, in metres.
struct Column {
    spheres: Vec<Vec3>,
    radius: f32,
    middle: Vec3,
    /// No part of it is further from its middle.
    reach: f32,
    /// How far it went in the tick, and how fast that was in metres per second.
    moved: Vec3,
    vel: Vec3,
}

/// How the hull of a vehicle touches a character.
#[derive(Clone, Copy)]
struct Contact {
    /// When it did in the tick, from 0 to 1.
    fraction: f32,
    /// The way out of the hull.
    out: Vec3,
    /// How fast the side of the hull that touches the character comes at it, in metres per
    /// second. It is 0 or less for a hull that only passes by.
    comes: f32,
    /// How fast the vehicle is where it touches the character, in metres per second.
    speed: f32,
    /// How far the character is inside of the hull after the tick, in metres.
    depth: f32,
}

type Parts = (
    &'static Id,
    Option<&'static Avatar>,
    Option<&'static Object>,
    &'static mut Player,
    &'static mut Fighting,
    Option<&'static Attached>,
);

type Walker<'a> = (
    SimId,
    Option<&'a Object>,
    Mut<'a, Player>,
    Mut<'a, Fighting>,
);

/// Everybody whom a vehicle can drive into, and the vehicles.
#[derive(SystemParam)]
pub(super) struct Street<'w, 's> {
    modes: Res<'w, ActiveSimModes>,
    scenes: Res<'w, scene::Held>,
    talking: Res<'w, Talking>,
    scripts: Res<'w, Scripts>,
    objects: Query<'w, 's, &'static Object>,
    crafts: Crafts<'w, 's>,
    actors: Query<'w, 's, Parts>,
    hits: ResMut<'w, Hits>,
}

/// The first part of `Stage::CombatVehicleWeapons`: vehicles hurt and push aside whom they
/// drove into in this tick.
pub(super) fn run_over(
    (clock, level, rulebook): (&Clock, &Static, &RuleBookRes),
    street: Street<'_, '_>,
) {
    let Street {
        modes,
        scenes,
        talking,
        scripts,
        objects,
        crafts,
        mut actors,
        mut hits,
    } = street;
    if clock.msec == 0
        || clock.reason == StepReason::Predict
        || actors.iter().all(|(.., on)| on.is_some())
    {
        return;
    }
    let book = &rulebook.0;
    let rules = &book.vehicles.run_over;
    let rammers = rammers(level, &crafts, clock.msec);
    if rammers.is_empty() {
        return;
    }
    let sides = Targets::of(
        level.0.friendly_fire(),
        (actors.iter()).map(|(id, avatar, object, player, fighting, _)| {
            (
                id.0,
                &player.0,
                object_bulk(object),
                fighting.0.alive(),
                in_party(avatar, &fighting.0),
            )
        }),
    );
    let lent = super::lent(&scripts.state.party);
    let mut keyed: Vec<SimId> = Vec::new();
    let mut walkers: Vec<Walker<'_>> = Vec::new();
    for (id, avatar, object, player, fighting, on) in &mut actors {
        let stands = fighting.0.alive() && !fighting.0.is_held() && !fighting.0.saber.floored();
        if on.is_some() || !stands || scenes.scene(&talking.0, id.0) {
            continue;
        }
        if super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent).is_some() {
            keyed.push(id.0);
        }
        walkers.push((id.0, object, player, fighting));
    }
    walkers.sort_unstable_by_key(|(id, ..)| *id);
    let mut pushes: Vec<(usize, Vec3)> = Vec::new();
    for (nth, (id, object, player, fighting)) in walkers.iter_mut().enumerate() {
        let column = Column::of(*id, *object, &player.0, (book, clock.msec));
        let moves = !super::immobile(*object);
        for rammer in &rammers {
            if !rammer.is_near(&column) {
                continue;
            }
            let contact = rammer.meets(&column);
            let contact =
                contact.filter(|contact| contact.out[2] < book.movement.ground.walkable_normal_z);
            let is_hit = contact.filter(|contact| {
                contact.comes >= rules.least_m_s
                    && sides.meets(rammer.attacker, *id)
                    && !was_hit(&fighting.0, rammer.attacker, clock, rules.again_ms)
            });
            if let Some(contact) = is_hit {
                let damage = (contact.speed - rules.least_m_s) * rules.damage_per_m_s;
                hits.0.push(Hit {
                    attacker: rammer.attacker,
                    target: *id,
                    source: Source::Script {
                        damage: (damage as u16).max(1),
                        damage_type: Some(combat_rules::rows::type_rows::BLUDGEONING),
                        cast: false,
                        shot: None,
                        staged: false,
                    },
                    // The whole body is hit, so the damage is not that of a leg or of the head.
                    // The throw below takes the place of the push that a hit from a direction
                    // has.
                    point: None,
                    direction: None,
                });
                if moves {
                    let to = away(&contact, rammer, &column);
                    let hit = (to, contact.speed);
                    let is_keyed = keyed.contains(id);
                    let how = (clock.time_ms, modes.ground_nav(), is_keyed);
                    throw((&mut player.0, &mut fighting.0), hit, how, book);
                }
            }
            if !moves {
                continue;
            }
            let most = rules.push_m_s * clock.msec as f32 / 1_000.0;
            let push = match contact {
                Some(contact) if contact.is_beside(book) => {
                    Some(scale(flat(contact.out), contact.depth))
                }
                _ => rammer.way_out(&column).map(|out| scale(out, most)),
            };
            if let Some(push) = push.filter(|push| *push != [0.0; 3]) {
                pushes.push((nth, push));
            }
        }
    }
    if pushes.is_empty() {
        return;
    }
    let states = door_states(&level.0, &objects);
    level.0.with(states.as_deref(), |world| {
        for (nth, push) in pushes {
            let player = &mut walkers[nth].2.0;
            player.origin = pushed(world, player, push, book);
        }
    });
}

/// The vehicles that somebody can be run over by, by rising number.
fn rammers<'c>(level: &'c Static, crafts: &Crafts<'_, '_>, msec: u32) -> Vec<Rammer<'c>> {
    let catalog = level.0.vehicles();
    let mut rammers: Vec<Rammer<'c>> = (crafts.iter())
        .filter(|(_, _, on, ..)| on.is_none())
        .filter_map(|(id, craft, _, seats, _)| {
            let vehicle = catalog.vehicle(craft.class)?;
            if !vehicle.is_solid() || catalog.mount(craft.class).is_some() {
                return None;
            }
            let driver = seats.and_then(|seats| seats.0[vehicle.steering(seats)?].occupant);
            Some(Rammer {
                id: id.0,
                vehicle,
                way: way_of(&craft.body, false, msec),
                attacker: driver.unwrap_or(id.0),
            })
        })
        .collect();
    rammers.sort_unstable_by_key(|rammer| rammer.id);
    rammers
}

/// Whether the vehicle of `by` hurt the character less than `again_ms` ago. The character
/// keeps its last hits, so nothing else has to remember it.
fn was_hit(fighter: &Fighter, by: SimId, clock: &Clock, again_ms: u64) -> bool {
    fighter.newest().any(|event| {
        let ago_ms = clock.tick.saturating_sub(event.tick) * u64::from(clock.msec);
        event.by == Some(by) && event.weapon.is_none() && ago_ms < again_ms
    })
}

/// The part of `way` along the ground with the length 1, or nothing if it has none.
fn flat(way: Vec3) -> Vec3 {
    let long = (way[0] * way[0] + way[1] * way[1]).sqrt();
    match long > f32::EPSILON {
        true => [way[0] / long, way[1] / long, 0.0],
        false => [0.0; 3],
    }
}

/// Where a character is thrown: out of the hull, and away from the middle of the vehicle.
fn away(contact: &Contact, rammer: &Rammer<'_>, column: &Column) -> Vec3 {
    let [_, end] = &rammer.way;
    let aside = flat(sub(column.middle, end.pos.metres_f32()));
    let way = flat(add(flat(contact.out), aside));
    match way == [0.0; 3] {
        true => flat(end.vel),
        false => way,
    }
}

/// Knocks a character down and throws it along `to`. The hull came at it with `speed`
/// metres per second. `walks` says that it moves as in KOTOR, where a push slides it along
/// the ground.
fn throw(
    (ps, fighter): (&mut MotionState, &mut Fighter),
    (to, speed): (Vec3, f32),
    (now, walks, is_keyed): (u64, bool, bool),
    book: &rules::RuleBook,
) {
    let rules = &book.vehicles.run_over;
    let knockdown = sim_world::combat::effects::state::KNOCKDOWN;
    if fighter.effects.immune_effect(knockdown, now) {
        return;
    }
    if walks {
        // A push starts at a place and goes away from it.
        let centre = sub(ps.origin, scale(to, 1.0 / UNIT));
        let times = (now, rules.knockdown_ms);
        slide::start(ps, fighter, centre, times, is_keyed, book);
        return;
    }
    fighter.knock_down(now, rules.knockdown_ms);
    fighter.blasted_ms = now;
    let speed = fmin(speed * rules.throw, rules.throw_most_m_s);
    ps.velocity = scale(to, speed / UNIT);
    ps.velocity[2] = rules.lift_m_s / UNIT;
    ps.ground = None;
}

/// Where a character is after `push`, which is in metres. The walls of the level stop it,
/// and it goes up and down steps.
fn pushed(
    world: &dyn CollisionWorld,
    ps: &MotionState,
    push: Vec3,
    book: &rules::RuleBook,
) -> Vec3 {
    let body = body_extents(book, ps.maxs_z);
    let step = [0.0, 0.0, motion::STEP_HEIGHT * UNIT];
    let from = scale(ps.origin, UNIT);
    let go = |from: Vec3, by: Vec3, body: &Extents| {
        let met = world.trace(from, add(from, by), body, STOPS_A_PUSH);
        if met.all_solid { from } else { met.end }
    };
    let up = go(from, step, &body);
    let there = go(up, push, &body);
    let down = [0.0, 0.0, from[2] - up[2]];
    scale(go(there, down, &body), 1.0 / UNIT)
}

impl Contact {
    /// Whether the hull is beside the character and not above it.
    fn is_beside(&self, book: &rules::RuleBook) -> bool {
        self.out[2] > -book.movement.ground.walkable_normal_z
    }
}

impl Column {
    fn of(
        id: SimId,
        object: Option<&Object>,
        ps: &MotionState,
        (book, msec): (&rules::RuleBook, u32),
    ) -> Self {
        let body = body_with(id, ps, object_bulk(object), book);
        let half = scale(sub(body.max, body.min), 0.5);
        let middle = add(body.min, half);
        let radius = fmin(fmin(half[0], half[1]), half[2]);
        // The spheres overlap by a quarter, so that nothing fits between two of them.
        let long = 2.0 * (half[2] - radius);
        let gaps = (long / (radius * 1.5)).ceil();
        let low = middle[2] - long * 0.5;
        let spheres = (0..=gaps as u8)
            .map(|nth| {
                let up = if gaps > 0.0 {
                    long * f32::from(nth) / gaps
                } else {
                    0.0
                };
                [middle[0], middle[1], low + up]
            })
            .collect();
        let vel = scale(ps.velocity, UNIT);
        Self {
            spheres,
            radius,
            middle,
            reach: dot(half, half).sqrt(),
            moved: scale(vel, msec as f32 / 1_000.0),
            vel,
        }
    }
}

impl Rammer<'_> {
    fn is_near(&self, column: &Column) -> bool {
        let [start, end] = &self.way;
        let went = sub(end.pos.metres_f32(), start.pos.metres_f32());
        let far = |way: Vec3| dot(way, way).sqrt();
        let far = room(
            column.reach + far(went) + far(column.moved),
            self.vehicle.reach,
        );
        let way = sub(column.middle, end.pos.metres_f32());
        dot(way, way) <= far * far
    }

    /// Where the hull meets the character first in the tick.
    fn meets(&self, column: &Column) -> Option<Contact> {
        let [start, end] = &self.way;
        let seen = |body: &RigidState, at: Vec3| {
            (body.rot.inverse()).turn_f32(sub(at, body.pos.metres_f32()))
        };
        (column.spheres.iter())
            .filter_map(|at| {
                let from = seen(start, sub(*at, column.moved));
                let to = seen(end, *at);
                let met = self.vehicle.met(from, to, column.radius)?;
                let way = sub(to, from);
                let touched = mad(mad(from, met.fraction, way), -column.radius, met.normal);
                let out = end.rot.turn_f32(met.normal);
                let vel = end.velocity_at(touched);
                let past = sub(vel, column.vel);
                let long = |way: Vec3| dot(way, way).sqrt();
                Some(Contact {
                    fraction: met.fraction,
                    out,
                    // Somebody who runs into a vehicle is not hurt by the own speed, and
                    // somebody who runs away from it is hit less hard.
                    comes: fmin(dot(vel, out), dot(past, out)),
                    speed: fmin(long(vel), long(past)),
                    depth: fmax(-dot(way, met.normal), 0.0) * (1.0 - met.fraction),
                })
            })
            .reduce(|a, b| if b.fraction < a.fraction { b } else { a })
    }

    /// The shortest way along the ground out of a hull that the character is deep inside
    /// of. There is none for a character that is outside or only touches the hull.
    fn way_out(&self, column: &Column) -> Option<Vec3> {
        let [_, end] = &self.way;
        let into = end.rot.inverse();
        let holds = |way: Vec3, radius: f32| {
            (column.spheres.iter()).any(|at| {
                let at = sub(add(*at, way), end.pos.metres_f32());
                self.vehicle.holds(into.turn_f32(at), radius)
            })
        };
        if !holds([0.0; 3], column.radius * 0.5) {
            return None;
        }
        let steps = (self.vehicle.reach * 2.0 / LOOKS_M).ceil() as u16;
        (1..=steps).find_map(|step| {
            let far = f32::from(step) * LOOKS_M;
            (DIRECTIONS.iter())
                .map(|[x, y]| [*x, *y, 0.0])
                .find(|out| !holds(scale(*out, far), column.radius))
        })
    }
}
