//! Guided missiles: how a seat locks them on a craft, and how they follow it.
//!
//! A launcher is a gun whose shot has a guidance record. While a craft that the
//! sensors have found is in front of a launcher, the seat of the launcher gets a
//! lock on it ([`lock`]). A missile that is fired with a complete lock follows that
//! craft ([`fly`]). A missile without one flies straight on. A function of a mod can say where
//! missiles turn instead ([`vehicle_api::MissileGuide`]).
//!
//! A missile is an entity, because everybody has to be told where it goes. Only the
//! authority moves it. A client shows it like the crafts of others.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy_ecs::prelude::{Commands, Entity, Query};
use sim_core::math::{Vec3, mad, sub};
use sim_core::{CraftPos, InternId, SimId};
use sim_world::craft::{
    CraftBody, CraftMissile, CraftShot, CraftSystems, RigidState, SeatState, Seats, triggers,
};
use sim_world::craft_history::CraftHistory;
use sim_world::{Clock, Id};
use vehicle_api::{
    Guided, GuidedMissile, MissileGuide, ShotDef, Sight, Supply, VehicleCatalog, VehicleDef,
};

use super::craft_range::{Crafts, Struck, Way};

/// The missiles of a cell.
pub(super) type Flying<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Id,
        &'static mut CraftBody,
        &'static mut CraftMissile,
    ),
>;

/// The crafts whose seats can have a lock.
pub(super) type Locking<'w, 's> = Query<
    'w,
    's,
    (
        &'static Id,
        &'static CraftBody,
        &'static mut Seats,
        &'static CraftSystems,
    ),
>;

/// What `shot` is when it comes out of a launcher. `part` is the hardpoint of `target` that it
/// flies to.
pub(super) fn launched(
    shot: &CraftShot,
    target: Option<SimId>,
    part: Option<InternId>,
) -> (CraftBody, CraftMissile) {
    let body = RigidState {
        vel: shot.vel,
        ..RigidState::at(shot.from, vehicle_api::along(shot.vel))
    };
    let missile = CraftMissile {
        shooter: shot.shooter,
        gun: shot.gun,
        gunner: shot.gunner,
        target,
        part: part.filter(|_| target.is_some()),
        start_ms: shot.start_ms,
    };
    (CraftBody::new(shot.kind, InternId::NONE, body), missile)
}

/// The missiles turn and fly on. Returns what they hit, each with the shot that does
/// the damage and the place of the hit. `meets` finds what is first on a way.
pub(super) fn fly(
    (clock, catalog): (&Clock, &VehicleCatalog),
    mut missiles: Flying<'_, '_>,
    crafts: &Crafts<'_, '_>,
    commands: &mut Commands<'_, '_>,
    meets: impl Fn(&CraftShot, &ShotDef, &Way) -> Option<(f32, Struck)>,
) -> Vec<(CraftShot, Vec3, Struck)> {
    let mut hits = Vec::new();
    if missiles.is_empty() {
        return hits;
    }
    let mut bodies: Vec<(SimId, InternId, RigidState)> = (crafts.iter())
        .map(|(id, craft, ..)| (id.0, craft.class, craft.body))
        .collect();
    bodies.sort_unstable_by_key(|(id, ..)| *id);
    // The craft that a missile follows, at the part that it flies to.
    let find = |id: SimId, part: Option<InternId>| {
        let at = bodies.binary_search_by_key(&id, |(id, ..)| *id).ok()?;
        let (_, class, body) = &bodies[at];
        match part.and_then(|_| catalog.vehicle(*class)) {
            Some(vehicle) => Some(vehicle.aimed_at(body, part)),
            None => Some(*body),
        }
    };
    let mut flying: Vec<_> = missiles.iter_mut().collect();
    flying.sort_unstable_by_key(|(_, id, ..)| id.0);
    let rows = flying
        .iter()
        .map(|(_, id, craft, missile)| (id.0, &**craft, &**missile));
    let mut guided = guided((clock, catalog), rows, find).into_iter();
    for (entity, _, mut craft, mut missile) in flying {
        let guided = guided.next().flatten();
        let age_ms = clock.time_ms.saturating_sub(missile.start_ms);
        let next = catalog.shot(craft.class).and_then(|kind| {
            let guidance = catalog.guidance(kind);
            let steers = guidance.filter(|own| age_ms > u64::from(own.straight_ms));
            if let (Some(guided), Some(guidance)) = (guided, steers) {
                // A target that is gone never comes back.
                missile.target = (missile.target).filter(|target| find(*target, None).is_some());
                match guided {
                    Guided::Toward(way) => {
                        craft.body.vel = guidance.turned(craft.body.vel, way, clock.msec);
                        craft.body.rot = vehicle_api::along(craft.body.vel);
                    }
                    Guided::Lost => missile.target = None,
                }
            } else if let (Some(target), Some(guidance)) = (missile.target, steers) {
                let own = craft.body;
                let vel = find(target, missile.part).and_then(|target| {
                    let to = target.pos.minus(own.pos);
                    guidance.steered(own.vel, (to, target.vel), clock.msec)
                });
                match vel {
                    Some(vel) => {
                        craft.body.vel = vel;
                        craft.body.rot = vehicle_api::along(vel);
                    }
                    None => missile.target = None,
                }
            }
            let RigidState { pos: from, vel, .. } = craft.body;
            let to = from.moved(vel, clock.msec)?;
            let shot = CraftShot {
                kind: kind.id,
                shooter: missile.shooter,
                gun: missile.gun,
                gunner: missile.gunner,
                from,
                vel,
                start_ms: missile.start_ms,
                lag_ms: 0,
                count: 1,
            };
            let way = Way::whole([from, to]);
            if let Some((fraction, struck)) = meets(&shot, kind, &way) {
                let [from, to] = way.metres();
                hits.push((shot, mad(from, fraction, sub(to, from)), struck));
                return None;
            }
            (age_ms < u64::from(kind.record.life_ms)).then_some(to)
        });
        match next {
            Some(to) => craft.body.pos = to,
            None => commands.entity(entity).despawn(),
        }
    }
    hits
}

