//! How crafts dock at each other and leave the port again.
//!
//! The pilot asks with the key `vehicle_buttons::DOCK`. When a port of the
//! pilot's craft is close enough to a port of another craft, looks at it and is
//! slow enough, the other craft catches it. From then on it is attached to the
//! other craft ([`Attached`]) and its own handling rests. The port draws it in
//! until the two ports are at the same place. When the pilot asks again, the port
//! lets go and pushes the craft away.
//!
//! A client that runs ahead of the host docks the craft that its own player
//! steers in the same way.

use bevy_ecs::prelude::{Entity, Has, World};
use sim_core::math::{self, fmax_f64};
use sim_core::quat::{DVec3, dot};
use sim_core::{CraftPos, DetQuat, SimId};
use sim_world::craft::{
    AttachSlot, Attached, Contact, CraftBody, RigidState, Seats, vehicle_buttons,
};
use sim_world::travel::Travel;
use sim_world::{Clock, Id};
use vehicle_api::{DockPort, Ramp, VehicleCatalog, VehicleDef};

use super::craft_stages::MAX_DEPTH;
use super::scripts::Scripts;
use super::{Avatar, Inputs, RuleBookRes, Static, StepReason};
use crate::input::Seat;
use crate::notice::{Notice, Notices};

/// A craft as docking sees it.
#[derive(Clone, Copy)]
struct Craft {
    entity: Entity,
    id: SimId,
    craft: CraftBody,
    on: Option<Attached>,
    /// The character that steers it.
    pilot: Option<SimId>,
}

impl Craft {
    fn asks(&self) -> bool {
        self.craft.control.buttons & vehicle_buttons::DOCK != 0
    }

