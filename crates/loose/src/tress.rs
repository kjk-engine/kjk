//! Hair, lekku, braids and the other locks that hang free from a
//! character's head or body, on the strand solver.
//!
//! A lock is one mesh, drawn in one node of the skeleton, with how free
//! each of its vertices is. The vertices that are not free at all hold it
//! to its node. Each piece of free vertices joined by triangles becomes one
//! strand. A lock made of many separate cards joins the pieces that lie
//! close together into one strand (`Lock::bundle`), so all the cards of a
//! ponytail move as one. A piece that nothing holds, such as the metal band
//! around a ponytail, rides on the strand beside it (`FITTING`). The strand's root is the middle of the held vertices that the
//! piece touches. Its other points are the middles of the piece's vertices
//! at even steps along the mesh from the root, about `SEGMENT` apart. Each
//! point is a node of its own, added after the skeleton's nodes, so the
//! strand solver moves it as it moves a cape's bone.
//!
//! Each free vertex rides on the three strand nodes nearest to it along the
//! strand, as a skin would carry it. Their shares are those of a quadratic
//! B-spline, so the strand bends in one smooth curve and shows no corner at
//! a node. It then goes only part of the way
//! from its place on its node to its place on the strand: its own freedom
//! against the freest vertex of its piece. A vertex that the original game
//! lets sway a little therefore moves a little with the strand, and one it
//! lets sway the most moves with the strand fully.
//!
//! The strands meet the body's capsules, the floor, gravity, the air and
//! the wind, as capes do.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{Affine3A, Vec3, Vec3A};

use crate::solver::walk;
use crate::{Body, Frame, Place, Point, Rig, Settings, Skeleton, Solver};

/// The distance between a strand's points along the mesh (metres).
const SEGMENT: f32 = 0.04;
/// The most points a strand has after its root.
const MOST_SEGMENTS: usize = 8;
/// A piece shorter than this from its root (metres) stays on its node.
const SHORTEST: f32 = 0.02;
/// A piece of a bundled lock that has no strand of its own rides on another
/// strand up to this far away (metres). It moves in one piece, as metal does.
const FITTING: f32 = 0.05;
/// Vertices nearer than this (metres) are one place of the mesh, joined
/// across its texture seams.
const WELD: f32 = 1e-4;
/// The width of a strand (metres) up to which `Hair`'s values hold as they
/// are. A solid lock wider than this is heavier and stiffer (`Hair::of`).
/// Carth's strands are 9 and 10 mm wide, Bastila's braids 18 mm and
/// Mission's lekku about 80 mm.
const WIDTH_FINE: f32 = 0.012;
/// The hairs of a bundle lie loosely side by side, so it is as heavy and as
/// stiff as a solid lock of this share of its thickness.
const BUNDLE_SOLID: f32 = 0.6;
/// How far the cards of a bundle slide along one another as it bends, as a
/// share of the distance between two nodes. Without it a ponytail bends like
/// one piece of rubber.
const SLIDE: f32 = 0.22;
/// How much farther than its cards a bundle keeps off the skin and the
/// clothes, and the least and the most distance (metres).
const CLEAR: f32 = 0.0015;
const CLEAR_LEAST: f32 = 0.003;
const CLEAR_MOST: f32 = 0.022;

/// One mesh with free pieces, at rest.
#[derive(Debug, Clone)]
pub struct Lock {
    /// The skeleton node the mesh is drawn in.
    pub node: usize,
    /// Each vertex in the node's space.
    pub positions: Vec<Vec3>,
    /// Each vertex's normal in the node's space.
    pub normals: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    /// How free each vertex is, from 0 (held to its node) to 1.
    pub freedom: Vec<f32>,
    /// Whether the lock is a solid mass, as hair, braids and lekku are, so
    /// that a wider strand of it is heavier and stiffer (`Hair::of`). A
    /// body's flaps and hoods are cloth, and are not.
    pub solid: bool,
    /// Free pieces nearer to each other than this (metres) are one strand,
    /// also where no triangle joins them. With 0 only triangles join them.
    pub bundle: f32,
}

