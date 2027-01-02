//! Squads of crafts: who leads, whom each craft attacks and where it flies.
//!
//! A craft in a squad has a `Wing`, which names the leader. The leader can be an AI
//! pilot or a player. The rules that a mod can use too are in `vehicle_api`
//! (`share_out`, `FormationRecord::place`). Here the simulation asks them.

use bevy_ecs::prelude::{Entity, World};
use sim_core::math::dot;
use sim_core::{CraftPos, InternId, SimId};
use sim_world::contacts::Contacts;
use sim_world::craft::{CraftBody, CraftPilot, Order, Route, Wing};
use vehicle_api::{Foe, Member, Orders, Place, Targets, VehicleCatalog, apart, share_out};

use super::craft_missiles::Mark;
use super::craft_plans::doing;
use super::craft_sky::{Flight, Flown, Known};
use super::craft_travel::along;
use super::{Clock, RuleBookRes, StepReason};
use crate::action::WingOrder;
use crate::kept::KeepsQueries as _;

/// A ship that flies somewhere gets the place this many metres ahead of it.
const STEP_M: f32 = 500.0;

/// A squad whose leader is gone or out of action gets the craft with the first place as
/// its new leader, and the others move up. An order or a plan to attack somebody who is gone, out
/// of action or who has surrendered ends. Returns the pilots that changed.
pub(super) fn close_ranks(flight: &mut Flight<'_>) -> Vec<(SimId, CraftPilot)> {
    let is_lost =
        |flight: &Flight<'_>, id: SimId| flight.find(id).is_none_or(|craft| craft.seen.is_disabled);
    let pilots = |flight: &Flight<'_>| -> Vec<(usize, CraftPilot)> {
        (flight.list.iter().enumerate())
            .filter_map(|(at, craft)| Some((at, craft.pilot?)))
            .collect()
    };
    let mut lost: Vec<SimId> = (pilots(flight).iter())
        .filter_map(|(_, pilot)| Some(pilot.wing?.leader))
        .collect();
    lost.sort_unstable();
    lost.dedup();
    lost.retain(|leader| is_lost(flight, *leader));
    let mut changed: Vec<usize> = Vec::new();
    for old in lost {
        let mut members: Vec<(u8, usize, Wing)> = (pilots(flight).iter())
            .filter_map(|(at, pilot)| Some((pilot.wing?.slot, *at, pilot.wing?)))
            .filter(|(.., wing)| wing.leader == old)
            .collect();
        members.sort_unstable_by_key(|(slot, at, _)| (*slot, *at));
        let Some(leader) = members.first().map(|(_, at, _)| flight.list[*at].seen.id) else {
            continue;
        };
        for (rank, (_, at, wing)) in members.into_iter().enumerate() {
            let Some(pilot) = &mut flight.list[at].pilot else {
                continue;
            };
            pilot.wing = (rank > 0).then(|| Wing {
                leader,
                slot: u8::try_from(rank).unwrap_or(u8::MAX),
                ..wing
            });
            // Nobody is left to follow.
            if pilot.order == Order::Follow {
                pilot.order = Order::Free;
            }
            changed.push(at);
        }
    }
    for (at, pilot) in pilots(flight) {
        let is_over = |order: Option<Order>| {
            let Some(Order::Attack(id)) = order else {
                return false;
            };
            is_lost(flight, id) || flight.find(id).is_some_and(|craft| craft.has_given_up)
        };
        let is_over = [is_over(Some(pilot.order)), is_over(pilot.planned)];
        if is_over != [false; 2]
            && let Some(pilot) = &mut flight.list[at].pilot
        {
            if is_over[0] {
                pilot.order = Order::Free;
            }
            // The pilot does what it is told until its planner has the next turn.
            if is_over[1] {
                pilot.planned = None;
            }
            changed.push(at);
        }
    }
    changed.sort_unstable();
    changed.dedup();
    (changed.into_iter())
        .filter_map(|at| Some((flight.list[at].seen.id, flight.list[at].pilot?)))
        .collect()
}

