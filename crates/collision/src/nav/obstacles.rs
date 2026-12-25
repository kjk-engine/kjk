//! The upright faces that cannot be walked on and that stand inside the
//! walkable floor, such as the fences and rocks on Malachor V's surface.
//! Many of the fences there stand with their foot sunk metres into the
//! ground, and some enclose a clearing on all sides but one.
//!
//! KOTOR tests each straight line of a route against the non-walkable faces
//! of the rooms the line crosses, from a little under the floor to a little
//! over the walker's height, widened by the walker's radius. A line that
//! meets one is refused, and the route goes round the face. Both K1 and
//! KOTOR 2 do this.
//!
//! The navigation mesh is built from the walkable faces only. A face that
//! stands on the floor, with floor on both of its sides, leaves no hole in
//! the mesh. A route over the floor under it ran straight through it, and
//! the walker stopped at it. [`NavMesh::add_obstacles`] keeps these faces
//! as obstacles. A route for scripted walks (`NavProfile::Walkmesh`) goes
//! round each obstacle it meets ([`NavMesh::round_obstacles`]), and a
//! straight leg that meets one does not keep to the mesh. As in KOTOR, a
//! leg is tested against each face on its own, not against the outline of
//! a whole group, so a walk can leave a clearing through its open side.

use crate::vector::{DetFloat as _, fmax, fmin};
use std::collections::{BTreeMap, BTreeSet};

use super::{LEG_ABOVE, LEG_BELOW, NavMesh, NavProfile, SegmentWalk, Vec3, key};
use crate::player::WALKABLE_NORMAL_Z;
use crate::vector::{cross, sub};

/// How far (metres, seen from above) floor is looked for on each side of
/// an upright face.
const SIDE: f32 = 0.1;
/// How far (metres) under a face's lowest corner the floor on its sides
/// may lie.
const STAND: f32 = 0.5;
/// How far apart (metres) in height the floor on the two sides of a face
/// may be: no more than a walker steps up. A face between two floors that
/// lie farther apart stands between two levels, and is no obstacle.
const SAME_FLOOR: f32 = 0.5;
/// How far (metres) over the higher floor beside it a face must reach to
/// stand in a walker's way. A face that reaches no higher is the side of a
/// step or a ledge.
const RISE: f32 = 0.1;
/// How far under the floor (metres) a leg looks for obstacles.
const UNDER_FLOOR: f32 = 0.1;
/// How far over the floor (metres) a leg looks for obstacles: a body's
/// height and a little more.
const OVER_FLOOR: f32 = 1.7;
/// How far past the walker's radius (metres) the corners of a way round an
/// obstacle stand, so that a leg between two of them passes clear.
const MARGIN: f32 = 0.05;
/// The half-width (metres) of the outline of a wall whose corners lie on
/// one line seen from above, such as a single upright face.
const THIN: f32 = 0.01;
/// How far (metres) a leg must run inside a wall's widened outline to meet
/// it.
const MEET: f32 = 0.001;
/// The most ways round obstacles that one route takes.
const MOST_DETOURS: usize = 16;
/// How close (metres, seen from above) two corners of a way round may lie
/// before they count as one.
const SAME_CORNER: f32 = 0.01;
/// How sharp a corner of an outline may be before widening it makes two
/// corners of it: one more than the dot product of its two edges' outward
/// normals. Under 0.5, the edges meet at under 60 degrees.
const SHARP: f32 = 0.5;

type Vec2 = [f32; 2];

/// An upright face that cannot be walked on, or a group of such faces that
/// share corners, standing on the walkable floor (`NavMesh::add_obstacles`).
#[derive(Debug, Clone, PartialEq)]
pub struct Obstacle {
    /// The outline of each of its faces seen from above: convex,
    /// counter-clockwise, at least three points (metres). An upright face's
    /// outline is a thin box round its foot. A group of faces can enclose a
    /// space that is open on one side, such as a fence on three sides of a
    /// clearing, so each face is tested on its own.
    pub walls: Vec<Vec<Vec2>>,
    /// Each wall widened by the walker's radius (`grown`).
    widened: Vec<Vec<Vec2>>,
    /// The box round the widened walls seen from above: its lowest corner
    /// and its highest.
    bounds: [Vec2; 2],
    /// The height of its lowest corner (metres).
    pub low: f32,
    /// The height of its highest corner (metres).
    pub high: f32,
}

