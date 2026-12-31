//! The AI pilots of crafts.
//!
//! A craft with a [`CraftPilot`] flies by itself for as long as no player steers
//! it. What the pilot wants to do is decided now and then ([`vehicle_pilots`]), and only on
//! the authority. In every tick the pilot then moves the same controls that a
//! player has ([`vehicle_steer`]). How a pilot decides and how it flies comes from the
//! crates that plug into the engine (`vehicle_api::PilotModel`).
//!
//! A ship with a [`Helm`] carries out the order of a player in the same way. A helmsman who
//! has no body moves the controls until somebody steers by hand.

use bevy_ecs::prelude::{Commands, Entity, Query, Res, ResMut, Without};
use bevy_ecs::system::{ParamSet, SystemParam};
use sim_core::math::{dot, fclamp, short_to_degrees};
use sim_core::{InternId, SimId};
use sim_world::contacts::{ContactLevel, Contacts};
use sim_world::craft::CellPhysics;
use sim_world::craft::{
    Attached, ControlFrame, Course, CraftBody, CraftMissile, CraftPilot, Helm, SeatState, Seats,
};
use sim_world::craft_history::CraftHistory;
use sim_world::{Clock, Fighting, Id};
use vehicle_api::{
    PilotDef, PilotRules, PilotView, SeatDef, SeenCraft, SensorNumbers, VehicleCatalog, VehicleDef,
    apart, turned,
};

use super::craft_detail::{LastPressed, Onlookers, SimpleCrafts};
use super::craft_fittings::Fittings;
use super::craft_guns::most_lag;
use super::craft_missiles::{Aims, Gunner, Locking, lock};
use super::craft_news::CraftNews;
use super::craft_sensors::{Afloat, look_around};
use super::craft_sky::{Crafts, Flight, Known, Sky};
use super::scripts::Scripts;
use super::{
    Avatar, Inputs, Object, Player, PlayerSheet, RuleBookRes, Static, StepReason, Streams,
    craft_choices, craft_minds, craft_squads, craft_turrets, sheet_of,
};
use crate::action::{Action, CraftOrder, HelmOrder};
use crate::input::Seat;
use crate::notice::{Notice, Notices};

