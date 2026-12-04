//! The edges and the folds of a cloth, solved four at a time.
//!
//! The cloth solves its edges and its folds one after the other, and each
//! one reads the particles the ones before it moved. Two of them that share
//! no free particle do not read each other, so they can be solved at once.
//! `in_fours` lays the items out in groups of four that share no free
//! particle, and keeps every two items that do share one in the order they
//! had. Solving the groups in turn, each in four lanes of one register,
//! then moves every particle exactly as solving the items one by one does:
//! the lanes do the same arithmetic in the same order.
//!
//! The search for the pairs of edges that can meet (`Open`) tests a box
//! against four open boxes at once.

use std::f32::consts::{PI, TAU};
use std::ops::{Add, Div, Mul, Neg, Sub};

use glam::Vec3;
use wide::{f32x4, u32x4};

use super::{Hinge, Pair, THIN};

/// For each group, which items it solves. A group that has fewer than four
/// repeats its first item, which then gets the same result in each of its
/// lanes. An item with no free particle moves nothing, and is left out.
fn in_fours<const N: usize>(items: &[[u32; N]], weights: &[f32]) -> Vec<[u32; 4]> {
    // For each particle, the first group that comes after every item that
    // moves it.
    let mut after = vec![0usize; weights.len()];
    let mut groups: Vec<Vec<u32>> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let free = || item.iter().filter(|&&k| weights[k as usize] > 0.0);
        let Some(from) = free().map(|&k| after[k as usize]).max() else {
            continue;
        };
        let group = (from..groups.len())
            .find(|&group| groups[group].len() < 4)
            .unwrap_or(groups.len());
        if group == groups.len() {
            groups.push(Vec::with_capacity(4));
        }
        groups[group].push(index as u32);
        for &k in free() {
            after[k as usize] = group + 1;
        }
    }
    (groups.iter())
        .map(|group| std::array::from_fn(|lane| *group.get(lane).unwrap_or(&group[0])))
        .collect()
}

/// The particles' places, each in a register of its own, as the groups read
/// and write them.
#[derive(Debug, Clone, Default)]
pub(super) struct Places(Vec<f32x4>);

impl Places {
    pub(super) fn load(&mut self, from: &[Vec3]) {
        self.0.clear();
        (self.0).extend(from.iter().map(|at| f32x4::new([at.x, at.y, at.z, 0.0])));
    }

    pub(super) fn store(&self, to: &mut [Vec3]) {
        for (to, at) in to.iter_mut().zip(&self.0) {
            let [x, y, z, _] = at.to_array();
            *to = Vec3::new(x, y, z);
        }
    }

    pub(super) fn at(&self, index: usize) -> Vec3 {
        let [x, y, z, _] = self.0[index].to_array();
        Vec3::new(x, y, z)
    }

    pub(super) fn set(&mut self, index: usize, at: Vec3) {
        self.0[index] = f32x4::new([at.x, at.y, at.z, 0.0]);
    }
}

/// Four vectors, one in each lane.
#[derive(Debug, Clone, Copy)]
struct Vec3x4 {
    x: f32x4,
    y: f32x4,
    z: f32x4,
}

impl Vec3x4 {
    fn of(at: &Places, which: [u32; 4]) -> Vec3x4 {
        let [x, y, z, _] = f32x4::transpose(which.map(|k| at.0[k as usize]));
        Vec3x4 { x, y, z }
    }

    fn put(self, at: &mut Places, which: [u32; 4]) {
        let places = f32x4::transpose([self.x, self.y, self.z, f32x4::ZERO]);
        for lane in 0..4 {
            at.0[which[lane] as usize] = places[lane];
        }
    }

    fn dot(self, other: Vec3x4) -> f32x4 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    fn cross(self, other: Vec3x4) -> Vec3x4 {
        Vec3x4 {
            x: self.y * other.z - other.y * self.z,
            y: self.z * other.x - other.z * self.x,
            z: self.x * other.y - other.x * self.y,
        }
    }

    /// `self` in the lanes where `skip` is set, and `moved` in the others.
    fn unless(self, skip: f32x4, moved: Vec3x4) -> Vec3x4 {
        Vec3x4 {
            x: skip.select(self.x, moved.x),
            y: skip.select(self.y, moved.y),
            z: skip.select(self.z, moved.z),
        }
    }
}

impl Add for Vec3x4 {
    type Output = Vec3x4;
    fn add(self, other: Vec3x4) -> Vec3x4 {
        Vec3x4 {
            x: self.x + other.x,
            y: self.y + other.y,
            z: self.z + other.z,
        }
    }
}

impl Sub for Vec3x4 {
    type Output = Vec3x4;
    fn sub(self, other: Vec3x4) -> Vec3x4 {
        Vec3x4 {
            x: self.x - other.x,
            y: self.y - other.y,
            z: self.z - other.z,
        }
    }
}

