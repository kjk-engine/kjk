//! Repairs of the parts of crafts, and of the hull at a workshop. A workshop also sells other
//! parts ([`trade`]).
//!
//! There are three ways to repair a part. A crew member in a seat with the channel
//! `repair` works on the part that is damaged the most ([`engineers`]). A character who
//! holds the use key at the repair spot of a part works on that one ([`by_hand`]). Both
//! can repair a part only up to `vehicles.repair.field_most`. A craft with
//! `repairs_docked` repairs everything of the crafts that are docked at it, and one with
//! `workshop_m` everything of those that stand beside it on the ground
//! (`vehicle_api::VehicleCatalog::workshop`).
//!
//! The repair spots of a ship with an inside are in another cell than the ship. The
//! universe finds the characters there before the cells step (`universe_aboard`), and
//! the ship's cell gets their work in [`FromInside`].
//!
//! The workshop is no part of the scripts' stage, because a server without the files of a game has
//! no scripts of KOTOR.

use std::collections::BTreeSet;
use std::sync::Arc;

use bevy_ecs::prelude::{DetectChangesMut, Resource, World};
use collision::UNIT;
use rules::RuleBook;
use sim_core::campaign::Request;
use sim_core::craft::CraftRequest;
use sim_core::math::{dot, scale, sub};
use sim_core::{InternId, SimId};
use sim_world::craft::{Attached, CraftBody, CraftSystems, RigidState, Seats};
use sim_world::{Clock, Id};
use vehicle_api::{VehicleCatalog, VehicleDef};

use super::craft_seats::{Insides, Person};
use super::mod_campaign::{Reader, ask_for_scripts};
use super::scripts::Scripts;
use super::{
    Avatar, Fighting, Inputs, Object, Player, PlayerSheet, RuleBookRes, Static, craft_travel,
    sheet_of,
};
use crate::action::{Action, CraftOrder};
use crate::combat::sheet::{Ability, Sheet, skills};
use crate::input::{Seat, TickInput, buttons};
use crate::kept::KeepsQueries as _;
use crate::notice::{Notice, Notices};

/// A part without any damage has so many points.
const WHOLE: u16 = 1_000;

/// What somebody does for a part in this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Work {
    craft: SimId,
    /// The hardpoint that the part is in.
    hardpoint: InternId,
    /// How many thousandths of its strength the part gets back in a second.
    per_s: u32,
}

/// What characters inside of crafts repair, who are in another cell than the craft. The
/// universe says it before each tick, so no snapshot has it.
#[derive(Debug, Clone, Default, Resource)]
pub(crate) struct FromInside(Option<Arc<Vec<Work>>>);

impl FromInside {
    /// No work needs no memory, because every rewind of a client makes such a value.
    pub fn new(work: Vec<Work>) -> Self {
        Self((!work.is_empty()).then(|| Arc::new(work)))
    }
}

/// How fast somebody with so many points of Repair works.
fn speed(points: i32, book: &RuleBook) -> u32 {
    let rules = &book.vehicles.repair;
    rules.per_s + points.max(0) as u32 * rules.per_rank
}

/// The points of Repair that a character with `sheet` has, as the games count them.
fn points_of(sheet: &Sheet, book: &RuleBook) -> i32 {
    sheet.skill_with_rules(skills::REPAIR, book) + sheet.modifier(Ability::Intelligence)
}

/// How much of `per_s` falls into a tick that ends at `time_ms` and is `msec` long. Over
/// a second it is `per_s` exactly.
fn due(per_s: u64, (time_ms, msec): (u64, u32)) -> u64 {
    let until = |time_ms: u64| time_ms * per_s / 1_000;
    until(time_ms) - until(time_ms.saturating_sub(u64::from(msec)))
}

/// The players who hold the use key.
pub(crate) fn holding(input: &TickInput) -> Vec<Seat> {
    (input.iter())
        .filter(|(_, command)| command.buttons & buttons::USE_HELD != 0)
        .map(|(seat, _)| seat)
        .collect()
}