impl Obstacle {
    /// Approximate heap memory footprint (bytes) of this obstacle's outlines.
    pub(crate) fn memory_bytes(&self) -> usize {
        let walls_bytes: usize = self
            .walls
            .iter()
            .map(|w| w.capacity() * std::mem::size_of::<Vec2>())
            .sum::<usize>()
            + self.walls.capacity() * std::mem::size_of::<Vec<Vec2>>();
        let widened_bytes: usize = self
            .widened
            .iter()
            .map(|w| w.capacity() * std::mem::size_of::<Vec2>())
            .sum::<usize>()
            + self.widened.capacity() * std::mem::size_of::<Vec<Vec2>>();
        walls_bytes + widened_bytes
    }

    /// The obstacle made of `walls`, for a walker of `radius` metres.
    pub(super) fn new(walls: Vec<Vec<Vec2>>, low: f32, high: f32, radius: f32) -> Obstacle {
        let widened: Vec<Vec<Vec2>> = walls.iter().map(|wall| grown(wall, radius)).collect();
        let mut bounds = [[f32::MAX; 2], [f32::MIN; 2]];
        for point in widened.iter().flatten() {
            for axis in 0..2 {
                bounds[0][axis] = bounds[0][axis].fmin(point[axis]);
                bounds[1][axis] = bounds[1][axis].fmax(point[axis]);
            }
        }
        Obstacle {
            walls,
            widened,
            bounds,
            low,
            high,
        }
    }

    /// The box round its walls widened by the walker's radius, seen from
    /// above: its lowest corner and its highest (metres).
    pub fn bounds(&self) -> [Vec2; 2] {
        self.bounds
    }

    /// Where a leg from `p` to `q` first meets one of its walls widened by
    /// the walker's radius, as a share of the leg. When either end of the
    /// leg already stands within the radius of a wall, only a leg through
    /// that wall itself meets it, so that a walker beside it can walk away.
    /// A wall that either end stands inside is not met at all: a walker
    /// pressed into a thin wall walks out of it to either side.
    fn met_at(&self, p: Vec3, q: Vec3) -> Option<f32> {
        let [low, high] = self.bounds;
        clip(&[low, [high[0], low[1]], high, [low[0], high[1]]], p, q)?;
        let length = flat(p, q);
        (self.walls.iter().zip(&self.widened))
            .filter_map(|(wall, widened)| {
                let outline = if inside(widened, p) || inside(widened, q) {
                    if inside(wall, p) || inside(wall, q) {
                        return None;
                    }
                    wall
                } else {
                    widened
                };
                let (enter, leave) = clip(outline, p, q)?;
                ((leave - enter) * length > MEET).then_some(enter)
            })
            .min_by(f32::total_cmp)
    }
}

impl NavMesh {
    /// Keeps as obstacles each face of `faces` (world space, metres) that
    /// is upright and stands on the mesh's floor, with floor of nearly one
    /// height on both of its sides. The caller passes the walkmesh's faces that
    /// cannot be walked on. Faces that share a corner make one obstacle.
    /// Returns how many obstacles the mesh has.
    pub fn add_obstacles(&mut self, faces: &[[Vec3; 3]]) -> usize {
        let mut standing: Vec<&[Vec3; 3]> = Vec::new();
        for (idx, face) in faces.iter().enumerate() {
            if (idx & 127) == 0 && crate::task_budget::is_cancelled() {
                return 0;
            }
            if self.stands(face) {
                standing.push(face);
            }
        }
        let mut parent: Vec<usize> = (0..standing.len()).collect();
        let mut first_at: BTreeMap<[i32; 3], usize> = BTreeMap::new();
        for (at, face) in standing.iter().enumerate() {
            for corner in face.iter() {
                let other = *first_at.entry(key(*corner)).or_insert(at);
                let (a, b) = (root(&mut parent, at), root(&mut parent, other));
                parent[a.max(b)] = a.min(b);
            }
        }
        let mut groups: BTreeMap<usize, Vec<&[Vec3; 3]>> = BTreeMap::new();
        for (at, face) in standing.iter().enumerate() {
            let group = root(&mut parent, at);
            groups.entry(group).or_default().push(face);
        }
        for faces in groups.into_values() {
            let heights = || faces.iter().flat_map(|face| face.iter().map(|c| c[2]));
            let low = heights().fold(f32::MAX, fmin);
            let high = heights().fold(f32::MIN, fmax);
            // The two halves of an upright quad have one outline.
            let mut seen = BTreeSet::new();
            let walls: Vec<Vec<Vec2>> = (faces.iter())
                .map(|face| outline(&face.map(|c| [c[0], c[1]])))
                .filter(|wall| {
                    seen.insert(wall.iter().map(|p| p.map(f32::to_bits)).collect::<Vec<_>>())
                })
                .collect();
            self.obstacles
                .push(Obstacle::new(walls, low, high, self.walk_radius));
        }
        self.obstacles.len()
    }