impl Mul<f32x4> for Vec3x4 {
    type Output = Vec3x4;
    fn mul(self, by: f32x4) -> Vec3x4 {
        Vec3x4 {
            x: self.x * by,
            y: self.y * by,
            z: self.z * by,
        }
    }
}

impl Div<f32x4> for Vec3x4 {
    type Output = Vec3x4;
    fn div(self, by: f32x4) -> Vec3x4 {
        Vec3x4 {
            x: self.x / by,
            y: self.y / by,
            z: self.z / by,
        }
    }
}

impl Neg for Vec3x4 {
    type Output = Vec3x4;
    fn neg(self) -> Vec3x4 {
        Vec3x4 {
            x: -self.x,
            y: -self.y,
            z: -self.z,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct EdgeFour {
    a: [u32; 4],
    b: [u32; 4],
    rest: f32x4,
    /// The weights of the two ends, summed.
    weight: f32x4,
    weight_a: f32x4,
    weight_b: f32x4,
}

/// The edges of a cloth in groups of four.
#[derive(Debug, Clone, Default)]
pub(super) struct Edges {
    fours: Vec<EdgeFour>,
}

impl Edges {
    pub(super) fn new(edges: &[Pair], weights: &[f32]) -> Edges {
        let ends: Vec<[u32; 2]> = edges.iter().map(|edge| [edge.a, edge.b]).collect();
        let fours = (in_fours(&ends, weights).into_iter())
            .map(|which| {
                let edges = which.map(|k| edges[k as usize]);
                let weight_a = edges.map(|edge| weights[edge.a as usize]);
                let weight_b = edges.map(|edge| weights[edge.b as usize]);
                EdgeFour {
                    a: edges.map(|edge| edge.a),
                    b: edges.map(|edge| edge.b),
                    rest: f32x4::new(edges.map(|edge| edge.rest)),
                    weight: f32x4::new(std::array::from_fn(|k| weight_a[k] + weight_b[k])),
                    weight_a: f32x4::new(weight_a),
                    weight_b: f32x4::new(weight_b),
                }
            })
            .collect();
        Edges { fours }
    }

    /// `super::keep_distance` for every edge.
    pub(super) fn keep_distance(&self, positions: &mut Places, alpha: f32) {
        let alpha = f32x4::splat(alpha);
        for four in &self.fours {
            let (a, b) = (Vec3x4::of(positions, four.a), Vec3x4::of(positions, four.b));
            let between = b - a;
            let length = between.dot(between).sqrt();
            let skip = length.simd_lt(f32x4::splat(1e-9));
            let way = between / length;
            let lambda = -(length - four.rest) / (four.weight + alpha);
            a.unless(skip, a - way * (lambda * four.weight_a))
                .put(positions, four.a);
            b.unless(skip, b + way * (lambda * four.weight_b))
                .put(positions, four.b);
        }
    }

    /// Takes away the share `damped` of the speed at which each edge
    /// changes its length, over the substep that started at `previous`.
    pub(super) fn damp(&self, positions: &mut Places, previous: &Places, damped: f32) {
        let damped = f32x4::splat(damped);
        for four in &self.fours {
            let (a, b) = (Vec3x4::of(positions, four.a), Vec3x4::of(positions, four.b));
            let between = b - a;
            let shrink = f32x4::ONE / between.dot(between).sqrt();
            let skip = !(shrink.simd_gt(f32x4::ZERO) & shrink.simd_lt(f32x4::splat(f32::INFINITY)));
            let way = between * shrink;
            let moved_a = a - Vec3x4::of(previous, four.a);
            let moved_b = b - Vec3x4::of(previous, four.b);
            let apart = (moved_b - moved_a).dot(way) * damped / four.weight;
            a.unless(skip, a + way * (apart * four.weight_a))
                .put(positions, four.a);
            b.unless(skip, b - way * (apart * four.weight_b))
                .put(positions, four.b);
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct FoldFour {
    /// The particles of each corner of `Hinge::corners`, by lane.
    corners: [[u32; 4]; 4],
    weights: [f32x4; 4],
    rest: f32x4,
    shape: f32x4,
    /// `Hinge::damping`, or 0 for a fold that has none.
    damping: f32x4,
    /// How many of the lanes hold a fold of their own.
    folds: usize,
}

/// The folds of a cloth in groups of four.
#[derive(Debug, Clone, Default)]
pub(super) struct Folds {
    fours: Vec<FoldFour>,
}

impl Folds {
    pub(super) fn new(bends: &[Hinge], weights: &[f32]) -> Folds {
        let corners: Vec<[u32; 4]> = bends.iter().map(|hinge| hinge.corners).collect();
        let fours = (in_fours(&corners, weights).into_iter())
            .map(|which| {
                let hinges = which.map(|k| bends[k as usize]);
                let corner = |k: usize| hinges.map(|hinge| hinge.corners[k]);
                FoldFour {
                    corners: std::array::from_fn(corner),
                    weights: std::array::from_fn(|k| {
                        f32x4::new(corner(k).map(|particle| weights[particle as usize]))
                    }),
                    rest: f32x4::new(hinges.map(|hinge| hinge.rest)),
                    shape: f32x4::new(hinges.map(|hinge| hinge.shape)),
                    damping: f32x4::new(hinges.map(|hinge| hinge.damping.max(0.0))),
                    folds: 1 + (1..4).filter(|&lane| which[lane] != which[0]).count(),
                }
            })
            .collect();
        Folds { fours }
    }

    /// The XPBD constraint that keeps each fold at its rest angle, with
    /// `alpha` the compliance over the time `h` of the substep squared. A
    /// fold past a half turn is measured the short way round.
    pub(super) fn keep_fold(
        &self,
        (positions, previous): (&mut Places, &Places),
        alpha: f32,
        h: f32,
    ) {
        let (alpha, h) = (f32x4::splat(alpha), f32x4::splat(h));
        for four in &self.fours {
            let at = four.corners.map(|which| Vec3x4::of(positions, which));
            let [a, b, c, d] = at;
            let edge = b - a;
            let length = edge.dot(edge).sqrt();
            let (one, other) = (edge.cross(c - a), (d - a).cross(edge));
            let (one_squared, other_squared) = (one.dot(one), other.dot(other));
            let thin = f32x4::splat(THIN) * length * length;
            let thin = thin * thin;
            let skip = length.simd_lt(f32x4::splat(1e-9))
                | one_squared.simd_lt(thin)
                | other_squared.simd_lt(thin);
            let along = edge / length;
            let angle = angles(one.cross(other).dot(along), one.dot(other), four.folds);
            let error = angle - four.rest;
            let error = (error.simd_gt(f32x4::splat(PI))).select(
                error - f32x4::splat(TAU),
                (error.simd_lt(f32x4::splat(-PI))).select(error + f32x4::splat(TAU), error),
            );
            let (one, other) = (one / one_squared, other / other_squared);
            let gradients = [
                -(one * (c - b).dot(along) + other * (d - b).dot(along)),
                one * (c - a).dot(along) + other * (d - a).dot(along),
                -one * length,
                -other * length,
            ];
            let [w0, w1, w2, w3] = four.weights;
            let [g0, g1, g2, g3] = gradients;
            let sum = w0 * g0.dot(g0) + w1 * g1.dot(g1) + w2 * g2.dot(g2) + w3 * g3.dot(g3);
            let alpha = alpha / four.shape;
            let gamma = alpha * (four.damping * h);
            let was = four.corners.map(|which| Vec3x4::of(previous, which));
            let moved =
                g0.dot(a - was[0]) + g1.dot(b - was[1]) + g2.dot(c - was[2]) + g3.dot(d - was[3]);
            let lambda = -(error + gamma * moved) / ((f32x4::ONE + gamma) * sum + alpha);
            for k in 0..4 {
                at[k]
                    .unless(skip, at[k] + gradients[k] * (lambda * four.weights[k]))
                    .put(positions, four.corners[k]);
            }
        }
    }
}

/// `sine.atan2(cosine)` in the first `lanes` lanes, and the first lane's
/// angle in the others.
fn angles(sine: f32x4, cosine: f32x4, lanes: usize) -> f32x4 {
    let (sine, cosine) = (sine.to_array(), cosine.to_array());
    let mut angle = [sine[0].atan2(cosine[0]); 4];
    for lane in 1..lanes {
        angle[lane] = sine[lane].atan2(cosine[lane]);
    }
    f32x4::new(angle)
}

/// Four of the boxes that are open at a sweep's place. A lane that holds no
/// box has its low and high corners at infinity, so it meets nothing and
/// never ends.
#[derive(Debug, Clone, Copy)]
struct OpenFour {
    low: [f32x4; 3],
    high: [f32x4; 3],
    /// The two ends of each box's edge.
    ends: [u32x4; 2],
    /// Whether each box's edge keeps apart from the others, in every bit.
    keeps: u32x4,
    edge: [u32; 4],
}

impl OpenFour {
    const EMPTY: OpenFour = OpenFour {
        low: [f32x4::splat(f32::INFINITY); 3],
        high: [f32x4::splat(f32::INFINITY); 3],
        ends: [u32x4::splat(u32::MAX); 2],
        keeps: u32x4::splat(0),
        edge: [0; 4],
    };

    fn lane(&self, lane: usize) -> OpenBox {
        OpenBox {
            edge: self.edge[lane],
            keeps: self.keeps.to_array()[lane] != 0,
            low: Vec3::from_array(self.low.map(|axis| axis.to_array()[lane])),
            high: Vec3::from_array(self.high.map(|axis| axis.to_array()[lane])),
            ends: self.ends.map(|end| end.to_array()[lane]),
        }
    }

    fn set(&mut self, lane: usize, open: OpenBox) {
        for axis in 0..3 {
            self.low[axis].as_mut_array()[lane] = open.low[axis];
            self.high[axis].as_mut_array()[lane] = open.high[axis];
        }
        for end in 0..2 {
            self.ends[end].as_mut_array()[lane] = open.ends[end];
        }
        self.keeps.as_mut_array()[lane] = if open.keeps { u32::MAX } else { 0 };
        self.edge[lane] = open.edge;
    }

    fn empty(&mut self, lane: usize) {
        for axis in 0..3 {
            self.low[axis].as_mut_array()[lane] = f32::INFINITY;
            self.high[axis].as_mut_array()[lane] = f32::INFINITY;
        }
        for end in 0..2 {
            self.ends[end].as_mut_array()[lane] = u32::MAX;
        }
        self.keeps.as_mut_array()[lane] = 0;
    }
}

/// An edge's box in a sweep: the edge, whether it keeps apart from the
/// others, the box's corners and the edge's two ends.
#[derive(Debug, Clone, Copy)]
pub(super) struct OpenBox {
    pub(super) edge: u32,
    pub(super) keeps: bool,
    pub(super) low: Vec3,
    pub(super) high: Vec3,
    pub(super) ends: [u32; 2],
}

/// The boxes that are open at a sweep's place, four to a group.
#[derive(Debug, Clone, Default)]
pub(super) struct Open {
    fours: Vec<OpenFour>,
    boxes: usize,
}

impl Open {
    pub(super) fn clear(&mut self) {
        self.fours.clear();
        self.boxes = 0;
    }

    pub(super) fn len(&self) -> usize {
        self.boxes
    }

    /// Drops the open boxes that end before `new` starts along the axis
    /// `along`. Each one left that meets `new`, where one of the two edges
    /// keeps apart and the two share no end, is written to `found` from
    /// `count` on as the pair of the two edges, the lower first. Then opens
    /// `new`. Returns the count after the pairs written. `found` holds at
    /// least four more places than `count` and the open boxes.
    pub(super) fn meet(
        &mut self,
        along: usize,
        new: OpenBox,
        found: &mut [(u32, u32)],
        mut count: usize,
    ) -> usize {
        let low = new.low.to_array().map(f32x4::splat);
        let high = new.high.to_array().map(f32x4::splat);
        let ends = new.ends.map(u32x4::splat);
        let keeps = u32x4::splat(if new.keeps { u32::MAX } else { 0 });
        let mut four = 0;
        while four * 4 < self.boxes {
            let open = &self.fours[four];
            let reaches = low[along].simd_le(open.high[along]);
            if !reaches.all() {
                let ended = !reaches.to_bitmask();
                for lane in (0..4).rev().filter(|lane| ended >> lane & 1 != 0) {
                    self.remove(four * 4 + lane);
                }
                continue;
            }
            let meets = low[0].simd_le(open.high[0])
                & low[1].simd_le(open.high[1])
                & low[2].simd_le(open.high[2])
                & open.low[0].simd_le(high[0])
                & open.low[1].simd_le(high[1])
                & open.low[2].simd_le(high[2]);
            let joined = open.ends[0].simd_eq(ends[0])
                | open.ends[0].simd_eq(ends[1])
                | open.ends[1].simd_eq(ends[0])
                | open.ends[1].simd_eq(ends[1]);
            let meets: u32x4 = wide::bytemuck::cast(meets);
            let pairs = (meets & !joined & (keeps | open.keeps)).to_bitmask();
            // One open box in four meets the new one, which the processor
            // cannot guess. So every lane's pair is written, and only a
            // pair that meets is kept.
            for lane in 0..4 {
                let other = open.edge[lane];
                found[count] = (new.edge.min(other), new.edge.max(other));
                count += (pairs >> lane & 1) as usize;
            }
            four += 1;
        }
        if self.boxes == self.fours.len() * 4 {
            self.fours.push(OpenFour::EMPTY);
        }
        self.fours[self.boxes / 4].set(self.boxes % 4, new);
        self.boxes += 1;
        count
    }

    /// Puts the last box in the place of the box at `index`.
    fn remove(&mut self, index: usize) {
        let last = self.boxes - 1;
        let moved = self.fours[last / 4].lane(last % 4);
        self.fours[last / 4].empty(last % 4);
        if index != last {
            self.fours[index / 4].set(index % 4, moved);
        }
        self.boxes = last;
    }
}
