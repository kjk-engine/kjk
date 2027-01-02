//! The guns of crafts, their shots and what these do.
//!
//! A seat fires the guns whose hardpoints are in one of its groups
//! (`vehicle_api::SeatDef::guns`). A shot is no entity. It keeps where and when
//! it was fired ([`CraftShot`]), and everybody works out from that where it is.
//! In every tick the way of each shot is tested against the level, the crafts and
//! the characters. What is hit first stops it.
//!
//! A client that runs ahead of the host fires the guns that its own player holds
//! the button for. It has no newer place of the other crafts than the host sent, so
//! it lets every shot fly on until its time is over. The host says what a shot
//! hits, and the view draws a shot no further than what it meets on the screen.
//!
//! A gun whose shot has a guidance record is a launcher. What it fires is an entity
//! that turns on its way (`craft_missiles`), and only the authority fires it.
//!
//! The blaster bolts of characters fly in `Stage::CombatBolts`. [`small_arms`] looks which of
//! them hit a vehicle.

use bevy_ecs::prelude::{Commands, Entity, Query, QueryState, Res, ResMut, With, World};
use bevy_ecs::system::{ParamSet, SystemParam};
use sim_core::campaign::HelperRule;
use sim_core::math::{Vec3, fmin, mad, scale, sub};
use sim_core::{CraftPos, InternId, SimId, SimRng};
use sim_world::craft::{
    Attached, CraftBody, CraftHit, CraftHitLog, CraftHits, CraftMissile, CraftShot, CraftShots,
    CraftSystems, MAX_MISSILES, MAX_SHOTS, SeatState, Seats, triggers,
};
use sim_world::craft_history::CraftHistory;
use sim_world::{Bolt, Clock, History, Hit, Hits, Id, NextId};
use vehicle_api::{Blow, MOST_SPREAD, SeatDef, ShotDef, VehicleDef, strayed};

use super::craft_detail::SimpleCrafts;
use super::craft_harm;
use super::craft_minds::SMALL_ARMS;
use super::craft_missiles::{self, Flying, launched};
use super::craft_news::CraftNews;
use super::craft_ramming::{Street, run_over};
use super::craft_range::{self, ActorParts, Crafts, Holders, Range, Struck, Way};
use super::craft_sky;
use super::craft_systems;
use super::mod_factions::CraftAttacks;
use super::scripts::Scripts;
use super::{Avatar, Inputs, Object, PlayerSheet, RuleBookRes, Static, StepReason, door_states};
use crate::combat::damage::Source;
use crate::input::Seat;
use crate::world::objects::Battering;

