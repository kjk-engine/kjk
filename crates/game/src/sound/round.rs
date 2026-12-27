//! The way a sound takes round a wall. A wall hides a sound (`walls`), but an
//! open doorway beside that wall still leads it to the listener. It is then
//! heard from the doorway, as far off as its way is long, and duller the more
//! that way turns.
//!
//! The way is looked for over the floor where characters can walk
//! (`collision::nav::NavMesh::ways`), past placeables and through every door
//! that is not shut. A gap that nobody can walk through, such as a balcony,
//! is known to the straight lines only.

use std::cell::OnceCell;
use std::collections::BTreeSet;

use audio::{Emitter, Falloff, Listener, Way};
use bevy::math::Vec3;
use collision::nav::{NavMesh, NavProfile, Ways};
use collision::{CollisionWorld, Contents, Extents};

/// The longest way looked for (metres).
const MOST_M: f32 = 60.0;
/// How far below the ear and below a sound its floor is looked for, how far
/// above, and how far beside where there is none under it (metres).
const UNDER_EAR_M: f32 = 4.0;
const UNDER_SOUND_M: f32 = 8.0;
const OVER_M: f32 = 0.5;
const BESIDE_M: f32 = 2.0;
/// A sound off the floor is on the way when it is seen from this high over
/// its floor (metres), or from the way's last corner.
const HEAD_M: f32 = 1.5;
/// Nearer to the listener than this (metres), a corner is passed: it is the
/// next one that the sound is heard from.
const PASSED_M: f32 = 0.5;
/// Two corners nearer to each other than this (metres) are one.
const ONE_M: f32 = 0.05;
/// How much of what a wall does to a sound is left after a way round it: the
/// least, and all of it once the way has turned by so much (degrees).
const LEAST: f32 = 0.25;
const TURNS: f32 = 270.0;
/// How much louder one of two ways to be heard has to be than the one the
/// sound has now, so that they do not take turns.
const KEEPS: f32 = 1.1;

/// The floor that a sound's way is looked for on.
#[derive(Clone, Copy)]
pub struct Floor<'a> {
    pub mesh: &'a NavMesh,
    /// The doors that are shut, by their number in the level.
    pub shut: &'a BTreeSet<u32>,
}

/// The ways from one ear over a floor. They are looked for when the first
/// hidden sound needs them.
pub struct Rounds<'a> {
    floor: Floor<'a>,
    ear: Vec3,
    /// How high the ear is over its floor, and the ways from there.
    ways: OnceCell<Option<(f32, Ways)>>,
}

/// A sound's way round.
#[derive(Debug, Clone, PartialEq)]
pub struct Round {
    /// The corners it turns at, from the listener on (metres, as high over
    /// the floor as the ear is), and the sound itself.
    pub points: Vec<Vec3>,
    /// How much it turns in all (degrees).
    pub turns: f32,
}

/// The floor under `at`, or beside it.
fn foot(mesh: &NavMesh, at: Vec3, under: f32) -> Option<Vec3> {
    let (point, over) = (at.to_array(), NavProfile::Walkmesh);
    (mesh.height_profile(point, under, OVER_M, over))
        .map(|z| at.with_z(z))
        .or_else(|| {
            let beside = mesh.nearest_point_profile(point, (under, OVER_M), BESIDE_M, None, over);
            beside.map(Vec3::from_array)
        })
}