/// The strands' values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hair {
    /// As `Point::bend`.
    pub bend: f32,
    /// As `Point::drive`.
    pub drive: Option<f32>,
    /// As `Point::damping`.
    pub damping: f32,
    /// As `Point::inertia`.
    pub inertia: f32,
    /// As `Point::aero`.
    pub aero: f32,
    /// As `Point::thickness`.
    pub thickness: f32,
    /// How far a point may be from its target, as a share of its path
    /// along the strand from the root.
    pub reach: f32,
}

impl Default for Hair {
    fn default() -> Hair {
        Hair {
            bend: 2e-4,
            drive: Some(2e-3),
            damping: 3.0,
            inertia: 0.5,
            aero: 1.0,
            thickness: 0.012,
            reach: 1.5,
        }
    }
}

impl Hair {
    /// The values of a braid or a lock made of a bundle of cards
    /// (`Lock::bundle`). Its rest shape pulls it back eight times more
    /// softly, and it follows the body's movement later. The air brakes it
    /// more than a solid lock, so it swings in slow waves and does not
    /// tremble. In the area's normal wind the tip of a ponytail 19 cm long
    /// sways about 4 cm, and it streams out behind a runner.
    pub fn bundled(self) -> Hair {
        Hair {
            drive: self.drive.map(|compliance| 8.0 * compliance),
            damping: self.damping * 4.0 / 3.0,
            inertia: self.inertia * 0.7,
            aero: self.aero * 1.5,
            reach: self.reach * 2.0 / 3.0,
            ..self
        }
    }

    /// The values of a thin lock made of a few cards, such as one that hangs
    /// beside the face. It bends as a whole and stays nearer to its rest
    /// shape than a ponytail. Without that a gust folds it at one point.
    pub fn thin(self) -> Hair {
        Hair {
            bend: self.bend * 0.1,
            drive: self.drive.map(|compliance| 0.6 * compliance),
            damping: self.damping * 5.0 / 3.0,
            inertia: self.inertia * 0.7,
            reach: self.reach * 0.5,
            ..self
        }
    }

    /// The values of a solid strand `width` wide (metres). A strand's mass
    /// grows with its cross-section and the air's pull with its width, so
    /// the air moves it `WIDTH_FINE / width` times as much. A rod's bending
    /// stiffness grows with the fourth power of its width, and its pull
    /// toward its rest shape is made stiffer with the square. A strand no
    /// wider than `WIDTH_FINE` keeps the values.
    pub fn of(self, width: f32) -> Hair {
        if width.is_nan() || width <= WIDTH_FINE {
            return self;
        }
        let fine = WIDTH_FINE / width;
        Hair {
            bend: self.bend * fine.powi(4),
            drive: self.drive.map(|compliance| compliance * fine.powi(2)),
            aero: self.aero * fine,
            ..self
        }
    }
}

/// How one free vertex rides on its strand.
#[derive(Debug, Clone, Copy)]
struct Ride {
    /// The three strand nodes, and their shares.
    nodes: [usize; 3],
    shares: [f32; 3],
    /// The share of the way from its place on its own node to its place on
    /// the strand.
    free: f32,
}

/// One lock's vertices, and how its free vertices ride.
#[derive(Debug, Clone)]
struct Bound {
    rest: Vec<Vec3>,
    normals: Vec<Vec3>,
    rides: Vec<Option<Ride>>,
}

/// The strands of one character's locks, made once for its models.
#[derive(Debug)]
pub struct Tresses {
    /// The nodes of the skeleton the tresses were made on. The strand
    /// nodes come after them.
    nodes: usize,
    /// The strand nodes' rest frames in their parents'.
    added: Vec<Frame>,
    /// For each strand node, the node its lock is drawn in and its place
    /// at rest in that node's space.
    middles: Vec<(usize, Vec3)>,
    parents: Vec<Option<usize>>,
    locks: Vec<Bound>,
    solver: Solver,
    strands: usize,
}