/// The hardpoints of `systems` whose parts a crew can repair now. An escape pod that is
/// gone cannot be repaired.
fn damaged(
    catalog: &VehicleCatalog,
    systems: &CraftSystems,
    most: u16,
) -> impl Iterator<Item = (InternId, u16)> {
    (systems.parts.iter())
        .filter(move |part| part.integrity < most)
        .filter(|part| (catalog.part(part.part)).is_none_or(|part| part.pod.is_none()))
        .map(|part| (part.hardpoint, part.integrity))
}

/// The vehicle's record of the craft `id`, and the hardpoints with parts that a crew can
/// repair now.
pub(crate) fn needs(world: &mut World, id: SimId) -> Option<(InternId, Vec<InternId>)> {
    let level = world.resource::<Static>().0.clone();
    let most = world.resource::<RuleBookRes>().0.vehicles.repair.field_most;
    let mut crafts = world.kept::<(&Id, &CraftBody, &CraftSystems)>();
    let (_, craft, systems) = crafts.iter(world).find(|(own, ..)| own.0 == id)?;
    let needs = damaged(level.vehicles(), systems, most).map(|(hardpoint, _)| hardpoint);
    Some((craft.class, needs.collect()))
}

/// The work of the players `holding` the use key at the repair spots of the craft `id`,
/// which is at `body` as they see it. Each of them works on the nearest part that
/// `needs` it. Somebody in a seat, or who fights hand to hand, does not repair.
pub(crate) fn by_hand(
    world: &mut World,
    vehicle: &VehicleDef,
    (id, body): (SimId, &RigidState),
    needs: &[InternId],
    holding: &[Seat],
) -> Vec<Work> {
    let spots: Vec<(InternId, [f32; 3])> = (vehicle.hardpoints.iter())
        .filter(|hardpoint| needs.contains(&hardpoint.id))
        .filter_map(|hardpoint| {
            let at = body.point(hardpoint.record.repair_at?);
            Some((hardpoint.id, at.map(|part| part as f32)))
        })
        .collect();
    if spots.is_empty() {
        return Vec::new();
    }
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    let lent = super::lent(&world.resource::<Scripts>().state.party);
    let mut rows = world.kept::<(
        &Id,
        Option<&Avatar>,
        &Player,
        &Fighting,
        Option<&Attached>,
        (Option<&PlayerSheet>, Option<&Object>),
    )>();
    (rows.iter(world))
        .filter(|(.., fighting, on, _)| on.is_none() && fighting.0.alive() && !fighting.0.is_held())
        .filter(|(who, avatar, ..)| {
            let seat = super::keyed_by(avatar.map(|avatar| avatar.0), who.0, lent);
            seat.is_some_and(|seat| holding.contains(&seat))
        })
        .filter_map(|(.., player, _, _, (sheet, object))| {
            let from = scale(player.0.origin, UNIT);
            let far = |spot: [f32; 3]| {
                let way = sub(spot, from);
                dot(way, way).sqrt()
            };
            let (hardpoint, spot) =
                (spots.iter()).min_by(|(_, a), (_, b)| far(*a).total_cmp(&far(*b)))?;
            (far(*spot) <= book.vehicles.repair.reach_m).then(|| Work {
                craft: id,
                hardpoint: *hardpoint,
                per_s: speed(points_of(&sheet_of(sheet, object), &book), &book),
            })
        })
        .collect()
}

/// The work of the players beside the crafts of this cell that have no inside.
fn beside(world: &mut World) -> Vec<Work> {
    let holding = holding(&world.resource::<Inputs>().0);
    if holding.is_empty() {
        return Vec::new();
    }
    let level = world.resource::<Static>().0.clone();
    let insides = world.resource::<Insides>().clone();
    let most = world.resource::<RuleBookRes>().0.vehicles.repair.field_most;
    let mut crafts = world.kept::<(&Id, &CraftBody, &CraftSystems)>();
    let near: Vec<(SimId, CraftBody, Vec<InternId>)> = (crafts.iter(world))
        .filter(|(id, ..)| !insides.has(id.0))
        .map(|(id, craft, systems)| {
            let needs = damaged(level.vehicles(), systems, most);
            let needs = needs.map(|(hardpoint, _)| hardpoint);
            (id.0, *craft, needs.collect())
        })
        .filter(|(.., needs): &(_, _, Vec<InternId>)| !needs.is_empty())
        .collect();
    let mut found = Vec::new();
    for (id, craft, needs) in near {
        if let Some(vehicle) = level.vehicles().vehicle(craft.class) {
            found.extend(by_hand(world, vehicle, (id, &craft.body), &needs, &holding));
        }
    }
    found
}