/// What the functions of mods say about the missiles `flying`, in their order. A missile that the
/// engine steers, or that still flies straight out of its launcher, has no answer. `find` gives
/// the body of a craft, at one of its hardpoints.
fn guided<'a>(
    (clock, catalog): (&Clock, &VehicleCatalog),
    flying: impl Iterator<Item = (SimId, &'a CraftBody, &'a CraftMissile)>,
    find: impl Fn(SimId, Option<InternId>) -> Option<RigidState>,
) -> Vec<Option<Guided>> {
    if !catalog.has_guides() {
        return Vec::new();
    }
    let mut out = Vec::new();
    #[allow(clippy::type_complexity)]
    let mut of_guides: BTreeMap<&str, (&Arc<dyn MissileGuide>, Vec<usize>, Vec<_>)> =
        BTreeMap::new();
    for (nth, (id, craft, missile)) in flying.enumerate() {
        out.push(None);
        let age_ms = clock.time_ms.saturating_sub(missile.start_ms);
        let Some((record, guidance, guide)) = catalog.shot(craft.class).and_then(|kind| {
            let (record, guide) = catalog.guide(kind)?;
            Some((record, catalog.guidance(kind)?, guide))
        }) else {
            continue;
        };
        if age_ms <= u64::from(guidance.straight_ms) {
            continue;
        }
        let own = craft.body;
        let target = missile
            .target
            .and_then(|target| Some((target, find(target, missile.part)?)));
        let (_, places, rows) = of_guides
            .entry(guide.id())
            .or_insert_with(|| (guide, Vec::new(), Vec::new()));
        places.push(nth);
        rows.push(GuidedMissile {
            id,
            record,
            guidance,
            shooter: missile.shooter,
            target: target.map(|(target, _)| target),
            age_ms: u32::try_from(age_ms).unwrap_or(u32::MAX),
            to: target.map_or([0.0; 3], |(_, target)| target.pos.minus(own.pos)),
            vel: own.vel,
            target_vel: target.map_or([0.0; 3], |(_, target)| target.vel),
        });
    }
    for (guide, places, rows) in of_guides.into_values() {
        let mut ways = vec![None; rows.len()];
        guide.guide(clock.time_ms, clock.msec, &rows, &mut ways);
        for (nth, way) in places.into_iter().zip(ways) {
            out[nth] = way;
        }
    }
    out
}

/// A craft that somebody could lock a missile on.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    pub id: SimId,
    pub body: RigidState,
    pub is_foe: bool,
}

/// Who is at a launcher.
pub(super) struct Gunner {
    /// How far behind the host the gunner sees the others, in milliseconds.
    pub lag_ms: u64,
    /// An AI pilot or gunner locks its missiles only on the craft that it attacks.
    pub only: Option<SimId>,
    /// A player also has a target in a seat that has only guns, to aim at a part of it.
    pub is_player: bool,
}

/// What a lock can be on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Aims {
    /// With missiles. An AI pilot or gunner has only one craft to choose from.
    Missiles(Option<SimId>),
    /// With guns, which no jammer and no chaff disturbs.
    Guns,
}