impl Tresses {
    /// The strands of `locks` on a skeleton that rests as `skeleton` says,
    /// whose capsules are `body`. `None` when no lock has a free piece long
    /// enough to swing.
    pub fn new(
        locks: &[Lock],
        skeleton: &Skeleton,
        body: Option<Body>,
        hair: Hair,
        settings: Settings,
    ) -> Result<Option<Tresses>, String> {
        let nodes = skeleton.parents.len();
        let mut parents = skeleton.parents.clone();
        let mut rest = skeleton.rest.clone();
        let mut rig = Rig::default();
        let mut bound = Vec::with_capacity(locks.len());
        let mut middles = Vec::new();
        let mut strands = 0;
        // The pieces without a strand of their own, by their lock.
        let mut fittings: Vec<(usize, Piece)> = Vec::new();
        for (index, lock) in locks.iter().enumerate() {
            let count = lock.positions.len();
            if lock.freedom.len() != count
                || lock.normals.len() != count
                || lock.node >= nodes
                || (lock.triangles.iter().flatten()).any(|&v| v as usize >= count)
            {
                return Err(format!("lock {index}'s lists do not match"));
            }
            let mut rides = vec![None; count];
            let cards = cards(lock);
            for piece in pieces(lock) {
                let Some(strand) = strand_of(lock, &piece) else {
                    if lock.bundle > 0.0 {
                        fittings.push((index, piece));
                    }
                    continue;
                };
                strands += 1;
                let (hair, width) = match lock.bundle > 0.0 {
                    true if strand.width > WIDTH_FINE => {
                        (hair.bundled(), BUNDLE_SOLID * strand.width)
                    }
                    true => (hair.thin(), strand.width),
                    false => (hair, strand.width),
                };
                let hair = match lock.solid {
                    true => hair.of(width),
                    false => hair,
                };
                let clear = |hair: Hair, k: usize| match lock.bundle > 0.0 {
                    true => Hair {
                        thickness: (0.5 * strand.widths[k] + CLEAR).clamp(CLEAR_LEAST, CLEAR_MOST),
                        ..hair
                    },
                    false => hair,
                };
                let first = parents.len();
                let mut path = 0.0;
                for (k, &at) in strand.points[..strand.points.len() - 1].iter().enumerate() {
                    let (parent, from) = match k {
                        0 => (lock.node, Vec3::ZERO),
                        _ => (first + k - 1, strand.points[k - 1]),
                    };
                    parents.push(Some(parent));
                    rest.push(Frame::new(at - from, glam::Quat::IDENTITY));
                    middles.push((lock.node, at));
                    if k > 0 {
                        path += at.distance(from);
                    }
                    rig.points.push(point(
                        Place::Joint(first + k),
                        strand.freedom[k],
                        path * piece.freest,
                        clear(hair, k),
                    ));
                }
                let last = strand.points.len() - 1;
                let tip = strand.points[last] - strand.points[last - 1];
                path += tip.length();
                rig.points.push(point(
                    Place::Tip {
                        point: rig.points.len() - 1,
                        offset: tip,
                    },
                    strand.freedom[last],
                    path * piece.freest,
                    clear(hair, last),
                ));
                let joints = last;
                for (&vertex, &along) in piece.vertices.iter().zip(&piece.along) {
                    let slid = match lock.bundle > 0.0 {
                        true => slide(cards[vertex]),
                        false => 0.0,
                    };
                    let s = along / strand.length * joints as f32 - 0.5 + slid;
                    let (nodes, shares) = spline(s, joints);
                    rides[vertex] = Some(Ride {
                        nodes: nodes.map(|node| first + node),
                        shares,
                        free: (lock.freedom[vertex] / piece.freest).min(1.0),
                    });
                }
            }
            bound.push(Bound {
                rest: lock.positions.clone(),
                normals: lock.normals.clone(),
                rides,
            });
        }
        if strands == 0 {
            return Ok(None);
        }
        for (index, piece) in fittings {
            let lock = &locks[index];
            let middle = (piece.vertices.iter())
                .map(|&v| lock.positions[v])
                .sum::<Vec3>()
                / piece.vertices.len() as f32;
            // The vertex of a strand nearest to the piece's middle, with how
            // free its strand's freest vertex is.
            let host = (locks.iter().zip(&bound))
                .filter(|(other, _)| other.bundle > 0.0 && other.node == lock.node)
                .flat_map(|(other, bound)| {
                    (bound.rides.iter().zip(&other.positions).zip(&other.freedom))
                        .filter_map(|((ride, at), free)| Some((ride.as_ref()?, at, free)))
                })
                .map(|(ride, at, free)| (at.distance(middle), *ride, free / ride.free))
                .filter(|(far, ..)| *far < FITTING)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, ride, freest)) = host else {
                continue;
            };
            for &vertex in &piece.vertices {
                bound[index].rides[vertex] = Some(Ride {
                    free: (lock.freedom[vertex] / freest).min(1.0),
                    ..ride
                });
            }
        }
        let added = rest[nodes..].to_vec();
        let extended = Skeleton {
            parents: parents.clone(),
            rest,
            anchor: skeleton.anchor,
        };
        let solver = Solver::new(&rig, &extended, body, settings)?;
        Ok(Some(Tresses {
            nodes,
            added,
            middles,
            parents,
            locks: bound,
            solver,
            strands,
        }))
    }

    /// The number of strands.
    pub fn strands(&self) -> usize {
        self.strands
    }

    /// The number of the strands' points.
    pub fn points(&self) -> usize {
        self.solver.len()
    }

    /// What carries vertex `vertex` of lock `lock`: three of the strands'
    /// nodes, as `Tress::moves` lists them, each with its share. The rest of
    /// its weight is on its own node. `None` for a vertex that stays there.
    pub fn carried(&self, lock: usize, vertex: usize) -> Option<[(usize, f32); 3]> {
        let ride = self.locks[lock].rides[vertex]?;
        Some([0, 1, 2].map(|k| (ride.nodes[k] - self.nodes, ride.shares[k] * ride.free)))
    }
}