    /// Whether `face` is upright and stands on the floor: floor of nearly
    /// one height lies on both of its sides, and the face rises above it.
    fn stands(&self, face: &[Vec3; 3]) -> bool {
        let [a, b, c] = *face;
        let normal = cross(sub(b, a), sub(c, a));
        let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        let across = (normal[0] * normal[0] + normal[1] * normal[1]).sqrt();
        if length < 1e-6 || across < 1e-6 || (normal[2] / length).abs() >= WALKABLE_NORMAL_Z {
            return false;
        }
        let (x, y) = (normal[0] / across, normal[1] / across);
        let low = a[2].fmin(b[2]).fmin(c[2]);
        let high = a[2].fmax(b[2]).fmax(c[2]);
        let middle = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
        // The floor beside the face, anywhere from a little under its
        // lowest corner to its highest. A face may be sunk into the ground,
        // as the fences on Malachor V's surface are, with the floor running
        // on under it.
        let floor = |side: f32| {
            let point = [middle[0] + x * side, middle[1] + y * side, low];
            let face = self.locate_profile(point, STAND, high - low, NavProfile::Walkmesh)?;
            self.faces[face as usize].height_at(point)
        };
        match (floor(SIDE), floor(-SIDE)) {
            (Some(one), Some(other)) => {
                (one - other).abs() <= SAME_FLOOR && high - one.fmax(other) >= RISE
            }
            _ => false,
        }
    }