/// An AI pilot with a route who is at the place of its order flies to the next place. The mods have
/// heard that it was there, because `craft_news::look` comes first. The route ends with the last
/// place, and when somebody has given the pilot another order.
pub(super) fn fly_on(world: &mut World) {
    if world.resource::<Clock>().reason == StepReason::Predict {
        return;
    }
    let arrive_m = (world.resource::<RuleBookRes>().0).vehicles.orders.arrive_m;
    let mut over = Vec::new();
    let mut ships = world.kept::<(Entity, &CraftBody, Option<&mut CraftPilot>, &mut Route)>();
    for (entity, craft, pilot, mut route) in ships.iter_mut(world) {
        let pilot = pilot.filter(|pilot| pilot.order == route.order);
        let (Some(mut pilot), Some(at)) = (pilot, route.order.place()) else {
            over.push(entity);
            continue;
        };
        let way = at.minus(craft.body.pos);
        if dot(way, way) > arrive_m * arrive_m {
            continue;
        }
        if !route.places.is_empty() {
            let next = route.places.remove(0);
            route.order = route.order.sent_to(next);
            // The pilot thinks again at once.
            (pilot.order, pilot.until_ms) = (route.order, 0);
        }
        if route.places.is_empty() {
            over.push(entity);
        }
    }
    for entity in over {
        world.entity_mut(entity).remove::<Route>();
    }
}

/// The squad of the player in the craft `ship` gets the order `order`, or only the ship
/// `only` of it. Returns the pilots that heard it. There is none when the player has no squad, or when there is nobody
/// to attack. `marks` are the crafts that the sensors of the ship see now.
pub(super) fn order(
    flight: &mut Flight<'_>,
    ship: SimId,
    (order, only): (WingOrder, Option<SimId>),
    marks: &[Mark],
) -> Option<Vec<(SimId, CraftPilot)>> {
    let body = flight.find(ship)?.seen.body;
    let nose = body.rot.turn_f32([1.0, 0.0, 0.0]);
    // The enemy that is closest to where the ship points.
    let ahead = || {
        (marks.iter())
            .filter(|mark| mark.is_foe)
            .map(|mark| (apart(nose, mark.body.pos.minus(body.pos)), mark.id))
            .reduce(|a, b| if b.0 < a.0 { b } else { a })
            .map(|(_, id)| id)
    };
    let target = match order {
        WingOrder::Attack => Some(flight.find(ship)?.lock.or_else(ahead)?),
        _ => None,
    };
    let mut told = Vec::new();
    for craft in &mut flight.list {
        let at = craft.seen.body.pos;
        let Some(pilot) = &mut craft.pilot else {
            continue;
        };
        let is_told = only.is_none_or(|only| only == craft.seen.id);
        if !is_told || pilot.wing.is_none_or(|wing| wing.leader != ship) {
            continue;
        }
        pilot.order = match (order, target) {
            (WingOrder::Free, _) => Order::Free,
            (WingOrder::Follow, _) => Order::Follow,
            (WingOrder::Hold, _) => Order::Hold(at),
            (WingOrder::Attack, target) => target.map_or(Order::Free, Order::Attack),
        };
        told.push((craft.seen.id, *pilot));
    }
    (!told.is_empty()).then_some(told)
}

/// Where the craft `own` flies while it attacks nobody.
fn place(flight: &Flight<'_>, catalog: &VehicleCatalog, own: &Flown<'_>) -> Option<Place> {
    let pilot = own.pilot?;
    match doing(catalog, &pilot) {
        Order::Hold(at) => {
            return Some(Place {
                at,
                vel: [0.0; 3],
                rot: own.seen.body.rot,
            });
        }
        Order::Go(at) => return on_way(own, at),
        _ => {}
    }
    let wing = pilot.wing?;
    // Nobody follows a leader into a hangar or to a dock port.
    let leader = flight
        .find(wing.leader)
        .filter(|leader| leader.holder.is_none())?;
    (catalog.formation(wing.formation)?).place(wing.slot, &leader.seen.body)
}

/// The next point on the way of `own` to `at`. It is so close that no ship hurries to it.
fn on_way(own: &Flown<'_>, at: CraftPos) -> Option<Place> {
    let from = own.seen.body.pos;
    let way = at.minus(from);
    let far = dot(way, way).sqrt();
    let at = match far > STEP_M {
        true => from.past(way.map(|part| f64::from(part * (STEP_M / far))))?,
        false => at,
    };
    Some(Place {
        at,
        vel: [0.0; 3],
        rot: match far > 1.0 {
            true => along(way),
            false => own.seen.body.rot,
        },
    })
}