/// A point of a strand with the values of `hair`. It may stray `hair.reach`
/// times `reach`, which is its path along the strand from its root times
/// the freedom of its piece's freest vertex. A piece that the game lets
/// sway only a little therefore stays near its rest shape.
fn point(place: Place, freedom: f32, reach: f32, hair: Hair) -> Point {
    Point {
        place,
        freedom,
        max_distance: reach * hair.reach,
        stretch: 0.0,
        bend: hair.bend,
        drive: hair.drive,
        damping: hair.damping,
        inertia: hair.inertia,
        aero: hair.aero,
        thickness: hair.thickness,
        hang: 0.0,
    }
}

/// One piece of free vertices joined by triangles, and each vertex's path
/// along the mesh from the held vertices it touches.
struct Piece {
    vertices: Vec<usize>,
    /// Empty for a piece that touches none.
    along: Vec<f32>,
    /// The held vertices the piece touches.
    roots: Vec<usize>,
    /// The highest freedom of its vertices.
    freest: f32,
}

/// The nodes that carry a vertex at `s` along a strand of `joints` nodes,
/// where node `k` has its middle at `k`, and the share of each. They are the
/// weights of a quadratic B-spline. A node past an end is the last one.
fn spline(s: f32, joints: usize) -> ([usize; 3], [f32; 3]) {
    let s = s.clamp(0.0, (joints - 1) as f32);
    let middle = s.round();
    let off = s - middle;
    let node = |step: f32| (middle + step).clamp(0.0, (joints - 1) as f32) as usize;
    (
        [node(-1.0), node(0.0), node(1.0)],
        [
            0.5 * (0.5 - off) * (0.5 - off),
            0.75 - off * off,
            0.5 * (0.5 + off) * (0.5 + off),
        ],
    )
}

/// How far card `card` lies along its strand from where it is drawn
/// (`SLIDE`), spread evenly over the cards.
fn slide(card: usize) -> f32 {
    const GOLDEN: f32 = 0.618_034;
    SLIDE * (2.0 * (card as f32 * GOLDEN).fract() - 1.0)
}