/// What the shots of a cell can meet, and where it is noted.
#[derive(SystemParam)]
pub(super) struct Met<'w, 's> {
    past: Res<'w, CraftHistory>,
    poses: Res<'w, History>,
    hits: ResMut<'w, Hits>,
    battering: ResMut<'w, Battering>,
    craft_hits: ResMut<'w, CraftHits>,
    objects: Query<'w, 's, &'static Object>,
    crafts: Crafts<'w, 's>,
    simple: Res<'w, SimpleCrafts>,
    actors: Query<'w, 's, ActorParts>,
    missiles: Flying<'w, 's>,
    /// The blaster bolts of characters.
    bolts: Query<'w, 's, (Entity, &'static Bolt)>,
    riders: Query<'w, 's, (&'static Id, &'static Attached)>,
    commands: Commands<'w, 's>,
}

/// How many shots and how many missiles can still be fired.
#[derive(Clone, Copy)]
struct Room {
    shots: usize,
    missiles: usize,
}

/// What the guns of a cell fired in a tick.
#[derive(Default)]
struct Fired {
    shots: Vec<CraftShot>,
    missiles: Vec<(CraftBody, CraftMissile)>,
}

/// The guns of a cell, and who is at them.
#[derive(SystemParam)]
pub(super) struct Guns<'w, 's> {
    inputs: Res<'w, Inputs>,
    scripts: Res<'w, Scripts>,
    past: Res<'w, CraftHistory>,
    simple: Res<'w, SimpleCrafts>,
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
    people: Query<'w, 's, Gunner, With<Attached>>,
}

/// What a shot needs of the one who sits at the gun.
type Gunner = (
    &'static Id,
    Option<&'static Avatar>,
    Option<&'static PlayerSheet>,
    Option<&'static Object>,
);

/// `Stage::CombatVehicleWeapons`: vehicles run people over, the guns fire, and the shots
/// that were there before fly on.
pub(super) fn vehicle_weapons(
    (clock, level, rulebook): (Res<Clock>, Res<Static>, Res<RuleBookRes>),
    (mut shots, mut ids): (ResMut<CraftShots>, ResMut<NextId>),
    mut both: ParamSet<(Met<'_, '_>, Guns<'_, '_>, Street<'_, '_>)>,
) {
    if clock.msec == 0 {
        return;
    }
    run_over((&clock, &level, &rulebook), both.p2());
    let flying = both.p0().missiles.iter().len();
    let room = Room {
        shots: MAX_SHOTS.saturating_sub(shots.0.len()),
        missiles: MAX_MISSILES.saturating_sub(flying),
    };
    let fired = fire((&clock, &level, &rulebook), room, both.p1());
    let (mut fired, missiles) = (fired.shots, fired.missiles);
    if clock.reason == StepReason::Predict {
        let catalog = level.0.vehicles();
        (shots.0).retain(|shot| {
            let kind = catalog.shot(shot.kind);
            kind.is_some_and(|kind| clock.time_ms < ends_ms(shot, kind))
        });
        shots.0.append(&mut fired);
        return;
    }
    if shots.0.is_empty() && flying == 0 && fired.iter().all(|shot| shot.lag_ms == 0) {
        shots.0.append(&mut fired);
    } else {
        let all = (&*clock, &*level, &*rulebook);
        fly(all, (&mut shots, fired), both.p0());
    }
    small_arms((&clock, &level, &rulebook), both.p0());
    // A missile leaves its launcher at the end of the tick.
    let mut met = both.p0();
    for missile in missiles {
        if let Some(id) = ids.take() {
            met.commands.spawn((Id(id), missile.0, missile.1));
        }
    }
}

/// What the blaster bolts of characters do to vehicles. Everything else that a bolt can meet in
/// this tick stopped it before (`Stage::CombatBolts`). How much a bolt does is in the record
/// [`SMALL_ARMS`], so a hand weapon cannot damage the hull of a warship.
fn small_arms((clock, level, rulebook): (&Clock, &Static, &RuleBookRes), met: Met<'_, '_>) {
    let Met {
        mut craft_hits,
        crafts,
        simple,
        actors,
        bolts,
        riders,
        mut commands,
        ..
    } = met;
    if bolts.is_empty() || crafts.is_empty() {
        return;
    }
    let catalog = &**level.0.vehicles();
    let kind = InternId::of(SMALL_ARMS);
    if catalog.shot(kind).is_none() {
        return;
    }
    let holders = Holders::of(&crafts);
    let sides = craft_range::sides(level.0.friendly_fire(), &actors);
    let range = Range::now((catalog, &simple), (&crafts, &actors), &holders, clock.msec);
    let depth = rulebook.0.vehicles.guns.part_depth_m;
    let mut flying: Vec<_> = (bolts.iter())
        .map(|(entity, bolt)| (entity, &bolt.0))
        .collect();
    flying.sort_unstable_by_key(|(_, bolt)| (bolt.owner, bolt.from_ms));
    for (entity, bolt) in flying {
        // A grenade lies on the ground, and a bolt of a scene hits whom the scene says.
        if bolt.scripted || bolt.lob.is_some() || bolt.held.is_some() {
            continue;
        }
        let place = |at_ms: u64| {
            let at = scale(bolt.at(at_ms), collision::UNIT);
            CraftPos::from_metres(at.map(f64::from))
        };
        let tick = [clock.time_ms - u64::from(clock.msec), clock.time_ms];
        let [Some(from), Some(to)] = tick.map(place) else {
            continue;
        };
        // Who shoots from the open seat of a vehicle does not hit it.
        let on = riders.iter().find(|(id, _)| id.0 == bolt.owner);
        let own = on.map_or(bolt.owner, |(_, on)| holders.root(on.parent));
        let way = Way::whole([from, to]);
        let radius = bolt.half_size * collision::UNIT;
        let met = range.craft_met((bolt.owner, own, radius), &way, None, (&sides, depth));
        let Some((_, craft, Blow { at, part })) = met else {
            continue;
        };
        craft_hits.0.push(CraftHit {
            craft,
            at,
            part,
            shot: CraftShot {
                kind,
                shooter: bolt.owner,
                gun: u8::MAX,
                gunner: Some(bolt.owner),
                from,
                vel: scale(bolt.velocity, collision::UNIT),
                start_ms: tick[0],
                lag_ms: 0,
                count: 1,
            },
        });
        commands.entity(entity).despawn();
    }
}

/// How far into the past the host looks for a player, in milliseconds. A client
/// does not know how much the host remembers, and it matters only when a cell is
/// new.
pub(super) fn most_lag(clock: &Clock, rulebook: &RuleBookRes, past: &CraftHistory) -> u64 {
    let known_ms = match past.oldest_ms() {
        _ if clock.reason == StepReason::Predict => u64::MAX,
        Some(oldest) => clock.time_ms.saturating_sub(oldest),
        None => 0,
    };
    (rulebook.0.sabers.lag.rewind_ms)
        .min(known_ms)
        .min(clock.time_ms)
}

/// The time at which `shot` is gone when it hits nothing.
fn ends_ms(shot: &CraftShot, kind: &ShotDef) -> u64 {
    shot.from_ms() + u64::from(kind.record.life_ms)
}

/// A character that holds the button of a group of guns. An AI pilot fires from a
/// seat with nobody in it.
#[derive(Debug, Clone, Copy)]
struct Trigger {
    group: u8,
    /// The place of the seat in the vehicle's list.
    seat: usize,
    gunner: Option<SimId>,
}

/// Every gun whose seat holds its button fires when it is ready. There is `room` for
/// so many shots and missiles. The guns that have none stay ready.
///
/// A player on another machine saw the others some time ago. A shot of that player
/// starts as long ago ([`CraftShot::lag_ms`]). The pilot sees the own ship where it
/// is now, so the shot starts there. A gunner who does not steer sees the own ship
/// late too, and the shot starts where it was then. A missile always starts where
/// the ship is now, because it finds its way to the target by itself.
fn fire(
    (clock, level, rulebook): (&Clock, &Static, &RuleBookRes),
    room: Room,
    guns: Guns<'_, '_>,
) -> Fired {
    let Guns {
        inputs,
        scripts,
        past,
        simple,
        mut crafts,
        people,
    } = guns;
    let catalog = &**level.0.vehicles();
    let rules = &rulebook.0.vehicles.guns;
    let part_rules = craft_systems::part_rules(&rulebook.0);
    let predicts = clock.reason == StepReason::Predict;
    // Who of the seated characters has a player, by rising number.
    let players: Vec<(SimId, Seat)> = {
        let lent = super::lent(&scripts.state.party);
        let mut players: Vec<_> = (people.iter())
            .filter_map(|(id, avatar, ..)| {
                let seat = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent)?;
                Some((id.0, seat))
            })
            .collect();
        players.sort_unstable_by_key(|(id, _)| *id);
        players
    };
    let player = |gunner: Option<SimId>| {
        let gunner = gunner?;
        let at = players.binary_search_by_key(&gunner, |(id, _)| *id).ok()?;
        Some(players[at].1)
    };
    // How much of the spread of the guns stays with whom fires them. The skills of a companion and
    // of a crew member without a body make it smaller.
    let steady = |seat: &SeatDef, state: &SeatState| {
        let points = match state.occupant {
            None => i32::from(seat.crew(state).unwrap_or(0)),
            Some(who) if player(Some(who)).is_some() => 0,
            Some(who) => (people.iter().find(|(id, ..)| id.0 == who))
                .map_or(0, |(.., sheet, object)| {
                    craft_sky::hand(&super::sheet_of(sheet, object), &rulebook.0)
                }),
        };
        1.0 - craft_sky::steadier(points, &rulebook.0)
    };
    let is_ours = |gunner: Option<SimId>| {
        !predicts || player(gunner).is_some_and(|seat| inputs.0.get(seat).is_some())
    };
    let most_ms = most_lag(clock, rulebook, &past);
    let lag_ms = |gunner: Option<SimId>| {
        let seen = player(gunner).map_or(0, |seat| inputs.0.view_lag(seat));
        u64::from(seen).min(most_ms) as u16
    };
    let mut fired = Fired::default();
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
        let steering = vehicle.steering(seats);
        let held = triggers_held(vehicle, seats, is_ours);
        let supply = catalog.supply(systems, &part_rules);
        let slower = craft_systems::slower_guns(&supply, &part_rules);
        let volley = match simple.has(id.0) {
            true => u8::try_from(rulebook.0.vehicles.detail.volley).unwrap_or(1),
            false => 1,
        };
        for nth in 0..systems.parts.len() {
            let part = systems.parts[nth];
            let Some(gun) = catalog.gun(part.part) else {
                continue;
            };
            let Some(hardpoint) = (vehicle.hardpoints.iter()).find(|h| h.id == part.hardpoint)
            else {
                continue;
            };
            let trigger = (held.iter())
                .find(|trigger| trigger.group == hardpoint.record.group)
                .filter(|_| supply.works(nth) && !is_disabled);
            // Where the gun points, along the axes of the craft. A turret does not fire
            // while its seat aims outside of its arc.
            let along = trigger.and_then(|trigger| match vehicle.turns(trigger.seat) {
                true => {
                    let aim = vehicle_api::aimed(seats.0[trigger.seat].aim);
                    let (along, is_in_arc) = hardpoint.turned_to(aim);
                    is_in_arc.then_some(along)
                }
                false => Some(hardpoint.along()),
            });
            let msec = u16::try_from(clock.msec).unwrap_or(u16::MAX);
            // A gun that is ready in the middle of the tick keeps the rest of
            // the tick for the next shot, so it fires as fast with long ticks as
            // with short ones.
            let is_ready = part.wait_ms < msec;
            let spare = msec.saturating_sub(part.wait_ms);
            let mut wait_ms = part.wait_ms.saturating_sub(msec);
            let guidance = catalog.guidance(gun.shot);
            let has_room = match guidance {
                Some(_) => fired.missiles.len() < room.missiles,
                None => fired.shots.len() < room.shots,
            };
            if let Some((trigger, along)) = trigger.zip(along).filter(|_| is_ready && has_room) {
                let lag_ms = match guidance {
                    Some(_) => 0,
                    None => lag_ms(trigger.gunner),
                };
                let count = if guidance.is_some() { 1 } else { volley };
                let body = match steering == Some(trigger.seat) {
                    true => craft.body,
                    false => (past.craft(id.0, clock.time_ms - u64::from(lag_ms)))
                        .filter(|_| lag_ms > 0)
                        .unwrap_or(craft.body),
                };
                let at = hardpoint.muzzle(along);
                let along = match gun.spread_deg > 0.0 && guidance.is_none() {
                    // The host and the player's own computer throw the same dice.
                    true => {
                        let gun_id = part.instance.0 ^ u64::from(id.0.0).rotate_left(32);
                        let mut dice = SimRng::new(gun_id, clock.time_ms);
                        let (seat, state) = (&vehicle.seats[trigger.seat], &seats.0[trigger.seat]);
                        let times = catalog.spread(systems, &supply, &part_rules);
                        let most = fmin(gun.spread_deg * times * steady(seat, state), MOST_SPREAD);
                        strayed(along, most, &mut dice)
                    }
                    false => along,
                };
                let along = body.rot.turn_f32(along);
                let speed = gun.shot.record.speed_m_s;
                if let Some(from) = CraftPos::from_metres(body.point(at)) {
                    let shot = CraftShot {
                        kind: gun.shot.id,
                        shooter: id.0,
                        gun: nth as u8,
                        gunner: trigger.gunner,
                        from,
                        vel: mad(body.velocity_at(at), speed, along),
                        start_ms: clock.time_ms,
                        lag_ms,
                        count,
                    };
                    match guidance {
                        // A client leaves the missiles to the host.
                        Some(_) if predicts => {}
                        Some(guidance) => {
                            let seat = &seats.0[trigger.seat];
                            let target = seat.lock.filter(|_| seat.lock_ms >= guidance.lock_ms);
                            let part = aims_at(vehicle, seats, trigger.seat);
                            fired.missiles.push(launched(&shot, target, part));
                        }
                        None => fired.shots.push(shot),
                    }
                }
                let worn = worn(part.integrity, rules.worn_at, rules.worn_delay);
                let interval = f32::from(gun.interval_ms) * worn * slower;
                let interval = (interval * f32::from(count)) as u16;
                wait_ms = interval.saturating_sub(spare).max(1);
            }
            if wait_ms != part.wait_ms {
                systems.parts[nth].wait_ms = wait_ms;
            }
        }
    }
    fired
}

