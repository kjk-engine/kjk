//! The AI pilots of crafts.
//!
//! A craft with a [`CraftPilot`] flies by itself for as long as no player steers
//! it. What the pilot wants to do is decided now and then ([`vehicle_pilots`]), and only on
//! the authority. In every tick the pilot then moves the same controls that a
//! player has ([`vehicle_steer`]). How a pilot decides and how it flies comes from the
//! crates that plug into the engine (`vehicle_api::PilotModel`).

use bevy_ecs::prelude::{Query, Res, ResMut, Without};
use bevy_ecs::system::ParamSet;
use sim_core::SimId;
use sim_core::math::{dot, sub};
use sim_world::contacts::Contacts;
use sim_world::craft::CellPhysics;
use sim_world::craft::{
    AttachSlot, Attached, CraftBody, CraftMissile, CraftPilot, SeatState, Seats,
};
use sim_world::craft_history::CraftHistory;
use sim_world::{Fighting, Id};
use vehicle_api::{PilotDef, PilotView, SeenCraft, SensorNumbers, VehicleCatalog, VehicleDef};

use super::craft_guns::most_lag;
use super::craft_missiles::{Gunner, Locking, lock};
use super::craft_sensors::{Afloat, look_around};
use super::craft_sky::{Crafts, Flight, Flown, Sky};
use super::craft_systems::part_rules;
use super::scripts::Scripts;
use super::{Avatar, Inputs, StepReason, Streams, craft_squads, craft_turrets};
use crate::action::Action;
use crate::input::Seat;
use crate::notice::{Notice, Notices};

/// A pilot decides in every tenth tick, and the sensors of a craft look around in
/// every tenth tick. The ticks of the crafts of a cell are spread, so that not all
/// of them do so in the same one.
const PLAN_TICKS: u64 = 10;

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
    let mut others: Vec<SeenCraft<'_>> = Vec::new();
    for own in &flight.list {
        let (Some(pilot), Some(stats)) = (own.pilot, &own.stats) else {
            continue;
        };
        let Some(skill) = catalog.pilot(pilot.skill) else {
            continue;
        };
        if !is_due(own.seen.id) {
            continue;
        }
        let ahead = skill.model.looks_ahead_s(&skill.numbers);
        let matters = |other: &&Flown<'_>| {
            other.seen.id != own.seen.id
                && (plans || pilot.target == Some(other.seen.id) || can_meet(own, other, ahead))
        };
        others.clear();
        others.extend(
            (flight.list.iter().filter(matters)).map(|other| flight.seen_by(contacts, own, other)),
        );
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
                own: own.seen,
                stats,
                guns: own.guns,
                locked: own.locked,
                missile_m: own.missile_m,
                orders,
                others: &others,
            },
        );
    }
}

/// Whether `other` can come close to `own` in the next `ahead` seconds when both fly on
/// as they do now. Pilots keep more room than the sizes of both, so it counts twice.
fn can_meet(own: &Flown<'_>, other: &Flown<'_>, ahead: f32) -> bool {
    let way = other.seen.body.pos.minus(own.seen.body.pos);
    let closing = sub(own.seen.body.vel, other.seen.body.vel);
    let room = 2.0 * (own.seen.vehicle.reach + other.seen.vehicle.reach);
    let most = room + dot(closing, closing).sqrt() * ahead;
    dot(way, way) <= most * most
}

/// Whether a cell can have an AI gunner now. A cell without one and without an AI pilot
/// leaves all of this out.
fn has_guns(catalog: &VehicleCatalog, crafts: &Crafts<'_, '_>) -> bool {
    crafts.iter().any(|(_, craft, seats, ..)| {
        let vehicle = catalog.vehicle(craft.class).filter(|_| seats.is_some());
        vehicle.is_some_and(|own| (0..own.seats.len()).any(|nth| own.has_gunner(nth)))
    })
}