/// What the pilot of `own` carries out now. The plan has picked the target already.
pub(super) fn standing_orders(
    flight: &Flight<'_>,
    catalog: &VehicleCatalog,
    own: &Flown<'_>,
) -> Orders {
    let target = own.pilot.and_then(|pilot| pilot.target);
    Orders {
        targets: target.map_or(Targets::Nobody, Targets::Only),
        place: place(flight, catalog, own),
        slot: slot(own),
        helm: own.helm,
    }
}

fn slot(own: &Flown<'_>) -> u8 {
    let wing = own.pilot.and_then(|pilot| pilot.wing);
    wing.map_or(0, |wing| wing.slot)
}

/// What the pilot of `own` has to know to make a plan.
pub(super) fn new_orders(
    (flight, contacts): (&Flight<'_>, &Contacts),
    catalog: &VehicleCatalog,
    own: &Flown<'_>,
) -> Orders {
    let order = (own.pilot.as_ref()).map_or(Order::Free, |pilot| doing(catalog, pilot));
    let targets = match order {
        Order::Attack(target) => Targets::Only(target),
        Order::Follow | Order::Hold(_) => Targets::Nobody,
        Order::Free | Order::Go(_) => shared((flight, contacts), catalog, own),
    };
    Orders {
        targets,
        place: place(flight, catalog, own),
        slot: slot(own),
        helm: own.helm,
    }
}

/// Whom the squad of `own` picks for it. A craft without a squad picks for itself, and
/// so does an AI pilot who leads one while no enemy is close to the squad.
fn shared(
    (flight, contacts): (&Flight<'_>, &Contacts),
    catalog: &VehicleCatalog,
    own: &Flown<'_>,
) -> Targets {
    let wing_of = |craft: &Flown<'_>| craft.pilot.as_ref().and_then(|pilot| pilot.wing);
    let (own_id, own_wing) = (own.seen.id, wing_of(own));
    let head = own_wing.map_or(own_id, |wing| wing.leader);
    let followers = || {
        (flight.list.iter())
            .filter_map(|craft| Some((wing_of(craft)?, craft)))
            .filter(|(wing, _)| wing.leader == head)
    };
    let formation: Option<InternId> =
        (own_wing.or_else(|| followers().next().map(|(wing, _)| wing))).map(|wing| wing.formation);
    let (Some(formation), Some(leader)) = (
        formation.and_then(|formation| catalog.formation(formation)),
        flight.find(head),
    ) else {
        return Targets::Own;
    };
    // The squad with the leader, who has the place 0.
    let mut squad: Vec<(u8, &Flown<'_>)> = followers()
        .map(|(wing, craft)| (wing.slot, craft))
        .chain([(0, leader)])
        .collect();
    squad.sort_by_key(|(slot, craft)| (*slot, craft.seen.id));
    let near = formation.engage_m * formation.engage_m;
    // What one of them has found all of them know.
    let (mut known, mut of_one) = (vec![false; flight.list.len()], Vec::new());
    for (_, craft) in &squad {
        Known::by(contacts, craft).all(flight, &mut of_one);
        (known.iter_mut().zip(&of_one)).for_each(|(all, one)| *all |= one);
    }
    let foes: Vec<Foe> = (flight.list.iter().zip(known))
        .filter(|(_, is_known)| *is_known)
        .map(|(other, _)| other)
        .filter(|other| !other.seen.is_disabled && flight.attacks(own, other))
        .filter(|other| {
            let way = other.seen.body.pos.minus(leader.seen.body.pos);
            dot(way, way) <= near
        })
        .map(|other| Foe {
            id: other.seen.id,
            at: other.seen.body.pos,
        })
        .collect();
    let members: Vec<Member> = (squad.iter())
        .filter_map(|(_, craft)| {
            let pilot = (craft.pilot).filter(|pilot| doing(catalog, pilot).is_free())?;
            Some(Member {
                id: craft.seen.id,
                at: craft.seen.body.pos,
                target: pilot.target,
            })
        })
        .collect();
    let chosen = share_out(&members, &foes, formation.attackers);
    let picked = (members.iter().zip(chosen))
        .find(|(member, _)| member.id == own_id)
        .and_then(|(_, target)| target);
    match (picked, own_wing) {
        (Some(target), _) => Targets::Only(target),
        (None, Some(_)) => Targets::Nobody,
        (None, None) => Targets::Own,
    }
}