/// The number of the card that each vertex of `lock` is on. The triangles of
/// a card share their vertices.
fn cards(lock: &Lock) -> Vec<usize> {
    let mut above: Vec<usize> = (0..lock.positions.len()).collect();
    fn top(above: &mut [usize], mut v: usize) -> usize {
        while above[v] != v {
            above[v] = above[above[v]];
            v = above[v];
        }
        v
    }
    for triangle in &lock.triangles {
        let [a, b, c] = triangle.map(|v| top(&mut above, v as usize));
        let least = a.min(b).min(c);
        for v in [a, b, c] {
            above[v] = least;
        }
    }
    let mut number = HashMap::new();
    (0..above.len())
        .map(|v| {
            let next = number.len();
            *number.entry(top(&mut above, v)).or_insert(next)
        })
        .collect()
}

/// The free pieces of `lock`. Vertices at one place count as one across
/// the mesh's texture seams.
fn pieces(lock: &Lock) -> Vec<Piece> {
    let count = lock.positions.len();
    let mut place_of: HashMap<[i64; 3], usize> = HashMap::new();
    let welded: Vec<usize> = (lock.positions.iter().enumerate())
        .map(|(vertex, p)| {
            let key = (*p / WELD).round().as_i64vec3().to_array();
            *place_of.entry(key).or_insert(vertex)
        })
        .collect();
    let mut next: Vec<Vec<(usize, f32)>> = vec![Vec::new(); count];
    for triangle in &lock.triangles {
        for k in 0..3 {
            let (a, b) = (
                welded[triangle[k] as usize],
                welded[triangle[(k + 1) % 3] as usize],
            );
            if a == b {
                continue;
            }
            let length = lock.positions[a].distance(lock.positions[b]);
            if !next[a].iter().any(|&(n, _)| n == b) {
                next[a].push((b, length));
                next[b].push((a, length));
            }
        }
    }
    let free = |place: usize| lock.freedom[place] > 0.0;
    if lock.bundle > 0.0 {
        let places: Vec<usize> = (0..count).filter(|&v| welded[v] == v && free(v)).collect();
        for (a, b, length) in close(&lock.positions, &places, lock.bundle) {
            if !next[a].iter().any(|&(n, _)| n == b) {
                next[a].push((b, length));
                next[b].push((a, length));
            }
        }
    }
    let mut piece_of = vec![usize::MAX; count];
    let mut found = Vec::new();
    for start in 0..count {
        if welded[start] != start || !free(start) || piece_of[start] != usize::MAX {
            continue;
        }
        let id = found.len();
        let mut places = vec![start];
        piece_of[start] = id;
        let mut k = 0;
        while k < places.len() {
            for &(n, _) in &next[places[k]] {
                if free(n) && piece_of[n] == usize::MAX {
                    piece_of[n] = id;
                    places.push(n);
                }
            }
            k += 1;
        }
        let mut roots: Vec<usize> = (places.iter())
            .flat_map(|&p| next[p].iter().map(|&(n, _)| n))
            .filter(|&n| !free(n))
            .collect();
        roots.sort_unstable();
        roots.dedup();
        found.push((places, roots));
    }
    found
        .into_iter()
        .enumerate()
        .map(|(id, (_, roots))| {
            let vertices: Vec<usize> = (0..count).filter(|&v| piece_of[welded[v]] == id).collect();
            let along = match roots.is_empty() {
                true => Vec::new(),
                false => {
                    let along = paths(&next, &roots, |p| piece_of[p] == id);
                    vertices.iter().map(|&v| along[welded[v]]).collect()
                }
            };
            let freest = (vertices.iter())
                .map(|&v| lock.freedom[v])
                .fold(0.0, f32::max);
            Piece {
                vertices,
                along,
                roots,
                freest,
            }
        })
        .collect()
}