    /// The obstacle that a leg from `p` to `q` (metres, on the floor) meets
    /// first, if any.
    pub(super) fn first_obstacle(&self, p: Vec3, q: Vec3) -> Option<usize> {
        let low = p[2].fmin(q[2]) - UNDER_FLOOR;
        let high = p[2].fmax(q[2]) + OVER_FLOOR;
        (self.obstacles.iter().enumerate())
            .filter(|(_, obstacle)| obstacle.low < high && obstacle.high > low)
            .filter_map(|(at, obstacle)| Some((obstacle.met_at(p, q)?, at)))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, at)| at)
    }

    /// `corners`, a route from `from` (metres), with a way round each
    /// obstacle that one of its legs meets. A leg with no way round stays
    /// as it is. `allowed` names the faces the route may cross.
    pub(super) fn round_obstacles(
        &self,
        from: Vec3,
        corners: Vec<Vec3>,
        allowed: &dyn Fn(u32) -> bool,
    ) -> Vec<Vec3> {
        if self.obstacles.is_empty() {
            return corners;
        }
        let mut out = Vec::with_capacity(corners.len());
        let mut ahead: Vec<Vec3> = corners.into_iter().rev().collect();
        let (mut apex, mut detours) = (from, 0);
        while let Some(next) = ahead.pop() {
            if detours < MOST_DETOURS
                && let Some(met) = self.first_obstacle(apex, next)
                && let Some(way) = self.way_round(met, apex, next, allowed)
            {
                detours += 1;
                ahead.push(next);
                ahead.extend(way.into_iter().rev());
                continue;
            }
            out.push(next);
            apex = next;
        }
        out
    }

    /// The shortest way from `p` to `q` round the obstacle `at`: the
    /// corners between them, each on the floor, every leg clear of the
    /// obstacle's walls and keeping to the faces `allowed` names. The
    /// corners are looked for round each wall, so that a way can leave a
    /// space the walls enclose on all sides but one. None when there is no
    /// such way.
    fn way_round(
        &self,
        at: usize,
        p: Vec3,
        q: Vec3,
        allowed: &dyn Fn(u32) -> bool,
    ) -> Option<Vec<Vec3>> {
        let obstacle = &self.obstacles[at];
        let height = (p[2] + q[2]) / 2.0;
        // The floor round an obstacle may slope. It is looked for nearest
        // the walk's height, anywhere the floor beside the obstacle's faces
        // may lie (`stands`).
        let below = (height - (obstacle.low - STAND)).fmax(LEG_BELOW);
        let above = (obstacle.high - height).fmax(LEG_ABOVE);
        let mut points = vec![p, q];
        for wall in &obstacle.walls {
            for [x, y] in grown(wall, self.walk_radius + MARGIN) {
                let guess = [x, y, height];
                let taken = points[2..].iter().any(|point| {
                    (point[0] - x).abs() < SAME_CORNER && (point[1] - y).abs() < SAME_CORNER
                });
                if taken
                    || obstacle
                        .widened
                        .iter()
                        .any(|widened| inside(widened, guess))
                {
                    continue;
                }
                let floor = self
                    .locate_profile(guess, below, above, NavProfile::Walkmesh)
                    .and_then(|face| self.faces[face as usize].height_at(guess));
                if let Some(z) = floor {
                    points.push([x, y, z]);
                }
            }
        }
        let clear =
            |a: Vec3, b: Vec3| obstacle.met_at(a, b).is_none() && self.keeps_leg(a, b, allowed);
        // Dijkstra's search from `p` (0) to `q` (1) over the corners.
        let count = points.len();
        let mut best = vec![f32::MAX; count];
        let mut came = vec![usize::MAX; count];
        let mut done = vec![false; count];
        best[0] = 0.0;
        loop {
            let here = (0..count)
                .filter(|&point| !done[point] && best[point] < f32::MAX)
                .min_by(|&a, &b| best[a].total_cmp(&best[b]).then(a.cmp(&b)))?;
            if here == 1 {
                break;
            }
            done[here] = true;
            for there in 0..count {
                if done[there] || there == here {
                    continue;
                }
                let length = best[here] + flat(points[here], points[there]);
                if length < best[there] && clear(points[here], points[there]) {
                    best[there] = length;
                    came[there] = here;
                }
            }
        }
        let mut way = Vec::new();
        let mut point = came[1];
        while point != 0 {
            way.push(points[point]);
            point = came[point];
        }
        way.reverse();
        Some(way)
    }

    /// Whether a straight leg from `a` to `b` keeps to the faces `allowed`
    /// names and ends on the floor at `b`.
    fn keeps_leg(&self, a: Vec3, b: Vec3, allowed: &dyn Fn(u32) -> bool) -> bool {
        let Some(face) = self.locate_profile(a, LEG_BELOW, LEG_ABOVE, NavProfile::Walkmesh) else {
            return false;
        };
        match self.walk_segment(face, a, b, allowed) {
            SegmentWalk::Reached(end, z) => {
                allowed(end) && (-LEG_BELOW..=LEG_ABOVE).contains(&(z - b[2]))
            }
            SegmentWalk::Blocked { .. } => false,
        }
    }
}

/// The group that `at` belongs to, halving the path to it.
fn root(parent: &mut [usize], mut at: usize) -> usize {
    while parent[at] != at {
        parent[at] = parent[parent[at]];
        at = parent[at];
    }
    at
}

/// The convex hull of `points`, counter-clockwise, with at least three
/// points: a hull that is a line or a point becomes a thin box round it.
fn outline(points: &[Vec2]) -> Vec<Vec2> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    sorted.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
    let turn =
        |o: Vec2, a: Vec2, b: Vec2| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut hull: Vec<Vec2> = Vec::with_capacity(sorted.len() * 2);
    for pass in [false, true] {
        let start = hull.len();
        let ordered: Box<dyn Iterator<Item = &Vec2>> = if pass {
            Box::new(sorted.iter().rev())
        } else {
            Box::new(sorted.iter())
        };
        for &point in ordered {
            while hull.len() >= start + 2
                && turn(hull[hull.len() - 2], hull[hull.len() - 1], point) <= 1e-9
            {
                hull.pop();
            }
            hull.push(point);
        }
        hull.pop();
    }
    if hull.len() >= 3 {
        return hull;
    }
    let (first, last) = (sorted[0], sorted[sorted.len() - 1]);
    let (dx, dy) = (last[0] - first[0], last[1] - first[1]);
    let length = (dx * dx + dy * dy).sqrt();
    let (ux, uy) = if length < 1e-6 {
        (1.0, 0.0)
    } else {
        (dx / length, dy / length)
    };
    let (sx, sy) = (-uy * THIN, ux * THIN);
    let (ex, ey) = (ux * THIN, uy * THIN);
    vec![
        [first[0] - ex - sx, first[1] - ey - sy],
        [last[0] + ex - sx, last[1] + ey - sy],
        [last[0] + ex + sx, last[1] + ey + sy],
        [first[0] - ex + sx, first[1] - ey + sy],
    ]
}