/// The hardpoint that the seat `nth` aims at on the craft that its missiles are locked on. An AI
/// gunner aims at what the seat that steers aims at, while both have the same target.
fn aims_at(vehicle: &VehicleDef, seats: &Seats, nth: usize) -> Option<InternId> {
    let seat = &seats.0[nth];
    if seat.prey.is_none() {
        return seat.part;
    }
    let pilot = &seats.0[vehicle.steering(seats)?];
    pilot.part.filter(|_| pilot.lock == seat.lock)
}

/// The groups of guns whose button is held now by somebody whose guns `is_ours`
/// lets fire. When two seats fire the same group, the first seat has the guns.
fn triggers_held(
    vehicle: &VehicleDef,
    seats: &Seats,
    is_ours: impl Fn(Option<SimId>) -> bool,
) -> Vec<Trigger> {
    let mut held: Vec<Trigger> = Vec::new();
    for (seat, (def, state)) in vehicle.seats.iter().zip(&seats.0).enumerate() {
        let gunner = state.occupant;
        if state.fires == 0 || !is_ours(gunner) {
            continue;
        }
        for (nth, group) in def.guns().take(triggers::GROUPS).enumerate() {
            let is_held = state.fires & 1 << nth != 0;
            if is_held && !held.iter().any(|trigger| trigger.group == group) {
                held.push(Trigger {
                    group,
                    seat,
                    gunner,
                });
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

/// The shots fly on, and what they meet first stops them. A shot of a player who
/// saw the others `lag_ms` ago flies first through the ticks since then, past
/// everybody as they were in each of those ticks.
fn fly(
    (clock, level, rulebook): (&Clock, &Static, &RuleBookRes),
    (shots, fired): (&mut CraftShots, Vec<CraftShot>),
    met: Met<'_, '_>,
) {
    let Met {
        past,
        poses,
        mut hits,
        mut battering,
        mut craft_hits,
        objects,
        crafts,
        simple,
        actors,
        missiles,
        mut commands,
        bolts: _,
        riders: _,
    } = met;
    let catalog = &**level.0.vehicles();
    let holders = Holders::of(&crafts);
    let sides = craft_range::sides(level.0.friendly_fire(), &actors);
    let range = Range::now((catalog, &simple), (&crafts, &actors), &holders, clock.msec);
    let depth = rulebook.0.vehicles.guns.part_depth_m;
    let states = door_states(&level.0, &objects);
    let now = clock.time_ms;
    let tick = [now - u64::from(clock.msec), now];
    // The ticks that the shots of players with a slow connection fly through.
    let oldest = (fired.iter().map(CraftShot::from_ms)).fold(now, u64::min);
    let earlier: Vec<([u64; 2], Range<'_>)> = (past.since(oldest))
        .map(|ends| (ends.map(|moment| moment.time_ms), range.then(ends, &poses)))
        .collect();

    let mut found: Vec<(CraftShot, Vec3, Struck)> = Vec::new();
    level.0.with_for_crafts(states.as_deref(), |world| {
        // Whether the shot still flies after the tick.
        let mut goes_on = |shot: &CraftShot, tick: [u64; 2], range: &Range<'_>| {
            let Some(kind) = catalog.shot(shot.kind) else {
                return false;
            };
            let ends_ms = ends_ms(shot, kind);
            let Some(way) = Way::of(shot, tick, ends_ms) else {
                return false;
            };
            let own = holders.root(shot.shooter);
            let met = range.first_met(world, (shot, kind), &way, own, (&sides, depth));
            let Some((fraction, struck)) = met else {
                return tick[1] < ends_ms;
            };
            let [from, to] = way.metres();
            found.push((*shot, mad(from, fraction, sub(to, from)), struck));
            false
        };
        (shots.0).retain(|shot| goes_on(shot, tick, &range));
        for shot in fired {
            let is_late = shot.lag_ms > 0;
            let flies = (earlier.iter())
                .filter(|([_, end_ms], _)| *end_ms > shot.from_ms())
                .all(|(tick, range)| goes_on(&shot, *tick, range));
            if flies && (!is_late || goes_on(&shot, tick, &range)) {
                shots.0.push(shot);
            }
        }
        let meets = |shot: &CraftShot, kind: &ShotDef, way: &Way| {
            let own = holders.root(shot.shooter);
            range.first_met(world, (shot, kind), way, own, (&sides, depth))
        };
        let hits = craft_missiles::fly((clock, catalog), missiles, &crafts, &mut commands, meets);
        found.extend(hits);
    });
    for (shot, point, struck) in found {
        let Some(kind) = catalog.shot(shot.kind) else {
            continue;
        };
        let damage_type = catalog.damage_type(kind);
        let share = damage_type.map_or(1_000, |kind| kind.crew_thousandths);
        let source = Source::Script {
            damage: part_of(kind.record.damage, share).saturating_mul(u16::from(shot.count)),
            damage_type: damage_type.and_then(|kind| kind.row),
            cast: false,
            shot: None,
            staged: false,
        };
        let attacker = shot.gunner.unwrap_or(shot.shooter);
        match struck {
            Struck::Level(entity) => battering.shot(entity, attacker, source),
            Struck::Craft(craft, Blow { at, part }) => craft_hits.0.push(CraftHit {
                craft,
                at,
                part,
                shot,
            }),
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

/// `thousandths` of `points`.
fn part_of(points: u16, thousandths: u16) -> u16 {
    let part = u32::from(points) * u32::from(thousandths) / 1_000;
    u16::try_from(part).unwrap_or(u16::MAX)
}

/// `Stage::HitVehicles`: the shields, the hulls and the parts that were hit lose
/// points. Only the authority does this.
pub(super) fn vehicle_hits(
    world: &mut World,
    crafts: &mut QueryState<(Entity, &Id, &CraftBody, &mut CraftSystems)>,
) {
    let hits = std::mem::take(&mut world.resource_mut::<CraftHits>().0);
    if let Some(mut log) = world.get_resource_mut::<CraftHitLog>() {
        log.0.clone_from(&hits);
    }
    if hits.is_empty() || world.resource::<Clock>().reason == StepReason::Predict {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let rules = craft_systems::part_rules(&world.resource::<RuleBookRes>().0);
    let mut placed: Vec<(SimId, Entity)> = (crafts.iter(world))
        .map(|(entity, id, ..)| (id.0, entity))
        .collect();
    placed.sort_unstable_by_key(|(id, _)| *id);
    let mut hooks = craft_harm::Asked::default();
    let session = world.resource::<crate::hooks::Hooks>().session;
    let marks_attacks = session.attack_mark_ms.is_some() || session.helpers == HelperRule::Joins;
    for hit in hits {
        // Nobody can hurt anybody in a safe zone.
        let changed = &world.resource::<sim_world::FactionReputation>().0;
        if changed.protects(hit.shot.shooter.0, hit.craft.0) {
            continue;
        }
        let Ok(at) = placed.binary_search_by_key(&hit.craft, |(id, _)| *id) else {
            continue;
        };
        let entity = placed[at].1;
        let Ok((_, _, body, before)) = crafts.get(world, entity) else {
            continue;
        };
        let (Some(vehicle), Some(kind)) =
            (catalog.vehicle(body.class), catalog.shot(hit.shot.kind))
        else {
            continue;
        };
        let (before, mut after) = (before.clone(), before.clone());
        let blow = Blow {
            at: hit.at,
            part: hit.part,
        };
        let mut overkill = 0_i32;
        for _ in 0..hit.shot.count {
            let over = catalog.strike(vehicle, &mut after, kind, &blow, &rules);
            overkill = overkill.saturating_add(over);
        }
        let mut harm = craft_harm::of(&hit, (vehicle, kind), &before, &after);
        if hooks.concern(world, hit.craft) {
            let changed = hooks.ask(world, harm);
            if changed != harm {
                craft_harm::put(&mut after, &before, (&hit, vehicle), &changed);
                overkill = 0;
                harm = changed;
            }
        }
        let fells = !vehicle.is_disabled(Some(&before)) && vehicle.is_disabled(Some(&after));
        if fells {
            after.felled_by = Some(hit.shot.shooter);
        }
        if let Ok((.., mut systems)) = crafts.get_mut(world, entity) {
            *systems = after;
        }
        if marks_attacks && !harm.is_cancelled() {
            let attacks = &mut world.resource_mut::<CraftAttacks>().0;
            attacks.push((hit.shot.shooter, hit.craft));
            attacks.extend(hit.shot.gunner.map(|gunner| (gunner, hit.craft)));
        }
        let mut news = world.resource_mut::<CraftNews>();
        // Nobody has to hear of a hit that did nothing.
        if news.is_heard() && !(harm.is_cancelled() && overkill == 0) {
            news.note(&hit, &harm, (overkill, fells), vehicle, rules.worn_at);
        }
    }
}
