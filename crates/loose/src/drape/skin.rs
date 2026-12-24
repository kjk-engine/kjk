//! Points on bones, and the smooth surface through a few points that stand
//! for a body or for a layer of cloth.

use glam::{Affine3A, Mat3A, Vec3, Vec3A};
use wide::f32x4;

use super::cut::{NONE, PATCH};
use super::solve::{AWAY, NEAR};

/// Which bones carry each point of a list. The strongest bone comes first.
#[derive(Debug, Clone, Default)]
pub(super) struct Loads {
    bones: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
}

impl Loads {
    pub(super) fn len(&self) -> usize {
        self.bones.len()
    }

    /// Adds a point. `slot` tells the bone that a node is.
    pub(super) fn push(&mut self, slot: &[u16], joints: &[u32; 4], weights: &[f32; 4]) {
        let mut order = [0, 1, 2, 3];
        order.sort_by(|&a: &usize, &b| weights[b].total_cmp(&weights[a]));
        let sum: f32 = weights.iter().sum::<f32>().max(1e-9);
        self.weights.push(order.map(|k| weights[k] / sum));
        self.bones.push(order.map(|k| {
            let bone = slot.get(joints[k] as usize).copied().unwrap_or(NONE);
            if weights[k] > 0.0 && bone != NONE {
                bone
            } else {
                0
            }
        }));
    }

    /// Where the bones carry the point `k` with the normal `n`. This takes all four bones,
    /// because a question about each of them takes longer.
    #[inline]
    pub(super) fn carry(&self, k: usize, bones: &[Affine3A], p: Vec3A, n: Vec3A) -> (Vec3A, Vec3A) {
        let w = self.weights[k];
        let [a, b, c, d] = self.bones[k].map(|bone| &bones[usize::from(bone)]);
        let sum = |get: fn(&Affine3A) -> Vec3A| {
            (get(a) * w[0] + get(b) * w[1]) + (get(c) * w[2] + get(d) * w[3])
        };
        let turn = Mat3A::from_cols(
            sum(|m| m.matrix3.x_axis),
            sum(|m| m.matrix3.y_axis),
            sum(|m| m.matrix3.z_axis),
        );
        (turn * p + sum(|m| m.translation), turn * n)
    }

    /// The matrix that carries the point `k`.
    #[inline]
    pub(super) fn matrix(&self, k: usize, bones: &[Affine3A]) -> Affine3A {
        let (ids, weights) = (&self.bones[k], &self.weights[k]);
        let first = &bones[usize::from(ids[0])];
        if weights[0] > 0.9995 {
            return *first;
        }
        let mut out = scaled(first, weights[0]);
        for slot in 1..4 {
            let w = weights[slot];
            if w <= 0.0 {
                break;
            }
            add(&mut out, &bones[usize::from(ids[slot])], w);
        }
        out
    }
}

#[inline]
pub(super) fn scaled(m: &Affine3A, w: f32) -> Affine3A {
    let mut out = *m;
    out.matrix3.x_axis *= w;
    out.matrix3.y_axis *= w;
    out.matrix3.z_axis *= w;
    out.translation *= w;
    out
}

#[inline]
pub(super) fn add(out: &mut Affine3A, m: &Affine3A, w: f32) {
    out.matrix3.x_axis += m.matrix3.x_axis * w;
    out.matrix3.y_axis += m.matrix3.y_axis * w;
    out.matrix3.z_axis += m.matrix3.z_axis * w;
    out.translation += m.translation * w;
}

/// Points with normals that a smooth surface goes through.
#[derive(Debug, Clone, Default)]
pub(super) struct Field {
    pub place: Vec<Vec3A>,
    pub normal: Vec<Vec3A>,
    /// The group of each point, and the turn that brings each group back to how it lay at
    /// rest. Cloth has a single group that never turns.
    pub group: Vec<u16>,
    pub back: Vec<Mat3A>,
}

/// As `Patch::measure`, for a single question. `patch` names the points of the
/// surface around the nearest one, and `reach` is the width of the area that
/// counts.
#[inline]
pub(super) fn measure(field: &Field, patch: &[u16; PATCH], reach: f32, p: Vec3A) -> (f32, Vec3A) {
    let (far, normal, _) = Patch::of(field, patch, reach).measure(p);
    (far, normal)
}

/// The points of a patch side by side, for many questions about the same
/// place.
pub(super) struct Patch {
    /// Four points in each entry, as their x, y and z.
    place: [[f32x4; 3]; PATCH / 4],
    normal: [[f32x4; 3]; PATCH / 4],
    share: f32,
}