/// Every two of `places` nearer to each other than `reach`, with their
/// distance.
fn close(positions: &[Vec3], places: &[usize], reach: f32) -> Vec<(usize, usize, f32)> {
    let cell_of = |p: Vec3| (p / reach).floor().as_i64vec3();
    let mut cells: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let mut found = Vec::new();
    for &b in places {
        let cell = cell_of(positions[b]);
        for step in 0..27 {
            let around = cell + glam::I64Vec3::new(step % 3 - 1, step / 3 % 3 - 1, step / 9 - 1);
            for &a in cells.get(&around.to_array()).into_iter().flatten() {
                let length = positions[a].distance(positions[b]);
                if length < reach {
                    found.push((a, b, length));
                }
            }
        }
        cells.entry(cell.to_array()).or_default().push(b);
    }
    found
}

/// Each place's shortest path along the mesh from `roots`, through the
/// places `inside` lets through.
fn paths(next: &[Vec<(usize, f32)>], roots: &[usize], inside: impl Fn(usize) -> bool) -> Vec<f32> {
    let mut along = vec![f32::INFINITY; next.len()];
    let mut open: Vec<usize> = roots.to_vec();
    for &root in roots {
        along[root] = 0.0;
    }
    while let Some(at) = (0..open.len()).min_by(|&a, &b| along[open[a]].total_cmp(&along[open[b]]))
    {
        let place = open.swap_remove(at);
        for &(n, length) in &next[place] {
            let via = along[place] + length;
            if inside(n) && via < along[n] {
                if along[n].is_infinite() {
                    open.push(n);
                }
                along[n] = via;
            }
        }
    }
    along
}

/// A strand: its points in the lock node's space, from its root, how free
/// each is, its length along the mesh and its width.
struct Strand {
    points: Vec<Vec3>,
    freedom: Vec<f32>,
    length: f32,
    /// The width at each of its points (`width_at`, or `thickness_at` for a
    /// bundle of cards), and the middle of them.
    widths: Vec<f32>,
    width: f32,
}

/// The strand of `piece`, or `None` when it is shorter than `SHORTEST`.
fn strand_of(lock: &Lock, piece: &Piece) -> Option<Strand> {
    let length = piece.along.iter().copied().fold(0.0, f32::max);
    if length.is_nan() || length < SHORTEST || piece.freest <= 0.0 {
        return None;
    }
    let segments = ((length / SEGMENT).round() as usize).clamp(1, MOST_SEGMENTS);
    let step = length / segments as f32;
    let root = (piece.roots.iter())
        .map(|&v| lock.positions[v])
        .sum::<Vec3>()
        / piece.roots.len() as f32;
    let mut points = vec![root];
    let mut freedom = vec![0.0];
    let mut widths = Vec::with_capacity(segments);
    let mut each = vec![0.0];
    for k in 1..=segments {
        let middle = k as f32 * step;
        let near = |along: f32| (along - middle).abs() <= step * 0.5;
        let around: Vec<Vec3> = (piece.vertices.iter().zip(&piece.along))
            .filter(|&(_, &along)| near(along))
            .map(|(&v, _)| lock.positions[v])
            .collect();
        let free: f32 = (piece.vertices.iter().zip(&piece.along))
            .filter(|&(_, &along)| near(along))
            .map(|(&v, _)| lock.freedom[v])
            .sum();
        let (sum, n) = (around.iter().copied().sum::<Vec3>(), around.len());
        let (at, free) = match n {
            0 => {
                let (&v, _) = (piece.vertices.iter().zip(&piece.along))
                    .min_by(|a, b| (a.1 - middle).abs().total_cmp(&(b.1 - middle).abs()))?;
                (lock.positions[v], lock.freedom[v])
            }
            n => (sum / n as f32, free / n as f32),
        };
        let width = match lock.bundle > 0.0 {
            true => thickness_at(&around, at, at - points[k - 1]),
            false => width_at(&around, at, at - points[k - 1]),
        };
        each.push(width.unwrap_or(0.0));
        widths.extend(width);
        points.push(at);
        freedom.push((free / piece.freest).min(1.0));
    }
    widths.sort_by(f32::total_cmp);
    Some(Strand {
        points,
        freedom,
        length,
        widths: each,
        width: widths.get(widths.len() / 2).copied().unwrap_or(0.0),
    })
}