/// `Stage::DecideVehiclePilots`: the sensors look around, the AI pilots and the AI
/// gunners decide what to do, and the launchers of missiles get locked on what is in
/// front of them.
pub(super) fn vehicle_pilots(
    sky: Sky<'_, '_>,
    physics: Res<CellPhysics>,
    (inputs, past): (Res<Inputs>, Res<CraftHistory>),
    (mut streams, mut contacts, mut notices): (ResMut<Streams>, ResMut<Contacts>, ResMut<Notices>),
    mut crafts: ParamSet<(
        Crafts<'_, '_>,
        Query<(&Id, &mut CraftPilot)>,
        Locking<'_, '_>,
    )>,
) {
    let level = sky.level.0.clone();
    let catalog = &**level.vehicles();
    let has_sensors = (crafts.p0().iter()).any(|(_, craft, ..)| {
        let vehicle = catalog.vehicle(craft.class);
        vehicle.is_some_and(|vehicle| vehicle.record.sensors_m > 0.0)
    });
    if !has_sensors && !contacts.is_empty() {
        contacts.clear();
    }
    if !has_sensors && crafts.p1().is_empty() && !has_guns(catalog, &crafts.p0()) {
        return;
    }
    let mut flight = sky.flight(catalog, &crafts.p0());
    let is_due = |id: SimId| (sky.clock.tick + u64::from(id.0)) % PLAN_TICKS == 0;
    if has_sensors {
        let afloat: Vec<Afloat<'_>> = (flight.list.iter())
            .map(|craft| Afloat {
                id: craft.seen.id,
                body: craft.seen.body,
                vehicle: craft.seen.vehicle,
                senses: craft.senses,
                is_disabled: craft.seen.is_disabled,
                holder: craft.holder,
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
            &mut contacts,
            &afloat,
            (catalog, &sky.clock, physics.gravity),
            (&numbers, rules.forget_ms),
            (is_due, PLAN_TICKS),
        );
    }
    // Every craft looks around once in so many milliseconds.
    let since_ms = PLAN_TICKS * u64::from(sky.clock.msec);
    let fresh_ms = (sky.clock.time_ms).saturating_sub(2 * since_ms);
    let mut decided = craft_squads::close_ranks(&mut flight);
    let is_order = |(seat, action): &(Seat, Action)| match action {
        Action::OrderWing(order) => Some((*seat, *order)),
        _ => None,
    };
    for (seat, order) in inputs.0.actions().iter().filter_map(is_order) {
        let ship = sky.ship_of(seat, &crafts.p0());
        let marks = ship.map_or_else(Vec::new, |ship| flight.marks(&contacts, ship, fresh_ms));
        match ship.and_then(|ship| craft_squads::order(&mut flight, ship, order, &marks)) {
            Some(told) => decided.extend(told),
            None => notices.0.push((seat, Notice::CannotUse)),
        }
    }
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
    for at in 0..flight.list.len() {
        let own = &flight.list[at];
        if !is_due(own.seen.id) {
            continue;
        }
        let dice = &mut streams.authority;
        let chosen = craft_turrets::choose((&sky.clock, since_ms), (&flight, &contacts), own, dice);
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
            });
        }
        if let Some(player) = seat.occupant.and_then(|who| sky.player(who)) {
            let lag_ms = u64::from(inputs.0.view_lag(player)).min(most_ms);
            return Some(Gunner { lag_ms, only: None });
        }
        let pilot = craft.pilot.filter(|_| vehicle.pilot_seat() == Some(nth));
        Some(Gunner {
            lag_ms: 0,
            only: Some(pilot?.target?),
        })
    };
    let marks = |craft: SimId| flight.marks(&contacts, craft, fresh_ms);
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
    }
    lock(
        (&sky.clock, catalog, &past),
        (&part_rules(book), book.vehicles.missiles.lock_loss),
        all,
        gunner,
        marks,
    );
}

/// `Stage::MoveVehicleSteer`: what a companion in a seat decided about its own
/// body is dropped (`minds::think`), and the AI pilots move the controls of their
/// crafts.
pub(super) fn vehicle_steer(
    mut both: ParamSet<(
        (Res<Scripts>, Query<Riders>),
        (
            Sky<'_, '_>,
            Res<Contacts>,
            ParamSet<(Crafts<'_, '_>, Query<Steered, Without<CraftMissile>>)>,
        ),
    )>,
) {
    let (scripts, people) = both.p0();
    rest(&scripts, people);
    let (sky, contacts, crafts) = both.p1();
    steer(&sky, &contacts, crafts);
}

type Riders = (
    &'static Id,
    Option<&'static Avatar>,
    &'static mut Fighting,
    &'static Attached,
);

type Steered = (
    &'static Id,
    &'static mut CraftBody,
    Option<&'static mut Seats>,
    Option<&'static CraftPilot>,
);

/// Who sits in a seat and is not played by anybody does nothing with its body.
fn rest(scripts: &Scripts, mut people: Query<'_, '_, Riders>) {
    let lent = super::lent(&scripts.state.party);
    for (id, avatar, mut fighting, on) in &mut people {
        let played = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent).is_some();
        if matches!(on.slot, AttachSlot::Seat(_)) && !played {
            let rest = fighting.0.last_command.idle();
            fighting.0.last_command = rest;
        }
    }
}

/// The AI pilots steer, and the AI gunners aim and fire. A client that runs ahead of
/// the host leaves this out, because it moves only the crafts of its own player.
fn steer(
    sky: &Sky<'_, '_>,
    contacts: &Contacts,
    mut crafts: ParamSet<
        '_,
        '_,
        (
            Crafts<'_, '_>,
            Query<'_, '_, Steered, Without<CraftMissile>>,
        ),
    >,
) {
    if sky.clock.reason == StepReason::Predict {
        return;
    }
    let level = sky.level.0.clone();
    let catalog = &**level.vehicles();
    let flies = crafts.p1().iter().any(|(.., pilot)| pilot.is_some());
    if !flies && !has_guns(catalog, &crafts.p0()) {
        return;
    }
    let flight = sky.flight(catalog, &crafts.p0());
    let mut steered = Vec::new();
    each(
        (sky, catalog),
        (&flight, contacts),
        (|_| true, false),
        |skill, pilot, view| {
            let seat = view.own.vehicle.pilot_seat();
            steered.push((view.own.id, seat, skill.model.steer(&pilot, view)));
        },
    );
    for (id, mut craft, seats, _) in &mut crafts.p1() {
        let Some(own) = flight.find(id.0) else {
            continue;
        };
        let mut states: Vec<(usize, SeatState)> = (own.gunners.iter())
            .map(|gunning| {
                let state = craft_turrets::shoot(&sky.clock, &flight, own, gunning);
                (gunning.seat, state)
            })
            .collect();
        let steering = steered.binary_search_by_key(&id.0, |(id, ..)| *id);
        if let Ok(at) = steering {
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