/// The work of the crew in the seats with the channel `repair`. Everybody in such a seat who is
/// awake repairs the part of the craft that is damaged the most. A crew without a body gives up a craft
/// that is out of action. Otherwise a ship that needs only one of its parts would work again at
/// once.
fn engineers(world: &mut World) -> Vec<Work> {
    let level = world.resource::<Static>().0.clone();
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    let most = book.vehicles.repair.field_most;
    // Who repairs what. A crew member without a body has only points.
    let mut hands: Vec<(Option<SimId>, i32, SimId, InternId)> = Vec::new();
    let mut crafts = world.kept::<(&Id, &CraftBody, &CraftSystems, &Seats)>();
    for (id, craft, systems, seats) in crafts.iter(world) {
        let damaged = damaged(level.vehicles(), systems, most);
        let Some((worst, _)) = damaged.min_by_key(|(_, integrity)| *integrity) else {
            continue;
        };
        let Some(vehicle) = level.vehicles().vehicle(craft.class) else {
            continue;
        };
        let is_out = vehicle.is_disabled(Some(systems));
        for (seat, state) in vehicle.seats.iter().zip(&seats.0) {
            let crew = seat.crew(state).filter(|_| !is_out);
            if seat.repairs() && (state.occupant.is_some() || crew.is_some()) {
                let points = i32::from(crew.unwrap_or(0));
                hands.push((state.occupant, points, id.0, worst));
            }
        }
    }
    if hands.is_empty() {
        return Vec::new();
    }
    let mut people = world.kept::<(&Id, &Fighting, Option<&PlayerSheet>, Option<&Object>)>();
    let mut found = Vec::new();
    for (who, points, craft, hardpoint) in hands {
        let points = who.map_or(Some(points), |who| {
            let mut people = people.iter(world);
            let (_, _, sheet, object) =
                people.find(|(id, fighting, ..)| id.0 == who && fighting.0.alive())?;
            Some(points_of(&sheet_of(sheet, object), &book))
        });
        found.extend(points.map(|points| Work {
            craft,
            hardpoint,
            per_s: speed(points, &book),
        }));
    }
    found
}