/// Four vectors as their x, y and z.
#[inline]
pub(super) fn four(list: &[Vec3A], ids: &[u16], none: Vec3A) -> [f32x4; 3] {
    let get = |k: usize| {
        let v = list.get(usize::from(ids[k])).copied().unwrap_or(none);
        f32x4::new(v.extend(0.0).to_array())
    };
    let [x, y, z, _] = f32x4::transpose([get(0), get(1), get(2), get(3)]);
    [x, y, z]
}

/// The squares of the distances from a place to eight points of a list. A point that is
/// missing lies very far away.
#[inline]
pub(super) fn far_squared(place: &[Vec3A], ids: &[u16; 8], p: Vec3A) -> [f32; 8] {
    let at = [p.x, p.y, p.z].map(f32x4::splat);
    let row = |ids: &[u16]| {
        let [x, y, z] = four(place, ids, Vec3A::splat(AWAY));
        let way = [x - at[0], y - at[1], z - at[2]];
        dot(way, way).to_array()
    };
    let ([a, b, c, d], [e, f, g, h]) = (row(&ids[..4]), row(&ids[4..]));
    [a, b, c, d, e, f, g, h]
}

#[inline]
pub(super) fn dot(a: [f32x4; 3], b: [f32x4; 3]) -> f32x4 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Patch {
    #[inline]
    pub(super) fn of(field: &Field, patch: &[u16; PATCH], reach: f32) -> Patch {
        let ids = |k: usize| &patch[4 * k..4 * k + 4];
        // A point that is missing lies so far away that it does not count.
        Patch {
            place: std::array::from_fn(|k| four(&field.place, ids(k), Vec3A::splat(AWAY))),
            normal: std::array::from_fn(|k| four(&field.normal, ids(k), Vec3A::ZERO)),
            share: 1.0 / (reach * reach),
        }
    }

    /// How far `p` lies outside of the surface, the way out, and how far beside the
    /// nearest point of the surface it lies. A point inside has a distance below 0.
    ///
    /// Each point of the surface tells how far `p` lies above its own plane.
    /// The mean of its normal and of the normal at `p` is used for this,
    /// because that is exact on a ball and not only on a plane. The nearer
    /// points count more, and the weights go smoothly to 0, so the surface
    /// has no steps.
    #[inline]
    pub(super) fn measure(&self, p: Vec3A) -> (f32, Vec3A, f32) {
        let at = [p.x, p.y, p.z].map(f32x4::splat);
        let way: [[f32x4; 3]; PATCH / 4] =
            std::array::from_fn(|k| std::array::from_fn(|axis| at[axis] - self.place[k][axis]));
        let far = way.map(|way| dot(way, way));
        let least = far
            .iter()
            .fold(f32x4::splat(f32::MAX), |a, b| a.fast_min(*b));
        let nearest = least.to_array().into_iter().fold(f32::MAX, f32::min);
        let least = f32x4::splat(nearest);
        let share = f32x4::splat(self.share);
        let (mut normal, mut middle) = ([f32x4::ZERO; 3], [f32x4::ZERO; 3]);
        let (mut height, mut sum) = (f32x4::ZERO, f32x4::ZERO);
        for k in 0..PATCH / 4 {
            let w = (f32x4::ONE - (far[k] - least) * share).fast_max(f32x4::ZERO);
            let w = w * w;
            for axis in 0..3 {
                normal[axis] += w * self.normal[k][axis];
                middle[axis] += w * way[k][axis];
            }
            height += w * dot(way[k], self.normal[k]);
            sum += w;
        }
        // The sums of the four parts.
        let whole = |v: [f32x4; 4]| {
            let [a, b, c, d] = f32x4::transpose(v);
            (a + b + c + d).to_array()
        };
        let [x, y, z, height] = whole([normal[0], normal[1], normal[2], height]);
        let [mx, my, mz, sum] = whole([middle[0], middle[1], middle[2], sum]);
        let normal = Vec3A::new(x, y, z).normalize_or(Vec3A::Z);
        let far = 0.5 * (height + normal.dot(Vec3A::new(mx, my, mz))) / sum.max(1e-9);
        (far, normal, (nearest - far * far).max(0.0).sqrt())
    }
}

/// The least distance between a place and a surface, when its closest point is `far` away.
/// `reach` tells how far the points of the surface are apart.
#[inline]
pub(super) fn at_least(far: f32, reach: f32) -> f32 {
    far - 0.5 * reach
}

/// A surface is looked for again when the sample moved this much against it, in metres,
/// or when its normal turned this much, in radians.
const SAME: f32 = 0.010;
const TURNED: f32 = 0.1;

/// What a sample knows about a surface without looking for it again.
#[derive(Debug, Clone, Copy)]
pub(super) enum Seen {
    /// It is farther away than the distance that was asked for.
    Away,
    /// The sample is this far above it, and this is the way out.
    At(f32, Vec3A),
    /// The two moved so far that the sample must look again.
    Lost,
}