    /// The craft that holds this one, the port of that craft, and the port of
    /// this one.
    fn held(&self) -> Option<(SimId, u8, u8)> {
        match (self.craft.contact, self.on?.slot) {
            (Contact::Docked(parent, theirs), AttachSlot::Dock(own)) => Some((parent, theirs, own)),
            _ => None,
        }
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
    if !(crafts.iter()).any(|craft| craft.asks() || craft.held().is_some()) {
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
    let seconds = f64::from(clock.msec) / 1_000.0;
    for at in 0..crafts.len() {
        let craft = crafts[at];
        let seat = seat_of(&craft);
        if predicting && seat.is_none() {
            continue;
        }
        let changed = match craft.held() {
            Some((parent, theirs, own)) => {
                let parent = crafts.iter().find(|other| other.id == parent);
                match parent {
                    // The other craft is gone.
                    None => Some(let_go(craft, [0.0; 3])),
                    Some(parent) if craft.asks() => {
                        let port = parent.vehicle(catalog).and_then(|v| v.dock(theirs));
                        let out = port.map_or([0.0; 3], |port| port.out());
                        let push = parent.craft.body.rot.turn(out);
                        let speed = f64::from(rules.push_m_s);
                        Some(let_go(craft, push.map(|part| part * speed)))
                    }
                    Some(parent) => {
                        let held = held_at(catalog, &craft, parent, (theirs, own));
                        held.filter(|held| craft.on.is_some_and(|on| on.local != *held))
                            .map(|held| {
                                let step = [
                                    f64::from(rules.draw_m_s) * seconds,
                                    f64::from(rules.turn_deg_s).to_radians() * seconds,
                                ];
                                drawn(craft, &held, step)
                            })
                    }
                }
            }
            None if craft.asks() && craft.on.is_none() => {
                let limits = Limits {
                    reach_m: f64::from(rules.reach_m),
                    least_cos: f64::from(collision::trig::sin_cos_deg(rules.angle_deg).1),
                    speed_m_s: f64::from(rules.speed_m_s),
                };
                match caught(catalog, &crafts, at, &limits) {
                    Ok(craft) => Some(craft),
                    Err(notice) => {
                        if let (false, Some(seat)) = (predicting, seat) {
                            world.resource_mut::<Notices>().0.push((seat, notice));
                        }
                        None
                    }
                }
            }
            None => None,
        };
        if let Some(now) = changed {
            crafts[at] = now;
            let mut em = world.entity_mut(now.entity);
            em.insert(now.craft);
            match now.on {
                Some(on) => em.insert(on),
                None => em.remove::<Attached>(),
            };
        }
    }
}

fn crafts(world: &mut World, catalog: &VehicleCatalog) -> Vec<Craft> {
    let mut rows = world.query::<(Entity, &Id, &CraftBody, Option<&Attached>, Option<&Seats>)>();
    let mut crafts: Vec<Craft> = (rows.iter(world))
        .map(|(entity, id, craft, on, seats)| Craft {
            entity,
            id: id.0,
            craft: *craft,
            on: on.copied(),
            pilot: (catalog.vehicle(craft.class).zip(seats))
                .and_then(|(vehicle, seats)| seats.0[vehicle.steering(seats)?].occupant),
        })
        .collect();
    crafts.sort_unstable_by_key(|craft| craft.id);
    crafts
}

/// The characters that a player with a command moves in this tick.
fn players(world: &mut World) -> Vec<(SimId, Seat)> {
    let lent = super::lent(&world.resource::<Scripts>().state.party);
    let mut rows = world.query::<(&Id, Option<&Avatar>, &Attached)>();
    let inputs = &world.resource::<Inputs>().0;
    (rows.iter(world))
        .filter_map(|(id, avatar, _)| {
            let seat = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent)?;
            inputs.get(seat).map(|_| (id.0, seat))
        })
        .collect()
}

/// `craft` free again, with `push` in metres per second on top of its speed.
fn let_go(mut craft: Craft, push: DVec3) -> Craft {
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

/// The craft at `at` in the port that catches it. Of several ports the nearest
/// one does.
fn caught(
    catalog: &VehicleCatalog,
    crafts: &[Craft],
    at: usize,
    limits: &Limits,
) -> Result<Craft, Notice> {
    let craft = crafts[at];
    let own = craft.vehicle(catalog).ok_or(Notice::CannotUse)?;
    let taken = |id: SimId, port: u8| {
        (crafts.iter()).any(|other| {
            other.held().is_some_and(|(parent, theirs, own)| {
                (parent, theirs) == (id, port) || (other.id, own) == (id, port)
            })
        })
    };
    let mut nearest: Option<(f64, usize, DockPort, DockPort)> = None;
    for mine in own.docks().filter(|port| !taken(craft.id, port.number)) {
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
                let fits = mine.size <= theirs.size;
                if closer && fits && far <= limits.reach_m * limits.reach_m {
                    if !taken(other.id, theirs.number) && may_hold(crafts, nth, craft.id) {
                        nearest = Some((far, nth, mine, theirs));
                    }
                }
            }
        }
    }
    let (_, nth, mine, theirs) = nearest.ok_or(Notice::OutOfReach)?;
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

/// Whether the craft at `at` can hold `craft`: it is not held by `craft` itself,
/// and the chain of crafts that hold each other does not get too long.
fn may_hold(crafts: &[Craft], at: usize, craft: SimId) -> bool {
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
fn seen_from(parent: &RigidState, body: &RigidState) -> Option<RigidState> {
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
    let mut all = world.query::<(&Id, &CraftBody, Has<Travel>, Has<Attached>)>();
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
}

/// Every craft of the cell that is in its place at a port, by rising number.
pub(crate) fn joined(world: &mut World) -> Vec<Joined> {
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let crafts = crafts(world, catalog);
    (crafts.iter())
        .filter_map(|craft| {
            let (parent, theirs, own) = craft.held()?;
            let parent = crafts.iter().find(|other| other.id == parent)?;
            let port = craft.vehicle(catalog)?.dock(own)?;
            let parent_port = parent.vehicle(catalog)?.dock(theirs)?;
            let there = port.held_by(&parent_port)?;
            (craft.on?.local == there).then_some(Joined {
                craft: craft.id,
                port,
                parent: parent.id,
                parent_port,
            })
        })
        .collect()
}