/// The width of a strand at point `at`, which runs along `way`: how far
/// the vertices `around` it reach across the strand, in the direction where
/// they spread most. A card drawn for a braid is flat, and its width stands
/// for the braid's. `None` with fewer than two vertices.
fn width_at(around: &[Vec3], at: Vec3, way: Vec3) -> Option<f32> {
    let way = way.try_normalize()?;
    if around.len() < 2 {
        return None;
    }
    let (u, v) = way.any_orthonormal_pair();
    let flat: Vec<glam::Vec2> = (around.iter())
        .map(|&p| glam::Vec2::new((p - at).dot(u), (p - at).dot(v)))
        .collect();
    let mean = flat.iter().copied().sum::<glam::Vec2>() / flat.len() as f32;
    let (uu, uv, vv) = flat.iter().fold((0.0, 0.0, 0.0), |(a, b, c), &p| {
        let d = p - mean;
        (a + d.x * d.x, b + d.x * d.y, c + d.y * d.y)
    });
    let widest = glam::Vec2::new(
        uv,
        ((vv - uu) / 2.0) + (((uu - vv) / 2.0).powi(2) + uv * uv).sqrt(),
    )
    .try_normalize()
    .unwrap_or(match uu >= vv {
        true => glam::Vec2::X,
        false => glam::Vec2::Y,
    });
    let (low, high) = (flat.iter())
        .map(|p| p.dot(widest))
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), x| {
            (low.min(x), high.max(x))
        });
    Some(high - low)
}

/// How thick a bundle of cards is at point `at` of its strand, which runs
/// along `way`, in the direction where it is thinnest. It is the width of
/// an even slab whose points spread as much, so a few hairs that stand out
/// change it little. `None` with fewer than two vertices.
fn thickness_at(around: &[Vec3], at: Vec3, way: Vec3) -> Option<f32> {
    let way = way.try_normalize()?;
    if around.len() < 2 {
        return None;
    }
    let (u, v) = way.any_orthonormal_pair();
    let flat = |p: Vec3| glam::Vec2::new((p - at).dot(u), (p - at).dot(v));
    let count = around.len() as f32;
    let mean = around.iter().map(|&p| flat(p)).sum::<glam::Vec2>() / count;
    let (uu, uv, vv) = around.iter().fold((0.0, 0.0, 0.0), |(a, b, c), &p| {
        let d = flat(p) - mean;
        (a + d.x * d.x, b + d.x * d.y, c + d.y * d.y)
    });
    let least = 0.5 * (uu + vv) - (0.25 * (uu - vv) * (uu - vv) + uv * uv).sqrt();
    Some((12.0 * least.max(0.0) / count).sqrt())
}

/// One character's tresses between frames. A clone shares nothing with
/// another body's but the made `Tresses`.
#[derive(Debug, Clone)]
pub struct Tress {
    shape: Arc<Tresses>,
    solver: Solver,
    locals: Vec<Frame>,
    frames: Vec<Frame>,
    /// How each strand node moves the vertices of its lock from their rest
    /// places, in the space of the lock's node.
    moves: Vec<Affine3A>,
    drawn: Vec<Vec<(Vec3, Vec3)>>,
    /// The locks whose vertices a skin carries (`leave_to_skin`).
    skinned: Vec<bool>,
}

impl Tress {
    pub fn new(shape: Arc<Tresses>) -> Tress {
        Tress {
            solver: shape.solver.clone(),
            locals: Vec::with_capacity(shape.parents.len()),
            frames: Vec::with_capacity(shape.parents.len()),
            moves: vec![Affine3A::IDENTITY; shape.middles.len()],
            skinned: vec![false; shape.locks.len()],
            drawn: (shape.locks.iter())
                .map(|lock| {
                    lock.rest
                        .iter()
                        .copied()
                        .zip(lock.normals.iter().copied())
                        .collect()
                })
                .collect(),
            shape,
        }
    }

    pub fn shape(&self) -> &Arc<Tresses> {
        &self.shape
    }

    pub fn reset(&mut self) {
        self.solver.reset();
    }