/// The surface that a sample found. While the two hardly move against each other, this
/// still tells how far apart they are, and nothing has to be looked for.
///
/// All directions are those of the surface at rest. In a roll or a flip, the cloth and the
/// skin below it turn together, and the sample does not have to look again for that.
#[derive(Debug, Clone, Copy)]
pub(super) struct Found {
    /// The point of the surface next to the sample, or `NONE`, and its group.
    pub point: u16,
    group: u16,
    /// Whether the height above the surface is known, and not only `clear`.
    known: bool,
    /// How far the sample was above the surface, and the way out.
    far: f32,
    normal: Vec3,
    /// The way from the point to the sample at that time, and the normal of the point.
    way: Vec3,
    up: Vec3,
    /// The whole surface was at least this far away then. 0 when that is not known.
    pub clear: f32,
}

impl Found {
    pub(super) const NOTHING: Found = Found {
        point: NONE,
        group: 0,
        known: false,
        far: 0.0,
        normal: Vec3::ZERO,
        way: Vec3::ZERO,
        up: Vec3::ZERO,
        clear: 0.0,
    };

    pub(super) fn new(field: &Field, point: u16, p: Vec3A, (far, normal): (f32, Vec3A)) -> Found {
        let k = usize::from(point);
        let group = field.group.get(k).copied().unwrap_or(0);
        let back = field.back[usize::from(group)];
        Found {
            point,
            group,
            known: true,
            far,
            normal: (back * normal).into(),
            way: (back * (p - field.place[k])).into(),
            up: (back * field.normal[k]).into(),
            // Another part of the surface may be a little closer than the plane there.
            clear: if far < AWAY {
                (0.8 * far).clamp(0.0, 0.8 * NEAR)
            } else {
                0.0
            },
        }
    }

    /// A surface that is at least `clear` away from the sample at `p`.
    pub(super) fn away(field: &Field, point: u16, p: Vec3A, clear: f32) -> Found {
        Found {
            known: false,
            clear,
            ..Found::new(field, point, p, (0.0, Vec3A::ZERO))
        }
    }

    /// Whether the surface was away from the sample.
    pub(super) fn is_away(&self) -> bool {
        !self.known && self.clear > 0.0
    }

    /// What is still known when the sample is at `p` now. `most` is the distance that
    /// matters.
    #[inline]
    pub(super) fn seen(&self, field: &Field, p: Vec3A, most: f32) -> Seen {
        if self.point == NONE {
            return Seen::Lost;
        }
        let k = usize::from(self.point);
        let back = &field.back[usize::from(self.group)];
        // How the sample moved against the surface since then.
        let moved = *back * (p - field.place[k]) - Vec3A::from(self.way);
        let way = moved.length_squared();
        let left = self.clear - most;
        let (away, at) = (
            left > 0.0 && way < left * left,
            self.known && way < SAME * SAME,
        );
        if !away && !at {
            return Seen::Lost;
        }
        // How the normal changed.
        let turn = *back * field.normal[k] - Vec3A::from(self.up);
        let angle = turn.length_squared();
        if away && left - self.clear * angle.sqrt() > way.sqrt() {
            Seen::Away
        } else if at && angle < TURNED * TURNED {
            let normal = Vec3A::from(self.normal);
            Seen::At(self.far + moved.dot(normal), back.transpose() * normal)
        } else {
            Seen::Lost
        }
    }

    /// The way out of the surface that was found, turned with the surface. None when no
    /// surface is known.
    #[inline]
    pub(super) fn way_out(&self, field: &Field) -> Option<Vec3A> {
        (self.known && self.point != NONE)
            .then(|| field.back[usize::from(self.group)].transpose() * Vec3A::from(self.normal))
    }
}

/// The normal with a length of 1, right to 1%. A normal that several bones or guide points
/// carry together is a little too short, and then this needs no root and no division.
#[inline]
pub(super) fn unit(normal: Vec3A) -> Vec3A {
    let long = normal.length_squared();
    if !(0.6..1.4).contains(&long) {
        return normal.normalize_or(Vec3A::Z);
    }
    // Two steps of Newton's search for 1 / sqrt(long), from 1.
    let first = 1.5 - 0.5 * long;
    normal * (first * (1.5 - 0.5 * long * first * first))
}

/// The nearest place on the line between two points.
#[inline]
pub(super) fn on_line(p: Vec3A, [a, b]: [Vec3A; 2]) -> Vec3A {
    let way = b - a;
    let long = way.length_squared();
    let t = if long > 1e-12 {
        ((p - a).dot(way) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    a + way * t
}

/// A vector of the public interface.
#[inline]
pub(super) fn out(p: Vec3A) -> Vec3 {
    p.into()
}