impl<'a> Rounds<'a> {
    pub fn new(floor: Floor<'a>, ear: [f32; 3]) -> Rounds<'a> {
        Rounds {
            floor,
            ear: Vec3::from_array(ear),
            ways: OnceCell::new(),
        }
    }

    /// The doors that are shut.
    pub fn shut(&self) -> &BTreeSet<u32> {
        self.floor.shut
    }

    fn ways(&self) -> Option<&(f32, Ways)> {
        let found = self.ways.get_or_init(|| {
            let Floor { mesh, shut } = self.floor;
            let foot = foot(mesh, self.ear, UNDER_EAR_M)?;
            let ways = mesh.ways(foot.to_array(), MOST_M, &|entity| !shut.contains(&entity))?;
            Some((self.ear.z - foot.z, ways))
        });
        found.as_ref()
    }

    /// The way to a sound at `at` (metres), if one leads there.
    pub fn to(&self, world: &dyn CollisionWorld, at: [f32; 3]) -> Option<Round> {
        let (high, ways) = self.ways()?;
        let at = Vec3::from_array(at);
        let foot = foot(self.floor.mesh, at, UNDER_SOUND_M)?;
        let corners = self.floor.mesh.way(ways, foot.to_array())?;
        let mut points = Vec::with_capacity(corners.len());
        for corner in &corners[..corners.len().saturating_sub(1)] {
            let corner = Vec3::from_array(*corner) + Vec3::Z * *high;
            if points
                .last()
                .is_none_or(|last: &Vec3| last.distance(corner) > ONE_M)
            {
                points.push(corner);
            }
        }
        // The rest of the way is off the floor.
        let seen = |from: Vec3| {
            let line = world.trace(
                from.to_array(),
                at.to_array(),
                &Extents::POINT,
                Contents::SOLID,
            );
            at.distance(Vec3::from_array(line.end)) <= super::walls::SKIN_M
        };
        let last = points.last().copied().unwrap_or(self.ear);
        if !seen(foot + Vec3::Z * HEAD_M) && !seen(last) {
            return None;
        }
        points.push(at);
        let mut turns = 0.0;
        let mut before: Option<Vec3> = None;
        let mut from = self.ear;
        for point in &points {
            let along = (*point - from).with_z(0.0);
            if along.length() > ONE_M {
                turns += before.map_or(0.0, |before| before.angle_between(along).to_degrees());
                before = Some(along);
            }
            from = *point;
        }
        Some(Round { points, turns })
    }
}

impl Round {
    /// From which way an ear at `ear` (metres) hears it, 1 long, and how long
    /// its whole way is from there (metres).
    pub fn heard_from(&self, ear: Vec3) -> (Vec3, f32) {
        let ahead = (self.points.iter())
            .position(|point| (*point - ear).with_z(0.0).length() > PASSED_M)
            .unwrap_or(self.points.len() - 1);
        let next = self.points[ahead];
        let rest = self.points[ahead..].windows(2);
        let rest: f32 = rest.map(|leg| leg[0].distance(leg[1])).sum();
        ((next - ear).normalize_or_zero(), ear.distance(next) + rest)
    }

    /// How much of what a wall does to a sound is left of it on this way.
    pub fn dulls(&self) -> f32 {
        LEAST + (1.0 - LEAST) * (self.turns / TURNS).min(1.0)
    }
}

/// How a sound is heard past a wall.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reached {
    pub way: Way,
    /// From which way (1 long) and as how far off (metres) it is heard, if
    /// not from where it is: it comes round.
    pub round: Option<(Vec3, f32)>,
}

/// How an ear at `ear` hears a sound at `at` (metres) that falls off by
/// `falloff`, of which `hidden` is behind a wall: through that wall, or
/// `round` it, whichever is louder. `came_round` is whether it came round
/// until now.
pub fn reached(
    ear: Vec3,
    (at, falloff): (Vec3, Falloff),
    hidden: f32,
    (round, came_round): (Option<&Round>, bool),
) -> Reached {
    let volume = |away: f32| {
        let emitter = Emitter {
            at: Vec3::X * away / collision::UNIT,
            entity: None,
            falloff,
        };
        audio::spatial::volume(&Listener::default(), &emitter)
    };
    let away = ear.distance(at);
    let through = Way {
        volume: volume(away),
        wall: hidden,
    };
    let straight = Reached {
        way: through,
        round: None,
    };
    let Some(round) = round.filter(|_| hidden > 0.0) else {
        return straight;
    };
    // A sound half hidden is half way between the two.
    let (from, long) = round.heard_from(ear);
    let far = away + (long - away) * hidden;
    let way = Way {
        volume: volume(far),
        wall: hidden * round.dulls(),
    };
    let keeps = if came_round { KEEPS } else { 1.0 / KEEPS };
    if way.loud() * keeps < through.loud() {
        return straight;
    }
    let direct = (at - ear).normalize_or_zero();
    let from = (direct + (from - direct) * hidden).normalize_or(direct);
    Reached {
        way,
        round: Some((from, far)),
    }
}