/// The seats of all crafts lock their launchers on what is in front of these.
/// `supply` says which parts of a craft work, `gunner` who is in a seat, and `marks` what the
/// sensors of a craft have found. A player in a seat with guns and without a launcher gets a
/// target in the same way, with the numbers of `guns`.
///
/// A lock holds for as long as the target stays in front of the launcher. Then it
/// gets weaker, `loss` times as fast as it got stronger. Without a target the seat takes an
/// enemy before anybody else, and then the one that is closest to the direction of
/// the launcher. The player can ask for the next one.
///
/// A player on another machine saw the target some time ago. The target counts
/// where it was then.
pub(super) fn lock<'f>(
    (clock, catalog, past): (&Clock, &VehicleCatalog, &CraftHistory),
    (supply, book): (impl Fn(SimId) -> Option<&'f Supply>, &rules::RuleBook),
    mut crafts: Locking<'_, '_>,
    gunner: impl Fn(SimId, &VehicleDef, (usize, &SeatState)) -> Option<Gunner>,
    marks: impl Fn(SimId, Aims) -> Vec<Mark>,
) {
    let loss = book.vehicles.missiles.lock_loss;
    for (id, craft, mut seats, systems) in &mut crafts {
        let (Some(vehicle), Some(supply)) = (catalog.vehicle(craft.class), supply(id.0)) else {
            continue;
        };
        let is_disabled = vehicle.is_disabled(Some(systems));
        let steering = vehicle.steering(&seats);
        for nth in 0..seats.0.len() {
            let seat = seats.0[nth];
            let (own, place) = ((systems, supply), (nth, seat.aim));
            let launcher = catalog.launcher(vehicle, own, place);
            let can_aim = !is_disabled && (launcher.is_some() || seat.occupant.is_some());
            let taken = can_aim.then_some(()).and_then(|()| {
                let gunner = gunner(id.0, vehicle, (nth, &seat))?;
                let sight = match launcher {
                    Some(launcher) => launcher.sight(),
                    None => {
                        let gun = catalog.seat_gun(vehicle, own, place);
                        let gun = gun.filter(|_| gunner.is_player)?;
                        // A launcher that starts to work again has to lock from the start, so
                        // the time in front of the guns must not count for it.
                        let lock_ms = match catalog.has_launcher(vehicle, systems, nth) {
                            true => 0,
                            false => book.vehicles.guns.sight_ms,
                        };
                        Sight {
                            at: gun.at,
                            along: gun.along,
                            deg: book.vehicles.guns.sight_deg,
                            far_m: book.vehicles.guns.sight_m,
                            lock_ms,
                        }
                    }
                };
                let aims = match launcher {
                    Some(_) => Aims::Missiles(gunner.only),
                    None => Aims::Guns,
                };
                let then_ms = clock.time_ms.saturating_sub(gunner.lag_ms);
                // The pilot sees the own ship where it is now.
                let late = |id: SimId| (gunner.lag_ms > 0).then(|| past.craft(id, then_ms));
                let own = match steering == Some(nth) {
                    true => craft.body,
                    false => late(id.0).flatten().unwrap_or(craft.body),
                };
                let seen = |mark: &Mark| {
                    let there = late(mark.id).unwrap_or(Some(mark.body))?;
                    let from = CraftPos::from_metres(own.point(sight.at))?;
                    sight.sees(own.rot, there.pos.minus(from))
                };
                let marks = (marks(id.0, aims).into_iter())
                    .filter_map(|mark| Some((mark, seen(&mark)?)))
                    .collect();
                Some(next_lock(sight.lock_ms, &seat, marks, (clock.msec, loss)))
            });
            let (lock, lock_ms) = taken.unwrap_or((None, 0));
            if (lock, lock_ms) != (seat.lock, seat.lock_ms) {
                if lock != seat.lock {
                    seats.0[nth].part = None;
                }
                (seats.0[nth].lock, seats.0[nth].lock_ms) = (lock, lock_ms);
            }
        }
    }
}

/// The lock of `seat` after a tick. It is complete after `most` milliseconds. `marks` are the
/// crafts in front of the launcher or the gun, each with how far it is from its direction.
fn next_lock(
    most: u16,
    seat: &SeatState,
    mut marks: Vec<(Mark, f32)>,
    (msec, loss): (u32, u16),
) -> (Option<SimId>, u16) {
    let msec = u16::try_from(msec).unwrap_or(u16::MAX);
    let wants_next = seat.fires & triggers::NEXT != 0;
    if seat.fires & triggers::LOCK != 0 {
        // The target that the gunner points at, whoever it is.
        let nearest = (marks.iter())
            .min_by(|(a, aside), (b, other)| aside.total_cmp(other).then(a.id.cmp(&b.id)));
        let id = nearest.map(|(mark, _)| mark.id);
        if id.is_some() && id != seat.lock {
            return (id, 0);
        }
    }
    let is_seen = |id: SimId| marks.iter().any(|(mark, _)| mark.id == id);
    if let Some(id) = seat.lock.filter(|_| !wants_next) {
        if is_seen(id) {
            return (Some(id), seat.lock_ms.saturating_add(msec).min(most));
        }
        let left = seat.lock_ms.saturating_sub(msec.saturating_mul(loss));
        if left > 0 {
            return (Some(id), left);
        }
    }
    marks.sort_by(|(a, aside), (b, other)| {
        (b.is_foe.cmp(&a.is_foe))
            .then(aside.total_cmp(other))
            .then(a.id.cmp(&b.id))
    });
    let after = (marks.iter())
        .position(|(mark, _)| Some(mark.id) == seat.lock)
        .map_or(0, |at| at + 1);
    let next = marks.get(after).or_else(|| marks.first());
    match next.map(|(mark, _)| mark.id) {
        // The only craft in sight stays the target.
        Some(id) if seat.lock == Some(id) => (seat.lock, seat.lock_ms),
        next => (next, 0),
    }
}
