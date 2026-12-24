//! The search for the skin next to a place.
//!
//! The points of the skin lie in groups of about 25. A group is wide and flat, and it has a box
//! that turns with the skin, which tells how far away the group is at least. Only the groups
//! that may matter are looked at, and then every one of their points is tested. Four boxes and
//! four points at a time are tested side by side.

use std::ops::Range;

use glam::{Mat3A, Vec3A};
use wide::f32x4;

use super::cut::{LIMBS, Skin};
use super::skin::{Field, dot, four};
use super::solve::{AWAY, Facing, NEAR};

/// How much farther away skin seems that faces the other way, in square metres.
const TURNED: f32 = 0.05;

/// Four groups: the box around each of them in this step.
#[derive(Debug, Clone, Copy)]
struct Boxes {
    middle: [[f32; 4]; 3],
    /// The axes of the box, and half of its size along each of them.
    axes: [[[f32; 4]; 3]; 3],
    half: [[f32; 4]; 3],
    /// How far the middle point of the group moved in this step.
    slid: [[f32; 4]; 3],
    /// How far the points of the group are apart.
    reach: [f32; 4],
}

impl Boxes {
    /// Boxes that lie very far away.
    const NONE: Boxes = Boxes {
        middle: [[AWAY; 4]; 3],
        axes: [
            [[1.0; 4], [0.0; 4], [0.0; 4]],
            [[0.0; 4], [1.0; 4], [0.0; 4]],
            [[0.0; 4], [0.0; 4], [1.0; 4]],
        ],
        half: [[0.0; 4]; 3],
        slid: [[0.0; 4]; 3],
        reach: [0.0; 4],
    };

    /// The squares of the distances between a place and the boxes.
    #[inline]
    fn far_squared(&self, p: [f32x4; 3]) -> f32x4 {
        let way: [f32x4; 3] = std::array::from_fn(|k| p[k] - f32x4::new(self.middle[k]));
        let out: [f32x4; 3] = std::array::from_fn(|axis| {
            let along = dot(way, self.axes[axis].map(f32x4::new)).abs();
            (along - f32x4::new(self.half[axis])).fast_max(f32x4::ZERO)
        });
        dot(out, out)
    }
}

/// Four points of the same group.
#[derive(Debug, Clone, Copy)]
struct Points {
    ids: [u16; 4],
    place: [f32x4; 3],
    normal: [f32x4; 3],
    /// Their heights at rest.
    high: f32x4,
}

/// The skin of the body, ready for the search.
#[derive(Debug, Clone)]
pub(super) struct Nearby {
    boxes: Vec<Boxes>,
    /// The boxes of each limb, and the place of each group in them.
    of_limb: [Range<usize>; LIMBS],
    slot: Vec<(usize, usize)>,
    /// The middle point of each group.
    middle: Vec<[u16; 4]>,
    points: Vec<Points>,
    of_group: Vec<Range<usize>>,
    group: Vec<u16>,
}

impl Nearby {
    /// `rest` has the places of the skin at rest.
    pub(super) fn new(skin: &Skin, rest: &[Vec3A]) -> Nearby {
        let mut out = Nearby {
            boxes: Vec::new(),
            of_limb: std::array::from_fn(|_| 0..0),
            slot: vec![(0, 0); skin.groups.len()],
            middle: Vec::new(),
            points: Vec::new(),
            of_group: Vec::new(),
            group: skin.group.clone(),
        };
        for (limb, groups) in skin.of_limb.iter().enumerate() {
            let first = out.boxes.len();
            for (at, g) in groups.clone().enumerate() {
                let (row, lane) = (first + at / 4, at % 4);
                if lane == 0 {
                    out.boxes.push(Boxes::NONE);
                    out.middle.push([skin.groups[g].0; 4]);
                }
                let middle = skin.groups[g].0;
                out.slot[g] = (row, lane);
                out.middle[row][lane] = middle;
                out.boxes[row].reach[lane] = skin.reach[usize::from(middle)];
            }
            out.of_limb[limb] = first..out.boxes.len();
        }
        for (_, all) in &skin.groups {
            let first = out.points.len();
            for four in all.chunks(4) {
                // The last point fills up a row with fewer than four of them.
                let ids = std::array::from_fn(|k| four[k.min(four.len() - 1)]);
                out.points.push(Points {
                    ids,
                    place: [f32x4::splat(AWAY); 3],
                    normal: [f32x4::ZERO; 3],
                    high: f32x4::new(ids.map(|k| rest[usize::from(k)].z)),
                });
            }
            out.of_group.push(first..out.points.len());
        }
        out
    }