/// Runs `with` for every pilot of `flight` that flies now.
///
/// While they make a plan (`plans`), the pilots see every craft and hear from their
/// squads whom to attack. While they steer, they see their target and what can get in
/// their way soon.
fn each(
    (sky, catalog): (&Sky<'_, '_>, &VehicleCatalog),
    (flight, contacts): (&Flight<'_>, &Contacts),
    (is_due, plans): (impl Fn(SimId) -> bool, bool),
    mut with: impl FnMut(&PilotDef, CraftPilot, &PilotView<'_>),
) {
    let rules = PilotRules::of(&sky.rulebook.0);
    let mut others: Vec<SeenCraft<'_>> = Vec::new();
    let courses = (!plans).then(|| flight.courses());
    let (mut marks, mut found) = (Vec::new(), Vec::new());
    for (nth, own) in flight.list.iter().enumerate() {
        let (Some(pilot), Some(stats)) = (own.pilot, &own.stats) else {
            continue;
        };
        let Some(skill) = catalog.pilot(pilot.skill) else {
            continue;
        };
        // A helmsman has the order already and plans nothing.
        if !is_due(own.seen.id) || plans && own.helm.is_some() {
            continue;
        }
        let ahead = skill.model.looks_ahead_s(&skill.numbers);
        let known = Known::by(contacts, own);
        others.clear();
        match &courses {
            None => {
                known.all(flight, &mut found);
                let all = flight.list.iter().zip(&found).enumerate();
                others.extend(
                    (all.filter(|(at, _)| *at != nth))
                        .map(|(_, (other, is_known))| flight.seen_by(|| *is_known, own, other)),
                );
            }
            Some(courses) => {
                let seen = |at: usize| {
                    let other = &flight.list[at];
                    flight.seen_by(|| known.has(other.seen.id), own, other)
                };
                let near = courses.meet(nth, ahead, &mut marks);
                others.extend(near.filter(|at| *at != nth).map(seen));
                // The list is by rising number, also with the target.
                let target = pilot.target.and_then(|id| Some((id, flight.place_of(id)?)));
                if let Some((id, at)) = target
                    && let Err(before) = others.binary_search_by_key(&id, |other| other.id)
                {
                    others.insert(before, seen(at));
                }
            }
        }
        let orders = match plans {
            true => craft_squads::new_orders((flight, contacts), catalog, own),
            false => craft_squads::standing_orders(flight, catalog, own),
        };
        with(
            skill,
            pilot,
            &PilotView {
                now_ms: sky.clock.time_ms,
                numbers: &skill.numbers,
                rules,
                own: own.seen,
                stats,
                guns: own.fitting.guns,
                locked: own.locked,
                missile_m: own.missile_m,
                orders,
                others: &others,
            },
        );
    }
}

/// Whether a cell can have an AI gunner or somebody at a gun now. A cell without them and without
/// an AI pilot leaves all of this out.
fn has_guns(catalog: &VehicleCatalog, crafts: &Crafts<'_, '_>) -> bool {
    crafts.iter().any(|(_, craft, seats, ..)| {
        let vehicle = catalog.vehicle(craft.class).filter(|_| seats.is_some());
        vehicle.is_some_and(|vehicle| {
            let states = seats.iter().flat_map(|seats| &seats.0);
            vehicle.has_gunners()
                || (vehicle.seats.iter().zip(states)).any(|(seat, state)| {
                    let is_manned = state.occupant.is_some() && seat.guns().next().is_some();
                    is_manned || state.lock.is_some()
                })
        })
    })
}

/// `Stage::DecideVehiclePilots`: the sensors look around, the AI pilots and the AI
/// gunners decide what to do, and the launchers of missiles get locked on what is in
/// front of them.
#[allow(clippy::type_complexity)]
pub(super) fn vehicle_pilots(
    sky: Sky<'_, '_>,
    (physics, mut onlookers): (Res<CellPhysics>, Onlookers<'_, '_>),
    (inputs, past): (Res<Inputs>, Res<CraftHistory>),
    (mut streams, mut contacts, mut notices): (ResMut<Streams>, ResMut<Contacts>, ResMut<Notices>),
    (mut news, fittings): (ResMut<CraftNews>, ResMut<Fittings>),
    mut crafts: ParamSet<(
        Crafts<'_, '_>,
        Query<(&Id, &mut CraftPilot)>,
        Locking<'_, '_>,
        Query<(Entity, &Id, &CraftBody, Option<&Helm>), Without<CraftMissile>>,
    )>,
    mut commands: Commands,
) {
    let level = sky.level.0.clone();
    let catalog = level.vehicles();
    let has_sensors = (crafts.p0().iter()).any(|(_, craft, ..)| {
        let vehicle = catalog.vehicle(craft.class);
        vehicle.is_some_and(|vehicle| vehicle.record.sensors_m > 0.0)
    });
    if !has_sensors && !contacts.is_empty() {
        contacts.clear();
    }
    let is_helm = |(_, action): &&(Seat, Action)| matches!(action, Action::OrderHelm(_));
    let orders: Vec<(Seat, Action)> = (inputs.0.actions().iter())
        .filter(is_helm)
        .cloned()
        .collect();
    let has_helm = !orders.is_empty() || crafts.p3().iter().any(|(.., helm)| helm.is_some());
    let has_pilots = !crafts.p1().is_empty() || has_guns(catalog, &crafts.p0());
    let aim = |(seat, action): &(Seat, Action)| match action {
        Action::OrderCraft(CraftOrder::Aim { hardpoint }) => Some((*seat, *hardpoint)),
        _ => None,
    };
    let aims: Vec<(Seat, Option<InternId>)> = inputs.0.actions().iter().filter_map(aim).collect();
    if !has_sensors && !has_helm && !has_pilots && aims.is_empty() {
        onlookers.clear();
        return;
    }
    let mut flight = sky.flight(catalog, fittings.into_inner(), &crafts.p0());
    onlookers.look(&flight, catalog, &sky.rulebook.0);
    let plan_ticks = sky.rulebook.0.vehicles.pilots.plan_ticks.max(1);
    let is_due = |id: SimId| (sky.clock.tick + u64::from(id.0)).is_multiple_of(plan_ticks);
    if has_sensors {
        let has_player = match catalog.sensor_changes().is_empty() {
            true => vec![false; flight.list.len()],
            false => onlookers.with_players(&flight),
        };
        let afloat: Vec<Afloat<'_>> = (flight.list.iter().zip(has_player))
            .map(|(craft, has_player)| Afloat {
                id: craft.seen.id,
                body: craft.seen.body,
                vehicle: craft.seen.vehicle,
                senses: craft.fitting.senses,
                is_disabled: craft.seen.is_disabled,
                holder: craft.holder,
                has_player,
            })
            .collect();
        let rules = &sky.rulebook.0.vehicles.sensors;
        let numbers = SensorNumbers {
            identify_share: rules.identify_share,
            scan_share: rules.scan_share,
            scan_ms: rules.scan_ms,
            keep_share: rules.keep_share,
        };
        look_around(
            (&mut contacts, &mut news, &mut onlookers.tallies),
            &afloat,
            (catalog, &sky.clock, physics.gravity),
            (&numbers, rules.forget_ms),
            (is_due, plan_ticks),
        );
    }
    // Every craft looks around once in so many milliseconds.
    let since_ms = plan_ticks * u64::from(sky.clock.msec);
    let fresh_ms = (sky.clock.time_ms).saturating_sub(2 * since_ms);
    let mut decided = craft_squads::close_ranks(&mut flight);
    let is_order = |(seat, action): &(Seat, Action)| match action {
        Action::OrderWing(order) => Some((*seat, (*order, None))),
        Action::OrderCraft(CraftOrder::Ship { ship, order }) => {
            Some((*seat, (*order, Some(*ship))))
        }
        _ => None,
    };
    for (seat, order) in inputs.0.actions().iter().filter_map(is_order) {
        // A gunner or a passenger does not order the ships of somebody else.
        let ship = sky.ship_of(seat, &crafts.p0()).filter(|(ship, nth)| {
            let seats = flight.find(*ship).map(|own| &own.seen.vehicle.seats);
            let own = seats.and_then(|seats| seats.get(usize::from(*nth)));
            own.is_some_and(SeatDef::commands)
        });
        let ship = ship.map(|(ship, _)| ship);
        let marks = ship.map_or_else(Vec::new, |ship| {
            flight.marks(&contacts, (ship, Aims::Missiles(None)), fresh_ms)
        });
        match ship.and_then(|ship| craft_squads::order(&mut flight, ship, order, &marks)) {
            Some(told) => decided.extend(told),
            None => notices.0.push((seat, Notice::CannotUse)),
        }
    }
    if has_helm {
        let given: Vec<(SimId, Option<Helm>)> = (orders.iter())
            .filter_map(|(seat, action)| {
                let Action::OrderHelm(order) = action else {
                    return None;
                };
                let ship = sky.ship_of(*seat, &crafts.p0());
                let view = inputs.0.get(*seat).map(|command| command.angles);
                let ship = ship.filter(|(ship, _)| {
                    let all = crafts.p3();
                    (all.iter().find(|(_, id, ..)| id.0 == *ship))
                        .is_some_and(|(_, _, body, _)| catalog.flies(body))
                });
                let given = ship.and_then(|ship| {
                    Some((
                        ship.0,
                        helm_order(&flight, &contacts, (ship, view), *order)?,
                    ))
                });
                if given.is_none() {
                    notices.0.push((*seat, Notice::CannotUse));
                }
                given
            })
            .collect();
        for (entity, id, _, helm) in &crafts.p3() {
            let told = given.iter().rev().find(|(ship, _)| *ship == id.0);
            // An order about a craft that is gone or out of action ends.
            let is_over = || {
                let target = helm.and_then(Helm::target);
                target.is_some_and(|target| {
                    flight
                        .find(target)
                        .is_none_or(|craft| craft.seen.is_disabled)
                })
            };
            match told {
                Some((_, Some(helm))) => {
                    commands.entity(entity).insert(*helm);
                }
                Some((_, None)) => {
                    commands.entity(entity).remove::<Helm>();
                }
                None if is_over() => {
                    commands.entity(entity).remove::<Helm>();
                }
                None => {}
            }
        }
    }
    decided.extend(craft_choices::choose(
        (&mut flight, &contacts),
        catalog,
        &crafts.p0(),
        is_due,
        &sky.rulebook.0,
    ));
    each(
        (&sky, catalog),
        (&flight, &contacts),
        (is_due, true),
        |skill, mut pilot, view| {
            skill.model.plan(&mut pilot, view, &mut streams.authority);
            decided.push((view.own.id, pilot));
        },
    );
    // What a pilot planned comes after what its squad changed.
    for (id, pilot) in &decided {
        if let Some(at) = flight.place_of(*id) {
            flight.list[at].pilot = Some(*pilot);
        }
    }
    if !decided.is_empty() {
        decided.sort_by_key(|(id, _)| *id);
        for (id, mut pilot) in &mut crafts.p1() {
            if let Some(new) = flight.find(id.0).and_then(|craft| craft.pilot)
                && decided.binary_search_by_key(&id.0, |(id, _)| *id).is_ok()
            {
                *pilot = new;
            }
        }
    }
    let has_turn = |at: &usize| {
        let craft = &flight.list[*at];
        !craft.gunners.is_empty() && is_due(craft.seen.id)
    };
    let due: Vec<usize> = (0..flight.list.len()).filter(has_turn).collect();
    let picked = craft_turrets::choose((&flight, &contacts), &due);
    for (at, picked) in due.into_iter().zip(picked) {
        let (own, dice) = (&flight.list[at], &mut streams.authority);
        let chosen = craft_turrets::turn_to((&sky.clock, since_ms), own, picked, dice);
        for (gunning, (_, state)) in flight.list[at].gunners.iter_mut().zip(chosen) {
            gunning.state = state;
        }
    }
    let most_ms = most_lag(&sky.clock, &sky.rulebook, &past);
    let gunner = |craft: SimId, vehicle: &VehicleDef, (nth, seat): (usize, &SeatState)| {
        let craft = flight.find(craft)?;
        if let Some(gunning) = craft.gunners.iter().find(|gunning| gunning.seat == nth) {
            return Some(Gunner {
                lag_ms: 0,
                only: Some(gunning.state.prey?),
                is_player: false,
            });
        }
        if let Some(player) = seat.occupant.and_then(|who| sky.player(who)) {
            let lag_ms = u64::from(inputs.0.view_lag(player)).min(most_ms);
            return Some(Gunner {
                lag_ms,
                only: None,
                is_player: true,
            });
        }
        let pilot = craft.pilot.filter(|_| vehicle.pilot_seat() == Some(nth));
        Some(Gunner {
            lag_ms: 0,
            only: Some(pilot?.target?),
            is_player: false,
        })
    };
    let aimed = new_aims(
        (&sky, catalog, &contacts),
        &aims,
        &crafts.p0(),
        &mut notices,
    );
    let marks = |craft: SimId, aims: Aims| flight.marks(&contacts, (craft, aims), fresh_ms);
    let book = &sky.rulebook.0;
    let mut all = crafts.p2();
    for (id, _, mut seats, _) in &mut all {
        let gunners = (flight.find(id.0)).map_or(&[][..], |craft| &craft.gunners);
        for nth in 0..seats.0.len() {
            let gunning = gunners.iter().find(|gunning| gunning.seat == nth);
            let (prey, error) =
                gunning.map_or((None, [0; 2]), |own| (own.state.prey, own.state.error));
            if (seats.0[nth].prey, seats.0[nth].error) != (prey, error) {
                (seats.0[nth].prey, seats.0[nth].error) = (prey, error);
            }
        }
        for (_, nth, part) in aimed.iter().filter(|(craft, ..)| *craft == id.0) {
            seats.0[*nth].part = *part;
        }
    }
    let supply = |craft: SimId| flight.find(craft)?.fitting.supply.as_ref();
    lock(
        (&sky.clock, catalog, &past),
        (supply, book),
        all,
        gunner,
        marks,
    );
}

/// The seats that aim at another part of their target from now on, each with its craft, its place
/// in the craft and the hardpoint.
///
/// `asked` are the orders of players. A player can aim at a part when the seat has the craft as its
/// target, when the sensors know what kind of craft it is, and when shots can hit the part on its
/// own. Whoever has no sensors sees what kind of craft it is. The aim ends when the part is
/// destroyed or gone.
fn new_aims(
    (sky, catalog, contacts): (&Sky<'_, '_>, &VehicleCatalog, &Contacts),
    asked: &[(Seat, Option<InternId>)],
    crafts: &Crafts<'_, '_>,
    notices: &mut Notices,
) -> Vec<(SimId, usize, Option<InternId>)> {
    let has_part = |target: SimId, part: InternId| {
        let (_, craft, _, systems, ..) = crafts.iter().find(|(id, ..)| id.0 == target)?;
        let mut aims = catalog.vehicle(craft.class)?.aims(systems.as_deref()?);
        Some(aims.any(|place| place.id == part))
    };
    let mut aimed = Vec::new();
    for (id, _, seats, ..) in crafts {
        for (nth, seat) in seats.iter().flat_map(|seats| seats.0.iter().enumerate()) {
            let (Some(target), Some(part)) = (seat.lock, seat.part) else {
                continue;
            };
            if has_part(target, part) != Some(true) {
                aimed.push((id.0, nth, None));
            }
        }
    }
    for (seat, part) in asked {
        let own = sky.ship_of(*seat, crafts).and_then(|(ship, nth)| {
            let (_, craft, seats, ..) = crafts.iter().find(|(id, ..)| id.0 == ship)?;
            let nth = usize::from(nth);
            let target = seats?.0.get(nth)?.lock?;
            let has_sensors = catalog.vehicle(craft.class)?.record.sensors_m > 0.0;
            let is_known =
                !has_sensors || contacts.between(ship, target)?.level > ContactLevel::Detected;
            let has_part = || part.is_none_or(|part| has_part(target, part) == Some(true));
            (is_known && has_part()).then_some((ship, nth, *part))
        });
        match own {
            Some(own) => aimed.push(own),
            None => notices.0.push((*seat, Notice::CannotUse)),
        }
    }
    aimed
}

/// What the ship `ship` does when somebody in its seat `nth` who looks at `view` gives the
/// order `order`. `Some(None)` ends the order that it had. There is no answer when the seat
/// gives no orders, or when there is no craft that the order can be about.
fn helm_order(
    flight: &Flight<'_>,
    contacts: &Contacts,
    ((ship, nth), view): ((SimId, u8), Option<[i16; 3]>),
    order: HelmOrder,
) -> Option<Option<Helm>> {
    let own = flight.find(ship)?;
    let seat = own.seen.vehicle.seats.get(usize::from(nth))?;
    if !seat.commands() {
        return None;
    }
    let (course, speed) = match order {
        HelmOrder::End => return Some(None),
        HelmOrder::Course { speed } => {
            let [down, left, _] = view?.map(short_to_degrees);
            (Course::Heading(turned([left, -down, 0.0])), speed)
        }
        HelmOrder::Keep {
            to,
            side,
            far_m,
            speed,
        } => {
            let body = &own.seen.body;
            let nose = body.rot.turn_f32([1.0, 0.0, 0.0]);
            let known = Known::by(contacts, own);
            let others = || {
                (flight.list.iter()).filter(|other| {
                    other.seen.id != ship && !other.seen.is_disabled && known.has(other.seen.id)
                })
            };
            let ahead = || {
                others()
                    .map(|other| (apart(nose, other.seen.body.pos.minus(body.pos)), other))
                    .reduce(|a, b| if b.0 < a.0 { b } else { a })
                    .map(|(_, other)| other)
            };
            let to = match to.or(own.lock) {
                Some(id) => others().find(|other| other.seen.id == id)?,
                None => ahead()?,
            };
            let way = to.seen.body.pos.minus(body.pos);
            let most = f32::from(u16::MAX);
            let far_m = match far_m {
                0 => fclamp(dot(way, way).sqrt(), 1.0, most) as u16,
                far_m => far_m,
            };
            let to = to.seen.id;
            (Course::Keep { to, side, far_m }, speed)
        }
    };
    Some(Some(Helm {
        course,
        speed,
        is_let_go: false,
    }))
}

/// `Stage::MoveVehicleSteer`: what a companion in a seat decided about its own
/// body is dropped (`minds::think`), except that it fires a pistol from an open seat. Then the
/// AI pilots move the controls of their crafts.
#[allow(clippy::type_complexity)]
pub(super) fn vehicle_steer(
    mut both: ParamSet<(
        (Aboard<'_, '_>, Query<Riders>),
        (
            (Sky<'_, '_>, ResMut<Fittings>),
            (Res<Contacts>, Res<SimpleCrafts>, Res<LastPressed>),
            ParamSet<(Crafts<'_, '_>, Query<Steered, Without<CraftMissile>>)>,
        ),
    )>,
) {
    let (aboard, people) = both.p0();
    rest(&aboard, people);
    let ((sky, fittings), (contacts, simple, last), crafts) = both.p1();
    let fittings = fittings.into_inner();
    steer((&sky, fittings), (&contacts, &simple, &last), crafts);
}

/// What the characters in seats need to know.
#[derive(SystemParam)]
pub(super) struct Aboard<'w, 's> {
    clock: Res<'w, Clock>,
    level: Res<'w, Static>,
    rulebook: Res<'w, RuleBookRes>,
    scripts: Res<'w, Scripts>,
    crafts: Query<'w, 's, (&'static Id, &'static CraftBody, &'static Seats)>,
}

type Riders = (
    &'static Id,
    Option<&'static Avatar>,
    (Option<&'static Object>, Option<&'static PlayerSheet>),
    &'static mut Player,
    &'static mut Fighting,
    &'static Attached,
);

type Steered = (
    &'static Id,
    &'static mut CraftBody,
    Option<&'static mut Seats>,
    Option<&'static CraftPilot>,
    Option<&'static Helm>,
);

/// Who sits in a seat and is not played by anybody does nothing with its body. With a pistol in
/// an open seat it looks at its enemy and fires.
fn rest(aboard: &Aboard<'_, '_>, mut people: Query<'_, '_, Riders>) {
    let book = &aboard.rulebook.0;
    let lent = super::lent(&aboard.scripts.state.party);
    let catalog = aboard.level.0.vehicles();
    for (id, avatar, (object, sheet), mut player, mut fighting, on) in &mut people {
        let Some(nth) = on.slot.seat() else {
            continue;
        };
        if super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent).is_some() {
            continue;
        }
        let nth = usize::from(nth);
        let own = aboard
            .crafts
            .iter()
            .find(|(craft, ..)| craft.0 == on.parent);
        let has_free_hands = own.is_some_and(|(_, craft, seats)| {
            let seat = (catalog.vehicle(craft.class)).and_then(|vehicle| vehicle.seats.get(nth));
            (seat.zip(seats.0.get(nth)))
                .is_some_and(|(seat, state)| craft_minds::frees_the_hands(seat, state))
        });
        let fighter = &mut fighting.0;
        let told = fighter.last_command;
        fighter.last_command = told.idle();
        if !has_free_hands || !craft_minds::has_pistol(&sheet_of(sheet, object), fighter, book) {
            continue;
        }
        fighter.last_command = craft_minds::with_pistol(told.idle(), &told);
        craft_minds::draws(fighter, false);
        craft_minds::at_ease(fighter, aboard.clock.time_ms);
        player.0.command_angles = told.angles;
        crate::motion::look_around(&mut player.0, told.angles, book);
    }
}

/// The AI pilots steer, and the AI gunners aim and fire. A client that runs ahead of
/// the host moves only the crafts of its own player, so it carries out only the orders for
/// their helms.
fn steer(
    (sky, fittings): (&Sky<'_, '_>, &mut Fittings),
    (contacts, simple, last): (&Contacts, &SimpleCrafts, &LastPressed),
    mut crafts: ParamSet<
        '_,
        '_,
        (
            Crafts<'_, '_>,
            Query<'_, '_, Steered, Without<CraftMissile>>,
        ),
    >,
) {
    let predicting = sky.clock.reason == StepReason::Predict;
    let level = sky.level.0.clone();
    let catalog = level.vehicles();
    let has_helm = crafts.p1().iter().any(|(.., helm)| helm.is_some());
    let mut flies = || {
        crafts
            .p1()
            .iter()
            .any(|(_, _, _, pilot, _)| pilot.is_some())
    };
    if !has_helm && (predicting || !flies() && !has_guns(catalog, &crafts.p0())) {
        return;
    }
    let flight = sky.flight(catalog, fittings, &crafts.p0());
    let mut steered = Vec::new();
    let by_order = |id: SimId| flight.find(id).is_some_and(|craft| craft.helm.is_some());
    let every = u32::try_from(sky.rulebook.0.vehicles.detail.steer_ticks).unwrap_or(1);
    let tick = sky.clock.tick;
    let moves = |id: SimId| simple.moves(id, tick, every);
    each(
        (sky, catalog),
        (&flight, contacts),
        (
            |id| if predicting { by_order(id) } else { moves(id) },
            false,
        ),
        |skill, pilot, view| {
            let seat = view.own.vehicle.pilot_seat();
            steered.push((view.own.id, seat, skill.model.steer(&pilot, view)));
        },
    );
    for (id, mut craft, seats, ..) in &mut crafts.p1() {
        let Some(own) = flight.find(id.0) else {
            continue;
        };
        let steering = steered.binary_search_by_key(&id.0, |(id, ..)| *id);
        if own.helm.is_some() {
            // The player at the helm still looks around, fires and presses the buttons.
            if let Ok(at) = steering {
                let (.., steering) = steered[at];
                craft.control = ControlFrame {
                    look: craft.control.look,
                    buttons: craft.control.buttons | steering.control.buttons,
                    ..steering.control
                };
            }
        }
        if predicting {
            continue;
        }
        if !moves(id.0) {
            // The crew keeps to what it pressed in the last tick.
            if let (Some(control), None) = (last.control(id.0), own.helm) {
                craft.control = control;
            }
            if let Some(mut seats) = seats {
                for (seat, fires) in last.fires(id.0) {
                    seats.0[seat].fires = fires;
                }
            }
            continue;
        }
        // The turrets of a simple craft turn for all the ticks until the next look.
        let turns = if simple.has(id.0) { every } else { 1 };
        let msec = sky.clock.msec.saturating_mul(turns);
        let mut states: Vec<(usize, SeatState)> = (own.gunners.iter())
            .map(|gunning| {
                let state = craft_turrets::shoot(msec, &flight, own, gunning);
                (gunning.seat, state)
            })
            .collect();
        if let (Ok(at), None) = (steering, own.helm) {
            let (_, seat, steering) = steered[at];
            craft.control = steering.control;
            let state = seat.and_then(|seat| Some((seat, *seats.as_ref()?.0.get(seat)?)));
            states.extend(state.map(|(seat, state)| {
                let fires = steering.fires;
                (seat, SeatState { fires, ..state })
            }));
        }
        let Some(mut seats) = seats else { continue };
        for (seat, state) in states {
            if seats.0[seat] != state {
                seats.0[seat] = state;
            }
        }
    }
}
