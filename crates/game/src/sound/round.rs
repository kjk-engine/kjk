//! The route a sound takes round a wall. A wall hides a sound (`walls`), but an
//! open doorway beside that wall still leads it to the listener. Both are heard
//! together: what comes through the wall, and what comes by the route, which is
//! quieter the longer it is and duller the more it turns.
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
pub(super) const TURNS: f32 = 270.0;
/// A sound whose own floor no route leads to, such as one over a stage, is
/// reached by the floor within this distance of it (metres). Of the spots there,
/// the best this many are looked at.
const NEAR_M: f32 = 10.0;
const MOST_SPOTS: usize = 24;
/// The steps in which `far_as` halves the distances left.
const HALVINGS: usize = 16;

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

    /// The floor they are looked for on.
    pub fn mesh(&self) -> &NavMesh {
        self.floor.mesh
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

    /// The corners of the way to `foot`, a place on the floor, as high over the
    /// floor as the ear is.
    fn corners(&self, foot: Vec3) -> Option<Vec<Vec3>> {
        let (high, ways) = self.ways()?;
        let corners = self.floor.mesh.way(ways, foot.to_array())?;
        let mut points = Vec::with_capacity(corners.len() + 1);
        for corner in &corners[..corners.len().saturating_sub(1)] {
            let corner = Vec3::from_array(*corner) + Vec3::Z * *high;
            if points
                .last()
                .is_none_or(|last: &Vec3| last.distance(corner) > ONE_M)
            {
                points.push(corner);
            }
        }
        Some(points)
    }

    /// The corners of the shortest way to a spot near `at` from which `at` is
    /// `seen`, with that spot itself last if the corner before it does not see
    /// `at`.
    fn beside(&self, at: Vec3, seen: &dyn Fn(Vec3) -> bool) -> Option<Vec<Vec3>> {
        let (high, ways) = self.ways()?;
        let spots = (self.floor.mesh).reached_near(ways, at.to_array(), NEAR_M);
        let mut spots: Vec<(f32, Vec3)> = (spots.into_iter())
            .map(|(long, spot)| {
                let spot = Vec3::from_array(spot);
                (long + at.distance(spot + Vec3::Z * HEAD_M), spot)
            })
            .collect();
        spots.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (_, spot) = (spots.into_iter().take(MOST_SPOTS))
            .find(|(_, spot)| seen(*spot + Vec3::Z * HEAD_M))?;
        let mut points = self.corners(spot)?;
        if !seen(points.last().copied().unwrap_or(self.ear)) {
            points.push(spot + Vec3::Z * *high);
        }
        Some(points)
    }

    /// The way to a sound at `at` (metres), if one leads there.
    pub fn to(&self, world: &dyn CollisionWorld, at: [f32; 3]) -> Option<Round> {
        self.ways()?;
        let at = Vec3::from_array(at);
        let seen = |from: Vec3| {
            let line = world.trace(
                from.to_array(),
                at.to_array(),
                &Extents::POINT,
                Contents::SOLID,
            );
            at.distance(Vec3::from_array(line.end)) <= super::walls::SKIN_M
        };
        // The rest of the way is off the floor.
        let under = foot(self.floor.mesh, at, UNDER_SOUND_M).and_then(|foot| {
            let points = self.corners(foot)?;
            let last = points.last().copied().unwrap_or(self.ear);
            (seen(foot + Vec3::Z * HEAD_M) || seen(last)).then_some(points)
        });
        let mut points = under.or_else(|| self.beside(at, &seen))?;
        points.push(at);
        let turns = turns(self.ear, &points);
        Some(Round { points, turns })
    }
}

/// How much the way from `ear` over `points` turns in all (degrees).
pub(super) fn turns(ear: Vec3, points: &[Vec3]) -> f32 {
    let mut turns = 0.0;
    let mut before: Option<Vec3> = None;
    let mut from = ear;
    for point in points {
        let along = (*point - from).with_z(0.0);
        if along.length() > ONE_M {
            turns += before.map_or(0.0, |before| before.angle_between(along).to_degrees());
            before = Some(along);
        }
        from = *point;
    }
    turns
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
    /// From which way (1 long) and as how far off (metres) it is heard, if a
    /// route leads to it.
    pub round: Option<(Vec3, f32)>,
}

/// How an ear at `ear` hears a sound at `at` (metres) that falls off by
/// `falloff`, of which `hidden` is behind a wall: through that wall and by
/// the route `round` it, both together.
pub fn reached(
    ear: Vec3,
    (at, falloff): (Vec3, Falloff),
    hidden: f32,
    round: Option<&Round>,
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
    let straight = Reached {
        way: Way {
            volume: volume(away),
            wall: hidden,
        },
        round: None,
    };
    let Some(round) = round.filter(|_| hidden > 0.0) else {
        return straight;
    };
    let (from, long) = round.heard_from(ear);
    let route = Way {
        volume: volume(long),
        wall: round.dulls(),
    };
    if route.loud() == 0.0 {
        return straight;
    }
    // Of the part that the wall hides all of.
    let through = Way {
        volume: straight.way.volume,
        wall: 1.0,
    };
    let both = through.and(route);
    // The part in the clear is heard from the sound's own place.
    let far = away + (far_as(&volume, both.volume, (away, long)) - away) * hidden;
    let treble = |way: Way| (way.loud() * way.behind()).powi(2);
    let share = treble(route) / (treble(route) + treble(through));
    let direct = (at - ear).normalize_or_zero();
    let from = (direct + (from - direct) * hidden * share).normalize_or(direct);
    Reached {
        way: Way {
            volume: volume(far),
            wall: hidden * both.wall,
        },
        round: Some((from, far)),
    }
}

/// How far off a sound has the volume `wanted`, from `near` to `far` (metres).
fn far_as(volume: &dyn Fn(f32) -> f32, wanted: f32, (near, far): (f32, f32)) -> f32 {
    if volume(near) <= wanted {
        return near;
    }
    let (mut near, mut far) = (near, far.max(near));
    for _ in 0..HALVINGS {
        let middle = near.midpoint(far);
        if volume(middle) > wanted {
            near = middle;
        } else {
            far = middle;
        }
    }
    far
}
