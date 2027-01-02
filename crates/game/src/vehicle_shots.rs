//! Where the shots of vehicles are on the screen.
//!
//! All shots are drawn at the time of the picture of the other vehicles. A shot
//! that a player with a slow connection fired starts as much earlier as that
//! player saw the others late (`sim::craft::CraftShot::lag_ms`). It therefore
//! leaves the own guns in the moment in which the player presses the button, and
//! it hits what it seems to hit.
//!
//! A guided missile is an entity of the sim, and the host says in every snapshot
//! where it is. It is drawn like a shot, at the same moment.
//!
//! The own shots come from the player's own predictions first ([`OwnShots`]). The
//! host's word on them arrives later. Until then such a shot ends at the first
//! thing that it meets on the screen.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::math::DVec3;
use bevy::prelude::*;
use sim::craft::CraftShot;
use sim::{InternId, SimId, Snapshot};

use crate::vehicle_use::DrawnCraft;

/// What names a shot of a vehicle: the vehicle, its gun, and the time at which
/// it fired.
pub type ShotKey = (SimId, u8, u64);

/// A shot of a vehicle at the moment that is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnShot {
    /// The record of the shot.
    pub kind: InternId,
    /// Where it is in the area, in metres.
    pub at: Vec3,
    /// The same place with all its digits. Far from the middle of the area, `at`
    /// steps by millimetres.
    pub exact: DVec3,
    /// Metres per second, along the axes of the area.
    pub vel: Vec3,
    /// How long it has flown.
    pub age_ms: f32,
}

/// Every shot of a vehicle in the area as the play view drew this frame.
#[derive(Resource, Debug, Default)]
pub struct DrawnShots(pub BTreeMap<ShotKey, DrawnShot>);

/// A shot of the vehicle that the player steers.
#[derive(Debug, Clone, Copy)]
struct OwnShot {
    shot: CraftShot,
    /// Where it was drawn last, and at what age in milliseconds.
    last: (DVec3, f64),
    /// It has met something on the screen and is not drawn any more.
    is_over: bool,
}

/// The shots of the vehicle that the player steers, from the moment in which the
/// player's own computer fires them.
#[derive(Debug, Default)]
pub(crate) struct OwnShots(BTreeMap<ShotKey, OwnShot>);

fn key(shot: &CraftShot) -> ShotKey {
    (shot.shooter, shot.gun, shot.start_ms)
}

/// Where `shot` is at the moment `ms`. It is nowhere before it was fired.
fn place(shot: &CraftShot, ms: f64) -> Option<(DVec3, f64)> {
    let age_ms = ms - shot.from_ms() as f64;
    let flown = Vec3::from_array(shot.vel).as_dvec3() * (age_ms / 1_000.0);
    (age_ms >= 0.0).then(|| (DVec3::from_array(shot.from.metres()) + flown, age_ms))
}

fn drawn(shot: &CraftShot, (at, age_ms): (DVec3, f64)) -> DrawnShot {
    DrawnShot {
        kind: shot.kind,
        at: at.as_vec3(),
        exact: at,
        vel: Vec3::from_array(shot.vel),
        age_ms: age_ms as f32,
    }
}

/// The shots that the host has at the moment `ms` of `history`, or that it will
/// have a little later although they are on their way now.
fn known(history: &[Arc<Snapshot>], ms: f64) -> BTreeMap<ShotKey, CraftShot> {
    let next = history.partition_point(|snapshot| (snapshot.time_ms as f64) < ms);
    // A shot that hits something is gone from the snapshot after that.
    let shown = history.get(next.saturating_sub(1)..).unwrap_or(&[]);
    (shown.iter())
        .flat_map(|snapshot| &snapshot.shots)
        .map(|shot| (key(shot), *shot))
        .collect()
}

/// What an own shot can meet on the screen: the level, and the vehicles but the
/// one that it comes from.
pub(crate) struct Scene<'a> {
    pub level: &'a sim::Level,
    pub crafts: &'a BTreeMap<SimId, DrawnCraft>,
}

impl Scene<'_> {
    /// Whether `shot` meets something on its way from `from` to `to`, for which it
    /// takes `seconds`.
    fn stops(&self, shot: &CraftShot, [from, to]: [DVec3; 2], seconds: f64) -> bool {
        let catalog = self.level.vehicles();
        let radius = (catalog.shot(shot.kind)).map_or(0.0, |shot| shot.record.radius_m);
        let meets_craft = (self.crafts.iter())
            .filter(|(id, _)| **id != shot.shooter)
            .any(|(_, craft)| {
                let Some(vehicle) = catalog.vehicle(craft.class) else {
                    return false;
                };
                let into = craft.rot.inverse();
                let was = craft.exact - craft.vel.as_dvec3() * seconds;
                let [start, end] = [from - was, to - craft.exact].map(|way| into * way.as_vec3());
                let near = start.length().min(end.length());
                near <= vehicle.reach + radius + start.distance(end)
                    && (vehicle.struck(start.to_array(), end.to_array(), radius, 0.0)).is_some()
            });
        meets_craft
            || self.level.with_unremembered(None, |world| {
                let [from, to] = [from, to].map(|at| at.as_vec3().to_array());
                let met = world.trace(from, to, &collision::Extents::POINT, sim::SHOT);
                met.fraction < 1.0
            })
    }
}