    /// Takes the points of a group from `skin`. `turn` tells how the group turned since rest,
    /// and `slid` how far its middle moved in this step.
    pub(super) fn put(&mut self, g: usize, skin: &Field, turn: Mat3A, slid: Vec3A) {
        let axes = [turn.x_axis, turn.y_axis, turn.z_axis];
        let along = axes.map(|axis| [axis.x, axis.y, axis.z].map(f32x4::splat));
        let mut low = [f32x4::splat(f32::MAX); 3];
        let mut high = [f32x4::splat(f32::MIN); 3];
        for row in &mut self.points[self.of_group[g].clone()] {
            row.place = four(&skin.place, &row.ids, Vec3A::splat(AWAY));
            row.normal = four(&skin.normal, &row.ids, Vec3A::ZERO);
            for axis in 0..3 {
                let at = dot(row.place, along[axis]);
                low[axis] = low[axis].fast_min(at);
                high[axis] = high[axis].fast_max(at);
            }
        }
        let low = low.map(|v| v.to_array().into_iter().fold(f32::MAX, f32::min));
        let high = high.map(|v| v.to_array().into_iter().fold(f32::MIN, f32::max));
        let (row, lane) = self.slot[g];
        let own = &mut self.boxes[row];
        let middle: Vec3A = (0..3)
            .map(|axis| axes[axis] * (0.5 * (low[axis] + high[axis])))
            .sum();
        for axis in 0..3 {
            own.middle[axis][lane] = middle[axis];
            own.half[axis][lane] = 0.5 * (high[axis] - low[axis]);
            own.slid[axis][lane] = slid[axis];
            for k in 0..3 {
                own.axes[axis][k][lane] = axes[axis][k];
            }
        }
    }

    /// Leaves out a group that is far from all cloth.
    pub(super) fn leave(&mut self, g: usize) {
        let (row, lane) = self.slot[g];
        for axis in 0..3 {
            self.boxes[row].middle[axis][lane] = AWAY;
            self.boxes[row].slid[axis][lane] = 0.0;
        }
        for row in &mut self.points[self.of_group[g].clone()] {
            row.place = [f32x4::splat(AWAY); 3];
        }
    }

    /// Leaves out all groups.
    pub(super) fn clear(&mut self) {
        (0..self.slot.len()).for_each(|g| self.leave(g));
    }

    /// The least distance that a sample can have from the skin of a limb, and the point of
    /// this skin that tells it. None when the sample may have come closer than `least` to the
    /// limb on its way from `was` to `p`.
    pub(super) fn apart(
        &self,
        limb: usize,
        (was, p): (Vec3A, Vec3A),
        least: f32,
    ) -> Option<(u16, f32)> {
        /// Close to the skin, the boxes are not good enough, in metres.
        const ROUGH: f32 = 0.015;
        let same = |v: Vec3A| [v.x, v.y, v.z].map(f32x4::splat);
        let (path, p) = (same(p - was), same(p));
        let (least, rough) = (f32x4::splat(least), f32x4::splat(ROUGH));
        let mut best = None;
        let mut clear = f32::MAX;
        for row in self.of_limb[limb].clone() {
            let own = &self.boxes[row];
            let far = own.far_squared(p).sqrt() - f32x4::new(own.reach) * f32x4::splat(0.5);
            // Only the way against the skin counts. In a flip, the cloth and the body move
            // together, and much faster than against each other.
            let way: [f32x4; 3] = std::array::from_fn(|k| path[k] - f32x4::new(own.slid[k]));
            let went = dot(way, way).sqrt();
            if far.simd_lt(least + went.fast_max(rough)).any() {
                return None;
            }
            for (lane, far) in far.to_array().into_iter().enumerate() {
                if far < clear && far < 0.5 * AWAY {
                    (clear, best) = (far, Some(self.middle[row][lane]));
                }
            }
        }
        best.map(|point| (point, clear))
    }

    /// The point of a limb's skin that is nearest to a place. Skin that faces the wrong side
    /// seems farther away. The search starts in the group of `seed`, and this is the answer
    /// when no skin is near.
    pub(super) fn nearest(&self, limb: usize, side: Facing, seed: u16, p: Vec3A) -> u16 {
        let same = |v: Vec3A| [v.x, v.y, v.z].map(f32x4::splat);
        let (at, way) = (same(p), same(side.way));
        let (least, hem) = (f32x4::splat(side.least), f32x4::splat(side.hem));
        let (mut best, mut cost) = (seed, f32::MAX);
        let mut look = |g: Range<usize>| {
            for row in &self.points[g] {
                let gap: [f32x4; 3] = std::array::from_fn(|k| row.place[k] - at[k]);
                let wrong = (least - dot(row.normal, way)).fast_max(f32x4::ZERO);
                let wrong = row.high.simd_ge(hem).select(wrong, f32x4::ZERO);
                let own = dot(gap, gap) + wrong * f32x4::splat(TURNED);
                if own.simd_lt(f32x4::splat(cost)).any() {
                    for (own, k) in own.to_array().into_iter().zip(row.ids) {
                        if own < cost {
                            (cost, best) = (own, k);
                        }
                    }
                }
            }
            cost.min(NEAR * NEAR)
        };
        let first = usize::from(self.group[usize::from(seed)]);
        let mut most = look(self.of_group[first].clone());
        let limb = self.of_limb[limb].clone();
        for row in limb {
            let far = self.boxes[row].far_squared(at).to_array();
            for (lane, far) in far.into_iter().enumerate() {
                if far < most {
                    let g = usize::from(self.group[usize::from(self.middle[row][lane])]);
                    if g != first {
                        most = look(self.of_group[g].clone());
                    }
                }
            }
        }
        best
    }
}
