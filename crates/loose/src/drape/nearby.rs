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
use super::skin::{Field, at_least, dot};
use super::solve::{AWAY, Facing, NEAR};
use crate::Frame;

/// How much farther away skin seems that faces the other way, in square metres.
const TURNED: f32 = 0.05;

/// Close to the skin, the boxes are not good enough, in metres.
const ROUGH: f32 = 0.015;

/// The most rows of four groups that a limb can have.
const ROWS: usize = 16;

/// What the search tells about the skin of a limb next to a sample.
pub(super) enum Look {
    /// All of it is at least this far away, and this is the point of it that tells that.
    Apart(u16, f32),
    /// The nearest point of it.
    Near(u16),
}

/// What a guide point knows about the skin of a limb around its cloth.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Room {
    /// All of it is at least this far away.
    pub gap: f32,
    /// The rows of boxes with a group that is closer than `NEAR`, one bit for each.
    pub rows: u32,
}

/// A vector four times.
#[inline]
fn same(v: Vec3A) -> [f32x4; 3] {
    [v.x, v.y, v.z].map(f32x4::splat)
}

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
            assert!(
                out.of_limb[limb].len() <= ROWS,
                "the skin has too many groups"
            );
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

    /// Takes the points of a group in this step. `turn` tells how the group turned since rest.
    /// `carry` works out the places and the normals of a row of four points, and `tell` gets
    /// them with their numbers and with the way that they went in this step. When the group was
    /// far away until now, `was` is false and that way is not known.
    #[inline]
    pub(super) fn put(
        &mut self,
        g: usize,
        turn: Mat3A,
        was: bool,
        carry: impl Fn(usize) -> ([f32x4; 3], [f32x4; 3]),
        mut tell: impl FnMut(&[u16; 4], [[f32x4; 3]; 3]),
    ) {
        let kept = f32x4::splat(if was { 1.0 } else { 0.0 });
        let axes = [turn.x_axis, turn.y_axis, turn.z_axis];
        let along = axes.map(|axis| [axis.x, axis.y, axis.z].map(f32x4::splat));
        let mut low = [f32x4::splat(f32::MAX); 3];
        let mut high = [f32x4::splat(f32::MIN); 3];
        for at in self.of_group[g].clone() {
            let row = &mut self.points[at];
            let before = row.place;
            (row.place, row.normal) = carry(at);
            let slid = std::array::from_fn(|k| (row.place[k] - before[k]) * kept);
            tell(&row.ids, [row.place, row.normal, slid]);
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
            for (lanes, part) in own.axes[axis].iter_mut().zip(axes[axis].to_array()) {
                lanes[lane] = part;
            }
        }
    }

    /// Notes how far the middle of a group moved in this step.
    pub(super) fn slide(&mut self, g: usize, slid: Vec3A) {
        let (row, lane) = self.slot[g];
        for axis in 0..3 {
            self.boxes[row].slid[axis][lane] = slid[axis];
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

    /// Moves the points through the world with the body, as in a teleport.
    pub(super) fn bring(&mut self, way: Frame) {
        let turn = Mat3A::from_quat(way.rotation);
        let axes = [turn.row(0), turn.row(1), turn.row(2)].map(same);
        let to = same(way.translation.into());
        for row in &mut self.points {
            if row.place[0].to_array()[0] < 0.5 * AWAY {
                let place = row.place;
                row.place = std::array::from_fn(|k| dot(axes[k], place) + to[k]);
            }
        }
    }

    /// Leaves out all groups.
    pub(super) fn clear(&mut self) {
        (0..self.slot.len()).for_each(|g| self.leave(g));
    }

    /// The row of boxes of a limb that holds a group.
    pub(super) fn row(&self, g: usize, limb: usize) -> usize {
        self.slot[g].0 - self.of_limb[limb].start
    }

    /// The skin of a limb next to a sample that went from `was` to `p`. The sample may have come
    /// closer than `least` to the limb on its way, and then the nearest point is searched from
    /// `seed` on. Otherwise the boxes tell enough. Only the boxes in `near_rows` are closer than
    /// `NEAR` to the cloth there, one bit for each row.
    pub(super) fn look(
        &self,
        (limb, near_rows): (usize, u32),
        (was, p): (Vec3A, Vec3A),
        least: f32,
        (skin, slid, reach): (&Field, &[Vec3A], &[f32]),
        seed: u16,
    ) -> Look {
        let (path, at) = (same(p - was), same(p));
        let first = self.of_limb[limb].start;
        let mut known = [f32x4::splat(AWAY); ROWS];
        let (mut best, mut clear) = (seed, NEAR);
        let mut near = false;
        let mut left = near_rows;
        while left != 0 {
            let slot = left.trailing_zeros() as usize;
            left &= left - 1;
            let own = &self.boxes[first + slot];
            known[slot] = own.far_squared(at);
            let clears = known[slot].sqrt() - f32x4::new(own.reach) * f32x4::splat(0.5);
            // Only the way against the skin counts. In a flip, the cloth and the body move
            // together, and much faster than against each other.
            let way: [f32x4; 3] = std::array::from_fn(|k| path[k] - f32x4::new(own.slid[k]));
            let went = dot(way, way).sqrt().fast_max(f32x4::splat(ROUGH));
            near |= clears.simd_lt(f32x4::splat(least) + went).any();
            if clears.simd_lt(f32x4::splat(clear)).any() {
                for (far, point) in clears.to_array().into_iter().zip(self.middle[first + slot]) {
                    if far < clear {
                        (clear, best) = (far, point);
                    }
                }
            }
        }
        if near {
            let point = self.closest((limb, near_rows), Some(&known), seed, at);
            let k = usize::from(point);
            let gap = p - skin.place[k];
            let went = (p - was).distance(slid[k]);
            let far = at_least(gap.length(), reach[k]);
            // The nearest skin of all tells enough when even that is too far away.
            if far > least + went && gap.dot(skin.normal[k]) > 0.0 {
                return Look::Apart(point, far);
            }
            return Look::Near(point);
        }
        Look::Apart(best, clear)
    }

    /// The point of a limb's skin that is nearest to a place. The search starts in the group of
    /// `seed`, and this is the answer when no skin is near.
    #[inline]
    pub(super) fn next_to(&self, near: (usize, u32), seed: u16, p: Vec3A) -> u16 {
        self.closest(near, None, seed, same(p))
    }

    /// Does this. The squares of the distances from the boxes may be `known`.
    #[inline]
    fn closest(
        &self,
        (limb, mut rows): (usize, u32),
        known: Option<&[f32x4; ROWS]>,
        seed: u16,
        at: [f32x4; 3],
    ) -> u16 {
        let (mut best, mut cost) = (seed, f32::MAX);
        let mut look = |g: usize| {
            for row in &self.points[self.of_group[g].clone()] {
                let gap: [f32x4; 3] = std::array::from_fn(|k| row.place[k] - at[k]);
                let own = dot(gap, gap);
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
        let mut most = look(first);
        while rows != 0 {
            let slot = rows.trailing_zeros() as usize;
            rows &= rows - 1;
            let row = self.of_limb[limb].start + slot;
            let far = known.map_or_else(|| self.boxes[row].far_squared(at), |known| known[slot]);
            if far.simd_ge(f32x4::splat(most)).all() {
                continue;
            }
            for (lane, far) in far.to_array().into_iter().enumerate() {
                if far < most {
                    let g = usize::from(self.group[usize::from(self.middle[row][lane])]);
                    if g != first {
                        most = look(g);
                    }
                }
            }
        }
        best
    }

    /// How far away a point of the skin seems to `nearest`. All skin that faces the right side
    /// is at least this far away when the point is the nearest one. This needs no hem.
    pub(super) fn seems(&self, side: Facing, skin: &Field, point: u16, p: Vec3A) -> f32 {
        let k = usize::from(point);
        let wrong = (side.least - skin.normal[k].dot(side.way)).max(0.0);
        (p.distance_squared(skin.place[k]) + wrong * TURNED).sqrt()
    }

    /// As `next_to`, but skin that faces the wrong side seems farther away.
    pub(super) fn nearest(
        &self,
        (limb, mut rows): (usize, u32),
        side: Facing,
        seed: u16,
        p: Vec3A,
    ) -> u16 {
        let (at, way) = (same(p), same(side.way));
        let [least, hem, top] = [side.least, side.hem, side.top].map(f32x4::splat);
        let (mut best, mut cost) = (seed, f32::MAX);
        let mut look = |g: Range<usize>| {
            for row in &self.points[g] {
                let gap: [f32x4; 3] = std::array::from_fn(|k| row.place[k] - at[k]);
                let wrong = (least - dot(row.normal, way)).fast_max(f32x4::ZERO);
                let counts = row.high.simd_ge(hem) & row.high.simd_lt(top);
                let wrong = counts.select(wrong, f32x4::ZERO);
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
        while rows != 0 {
            let row = self.of_limb[limb].start + rows.trailing_zeros() as usize;
            rows &= rows - 1;
            let far = self.boxes[row].far_squared(at);
            if far.simd_ge(f32x4::splat(most)).all() {
                continue;
            }
            for (lane, far) in far.to_array().into_iter().enumerate() {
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