/// The parts of the crafts get back what the crews and the stations repair in this tick.
/// Only the authority does this.
pub(super) fn run(world: &mut World) {
    let inside = std::mem::take(&mut *world.resource_mut::<FromInside>());
    let mut work = inside.0.map_or_else(Vec::new, |work| work.to_vec());
    work.extend(beside(world));
    work.extend(engineers(world));
    let level = world.resource::<Static>().0.clone();
    let catalog = level.vehicles();
    let book = Arc::clone(&world.resource::<RuleBookRes>().0);
    let rules = &book.vehicles.repair;
    let stands = (!level.is_open_space()).then_some(book.vehicles.workshop.stands_m_s);
    let mut crafts = world.kept::<(&Id, &CraftBody, &CraftSystems)>();
    let mut bodies = world.kept::<(&Id, &CraftBody, Option<&CraftSystems>)>();
    let shops: Vec<_> = (bodies.iter(world))
        .filter(|(_, craft, _)| {
            let vehicle = catalog.vehicle(craft.class);
            vehicle.is_some_and(VehicleDef::has_workshop)
        })
        .map(|(id, craft, systems)| (id.0, craft, systems))
        .collect();
    if work.is_empty() && shops.is_empty() {
        return;
    }
    // The crafts at a workshop, by rising number.
    let mut at_shops: Vec<SimId> = Vec::new();
    if !shops.is_empty() {
        let is_at = |(id, craft, _): &(&Id, &CraftBody, &CraftSystems)| {
            let shop = catalog.workshop((id.0, craft), shops.iter().copied(), stands);
            shop.is_some()
        };
        at_shops.extend(crafts.iter(world).filter(is_at).map(|(id, ..)| id.0));
        at_shops.sort_unstable();
    }
    let clock = world.resource::<Clock>();
    let tick = (clock.time_ms, clock.msec);
    let mut crafts = world.kept::<(&Id, &CraftBody, &mut CraftSystems)>();
    for (id, craft, mut systems) in crafts.iter_mut(world) {
        let is_at_shop = at_shops.binary_search(&id.0).is_ok();
        if !is_at_shop && !work.iter().any(|work| work.craft == id.0) {
            continue;
        }
        // Whether anything changed is known only afterwards.
        let own = systems.bypass_change_detection();
        let mut changed = false;
        for part in &mut own.parts {
            let mut give = |per_s: u32, most: u16| {
                let gain = due(u64::from(per_s), tick).min(u64::from(WHOLE)) as u16;
                if gain > 0 && part.integrity < most {
                    part.integrity = (part.integrity + gain).min(most);
                    changed = true;
                }
            };
            if is_at_shop {
                give(rules.station_per_s, WHOLE);
            }
            for work in &work {
                if work.craft == id.0 && work.hardpoint == part.hardpoint {
                    give(work.per_s, rules.field_most);
                }
            }
        }
        let points = (catalog.vehicle(craft.class)).map_or(0, |vehicle| vehicle.record.hull_points);
        if is_at_shop && own.hull < points {
            let per_s = points as u64 * u64::from(rules.station_per_s) / 1_000;
            let gain = due(per_s.max(1), tick).min(points as u64) as i32;
            own.hull = own.hull.saturating_add(gain).min(points);
            changed |= gain > 0;
        }
        if changed {
            systems.set_changed();
        }
    }
}

/// Carries out what the players in `people` ordered from the workshops in this tick
/// (`CraftOrder::Part`). The parts change at the end of the tick, and the price is that of the
/// parts before it, so a craft gets one change in a tick.
pub(super) fn trade(world: &mut World, people: &[Person]) {
    let orders = world.resource::<Inputs>().0.actions().iter();
    let orders = orders.filter_map(|(seat, action)| match action.bare() {
        Action::OrderCraft(CraftOrder::Part { hardpoint, part }) => {
            Some((*seat, (*hardpoint, *part)))
        }
        _ => None,
    });
    let orders: Vec<(Seat, (InternId, Option<InternId>))> = orders.collect();
    let mut changed = BTreeSet::new();
    for (seat, change) in orders {
        if let Err(notice) = buy(world, people, seat, change, &mut changed) {
            world.resource_mut::<Notices>().0.push((seat, notice));
        }
    }
}

/// The workshop changes a part of the craft that the player `seat` commands, and that player pays
/// for it. A passenger cannot sell the parts of somebody else's ship, and neither can somebody who
/// is knocked out.
fn buy(
    world: &mut World,
    people: &[Person],
    seat: Seat,
    (hardpoint, part): (InternId, Option<InternId>),
    changed: &mut BTreeSet<SimId>,
) -> Result<(), Notice> {
    let buyer = (people.iter()).find(|person| person.seat == Some(seat) && person.able);
    let sits = buyer.and_then(|buyer| Some((buyer.id, buyer.on?)));
    let (buyer, on) = sits.ok_or(Notice::CannotUse)?;
    let craft = on.parent;
    if changed.contains(&craft) || !craft_travel::is_in_command(world, &on) {
        return Err(Notice::CannotUse);
    }
    let price = Reader::new(vec![&*world]).part_price(craft, (hardpoint, part))?;
    let mut scripts = world.resource_mut::<Scripts>();
    let purse = scripts.state.payer(buyer.0);
    if scripts.state.gold_of(purse) < price {
        return Err(Notice::CannotAfford);
    }
    scripts.state.add_gold(purse, -price);
    scripts.gather_goods_again();
    changed.insert(craft);
    let request = CraftRequest::Refit {
        craft,
        hardpoint,
        part: part.unwrap_or(InternId::NONE),
    };
    ask_for_scripts(world, Request::Craft(request));
    Ok(())
}