    /// Leaves the vertices of lock `lock` to a skin on the graphics card,
    /// which `Tresses::carried` and `moves` describe. A step then no longer
    /// works out where they are, and `drawn` keeps their rest places.
    pub fn leave_to_skin(&mut self, lock: usize) {
        self.skinned[lock] = true;
    }

    /// How each strand node moves the vertices of its lock from their rest
    /// places after the last step, in the space of the lock's node.
    pub fn moves(&self) -> &[Affine3A] {
        &self.moves
    }

    pub fn rise(&mut self, metres: f32) {
        self.solver.rise(metres);
    }

    pub fn set_wind(&mut self, wind: Vec3) {
        self.solver.set_wind(wind);
    }

    pub fn set_puffs(&mut self, puffs: &[crate::Puff]) {
        self.solver.set_puffs(puffs);
    }

    pub fn set_gusts(&mut self, gusts: crate::Gusts) {
        self.solver.set_gusts(gusts);
    }

    /// The longest frame a step solves (seconds). A longer frame's time
    /// past it is dropped.
    pub fn longest(&self) -> f32 {
        self.solver.longest()
    }

    pub fn rate(&self) -> f32 {
        self.solver.rate()
    }

    pub fn set_rate(&mut self, rate: f32) {
        self.solver.set_rate(rate);
    }

    /// The number of the strands' points.
    pub fn len(&self) -> usize {
        self.solver.len()
    }

    pub fn is_empty(&self) -> bool {
        self.solver.is_empty()
    }

    /// Steps the strands as `Solver::step`, with `locals` the frame of each
    /// node of the skeleton the tresses were made on, and draws the locks.
    pub fn step(
        &mut self,
        seconds: f32,
        model: Frame,
        locals: &[Frame],
        floor: Option<f32>,
    ) -> (u32, bool) {
        assert_eq!(
            locals.len(),
            self.shape.nodes,
            "a step has one frame for each node of the skeleton"
        );
        self.locals.clear();
        self.locals.extend_from_slice(locals);
        self.locals.extend_from_slice(&self.shape.added);
        let step = self.solver.step(seconds, model, &self.locals, floor);
        let done = (step.substeps, step.reset);
        for &(node, turn) in step.turns {
            self.locals[node].rotation = turn;
        }
        walk(&self.shape.parents, &self.locals, &mut self.frames);
        self.moves.clear();
        (self.moves).extend(
            self.shape
                .middles
                .iter()
                .enumerate()
                .map(|(k, &(node, middle))| {
                    let frame =
                        (self.frames[node].inverse()).then(self.frames[self.shape.nodes + k]);
                    Affine3A::from_rotation_translation(frame.rotation, frame.point(-middle))
                }),
        );
        for ((lock, drawn), &skinned) in
            (self.shape.locks.iter().zip(&mut self.drawn)).zip(&self.skinned)
        {
            if skinned {
                continue;
            }
            for (((drawn, &rest), &normal), ride) in
                (drawn.iter_mut().zip(&lock.rest).zip(&lock.normals)).zip(&lock.rides)
            {
                let Some(ride) = ride else {
                    continue;
                };
                let (from, face) = (Vec3A::from(rest), Vec3A::from(normal));
                let (mut at, mut turned) = (Vec3A::ZERO, Vec3A::ZERO);
                for (node, share) in ride.nodes.into_iter().zip(ride.shares) {
                    let moved = &self.moves[node - self.shape.nodes];
                    at += moved.transform_point3a(from) * share;
                    turned += moved.transform_vector3a(face) * share;
                }
                *drawn = (
                    from.lerp(at, ride.free).into(),
                    (face.lerp(turned, ride.free).normalize_or(face)).into(),
                );
            }
        }
        done
    }

    /// Each lock's vertices and their normals after the last step, in its
    /// node's space. A lock left to a skin keeps its rest places.
    pub fn drawn(&self) -> &[Vec<(Vec3, Vec3)>] {
        &self.drawn
    }

    /// The strands' points and their parents, for a debugging overlay.
    pub fn solver(&self) -> &Solver {
        &self.solver
    }
}