impl OwnShots {
    /// Takes the new shots of `craft` from the newest of the `own` predictions, and
    /// lets all of them fly on to the moment `ms`. `known` has what the host says,
    /// up to the time `newest_ms`.
    fn fly(
        &mut self,
        (craft, own): (SimId, &[Arc<Snapshot>]),
        (known, newest_ms): (&BTreeMap<ShotKey, CraftShot>, u64),
        ms: f64,
        scene: &Scene<'_>,
    ) -> impl Iterator<Item = (ShotKey, DrawnShot)> {
        let predicted = own.last().map_or(&[][..], |snapshot| &snapshot.shots);
        for shot in predicted.iter().filter(|shot| shot.shooter == craft) {
            let shot_key = key(shot);
            self.0
                .entry(shot_key)
                .and_modify(|own| {
                    if !known.contains_key(&shot_key) {
                        let shift = DVec3::from_array(shot.from.metres())
                            - DVec3::from_array(own.shot.from.metres());
                        own.last.0 += shift;
                        own.shot = *shot;
                    }
                })
                .or_insert(OwnShot {
                    shot: *shot,
                    last: (DVec3::from_array(shot.from.metres()), 0.0),
                    is_over: false,
                });
        }
        let catalog = scene.level.vehicles();
        self.0.retain(|key, own| {
            let host = known.get(key);
            // The host's snapshots go past the shot, and it is not there.
            let is_gone = host.is_none() && newest_ms >= key.2 && ms >= key.2 as f64;
            if let Some(&host) = host {
                let shift = DVec3::from_array(host.from.metres())
                    - DVec3::from_array(own.shot.from.metres());
                own.last.0 += shift;
                own.shot = host;
            }
            let life_ms = catalog.shot(own.shot.kind).map(|kind| kind.record.life_ms);
            let ends = life_ms.map(|life_ms| own.shot.from_ms() + u64::from(life_ms));
            key.0 == craft && !is_gone && ends.is_some_and(|ends| ms < ends as f64)
        });
        for own in self.0.values_mut().filter(|own| !own.is_over) {
            let Some(now) = place(&own.shot, ms) else {
                continue;
            };
            let (last, age_ms) = own.last;
            let seconds = (now.1 - age_ms) / 1_000.0;
            own.is_over = scene.stops(&own.shot, [last, now.0], seconds);
            own.last = now;
        }
        (self.0.iter())
            .filter(move |(_, own)| !own.is_over && own.shot.from_ms() as f64 <= ms)
            .map(|(key, own)| (*key, drawn(&own.shot, own.last)))
    }
}

/// Takes the missiles out of `crafts`, the crafts as they are at the moment `ms` of
/// `history`. They are drawn as shots.
pub(crate) fn missiles(
    (history, ms): (&[Arc<Snapshot>], f64),
    crafts: &mut BTreeMap<SimId, DrawnCraft>,
) -> BTreeMap<ShotKey, DrawnShot> {
    let next = history.partition_point(|snapshot| (snapshot.time_ms as f64) < ms);
    let Some(snapshot) = history.get(next).or(history.last()) else {
        return BTreeMap::new();
    };
    (snapshot.crafts.iter())
        .filter_map(|(id, craft)| {
            let missile = craft.missile?;
            let craft = crafts.remove(id)?;
            let drawn = DrawnShot {
                kind: craft.class,
                at: craft.at,
                exact: craft.exact,
                vel: craft.vel,
                age_ms: (ms - missile.start_ms as f64).max(0.0) as f32,
            };
            Some(((missile.shooter, missile.gun, missile.start_ms), drawn))
        })
        .collect()
}

/// Where the shots of vehicles are at the moment `ms` of `history`. The shots of
/// `steered`, the craft that the player steers, come from the player's own
/// predictions as well.
#[allow(clippy::type_complexity)]
pub(crate) fn drawn_shots(
    (history, ms): (&[Arc<Snapshot>], f64),
    (steered, shots): (Option<(SimId, &[Arc<Snapshot>])>, &mut OwnShots),
    scene: &Scene<'_>,
) -> BTreeMap<ShotKey, DrawnShot> {
    let known = known(history, ms);
    let ours = steered.map(|(craft, _)| craft);
    let mut all: BTreeMap<ShotKey, DrawnShot> = (known.iter())
        .filter(|(key, _)| ours != Some(key.0))
        .filter_map(|(key, shot)| Some((*key, drawn(shot, place(shot, ms)?))))
        .collect();
    let newest_ms = history.last().map_or(0, |snapshot| snapshot.time_ms);
    match steered {
        Some(steered) => all.extend(shots.fly(steered, (&known, newest_ms), ms, scene)),
        None => shots.0.clear(),
    }
    all
}