/// The outward normal of the edge from `a` to `b` of a counter-clockwise
/// outline.
fn outward(a: Vec2, b: Vec2) -> Vec2 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = (dx * dx + dy * dy).sqrt().fmax(1e-6);
    [dy / length, -dx / length]
}

/// `outline` with each edge moved `by` metres outward. A sharp corner, such
/// as the tip of a thin sliver, becomes two corners, so that the widened
/// outline still lies `by` metres out from the corner.
fn grown(outline: &[Vec2], by: f32) -> Vec<Vec2> {
    let count = outline.len();
    let mut out = Vec::with_capacity(count * 2);
    // Where the lines moved out along the normals `one` and `two` meet.
    let meet = |here: Vec2, one: Vec2, two: Vec2| {
        let share = by / (1.0 + one[0] * two[0] + one[1] * two[1]);
        [
            here[0] + (one[0] + two[0]) * share,
            here[1] + (one[1] + two[1]) * share,
        ]
    };
    for at in 0..count {
        let (before, here, after) = (
            outline[(at + count - 1) % count],
            outline[at],
            outline[(at + 1) % count],
        );
        let (one, two) = (outward(before, here), outward(here, after));
        if 1.0 + one[0] * two[0] + one[1] * two[1] >= SHARP {
            out.push(meet(here, one, two));
            continue;
        }
        // The normal halfway between the two, or along the first edge
        // when the outline turns right back on itself.
        let (x, y) = (one[0] + two[0], one[1] + two[1]);
        let length = (x * x + y * y).sqrt();
        let middle = if length < 1e-6 {
            let (dx, dy) = (here[0] - before[0], here[1] - before[1]);
            let along = (dx * dx + dy * dy).sqrt().fmax(1e-6);
            [dx / along, dy / along]
        } else {
            [x / length, y / length]
        };
        out.push(meet(here, one, middle));
        out.push(meet(here, middle, two));
    }
    out
}

/// Whether `point`, seen from above, lies inside the outline `hull`.
fn inside(hull: &[Vec2], point: Vec3) -> bool {
    let count = hull.len();
    (0..count).all(|at| {
        let (a, b) = (hull[at], hull[(at + 1) % count]);
        (b[0] - a[0]) * (point[1] - a[1]) - (b[1] - a[1]) * (point[0] - a[0]) > 1e-6
    })
}

/// The shares of a leg from `p` to `q`, seen from above, where it enters
/// and leaves the outline `hull`. None when it misses it.
fn clip(hull: &[Vec2], p: Vec3, q: Vec3) -> Option<(f32, f32)> {
    let (mut enter, mut leave) = (0.0_f32, 1.0_f32);
    let way = [q[0] - p[0], q[1] - p[1]];
    let count = hull.len();
    for at in 0..count {
        let (a, b) = (hull[at], hull[(at + 1) % count]);
        let normal = outward(a, b);
        let ahead = normal[0] * (a[0] - p[0]) + normal[1] * (a[1] - p[1]);
        let toward = normal[0] * way[0] + normal[1] * way[1];
        if toward.abs() < 1e-9 {
            if ahead < 0.0 {
                return None;
            }
            continue;
        }
        let share = ahead / toward;
        if toward < 0.0 {
            enter = enter.fmax(share);
        } else {
            leave = leave.fmin(share);
        }
        if enter > leave {
            return None;
        }
    }
    Some((enter, leave))
}

/// The length of the leg from `a` to `b`, seen from above.
fn flat(a: Vec3, b: Vec3) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    (dx * dx + dy * dy).sqrt()
}
