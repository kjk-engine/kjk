//! Points on bones, and the smooth surface through a few points that stand
//! for a body or for a layer of cloth.

use std::ops::Range;

use glam::{Affine3A, Mat3A, Vec3, Vec3A};
use wide::f32x4;

use super::cut::{NONE, PATCH, Skin};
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

/// The axes and the place of a bone, for four points at a time.
pub(super) type Wide = [[f32x4; 3]; 4];

/// Works out the bones for `SkinRows::carry`.
pub(super) fn widen(bones: &[Affine3A], wide: &mut Vec<Wide>) {
    wide.clear();
    wide.extend(bones.iter().map(|bone| {
        let m = &bone.matrix3;
        [m.x_axis, m.y_axis, m.z_axis, bone.translation].map(|v| [v.x, v.y, v.z].map(f32x4::splat))
    }));
}

/// The points of the skin at rest in rows of four, so that the bones carry four at once. The
/// points of a group lie side by side. The last one fills up a row with fewer than four.
#[derive(Debug, Clone, Default)]
pub(super) struct SkinRows {
    rows: Vec<Row>,
    /// The rows of each group.
    pub of_group: Vec<Range<usize>>,
    /// The bones of all rows, with the share of each point.
    shares: Vec<(u16, f32x4)>,
}

#[derive(Debug, Clone)]
struct Row {
    ids: [u16; 4],
    place: [f32x4; 3],
    normal: [f32x4; 3],
    /// Its bones in `shares`.
    bones: Range<usize>,
}

impl SkinRows {
    pub(super) fn new(skin: &Skin, field: &Field, load: &Loads) -> SkinRows {
        let mut out = SkinRows::default();
        for (_, all) in &skin.groups {
            let first = out.rows.len();
            for own in all.chunks(4) {
                let ids: [u16; 4] = std::array::from_fn(|k| own[k.min(own.len() - 1)]);
                let start = out.shares.len();
                let mut bones: Vec<u16> = (ids.iter())
                    .flat_map(|&k| {
                        let k = usize::from(k);
                        (load.bones[k].into_iter().zip(load.weights[k]))
                            .filter(|(_, w)| *w > 0.0)
                            .map(|(bone, _)| bone)
                    })
                    .collect();
                bones.sort_unstable();
                bones.dedup();
                out.shares.extend(bones.into_iter().map(|bone| {
                    let share = ids.map(|k| {
                        let k = usize::from(k);
                        (load.bones[k].iter().zip(load.weights[k]))
                            .filter(|(own, _)| **own == bone)
                            .map(|(_, w)| w)
                            .sum()
                    });
                    (bone, f32x4::new(share))
                }));
                out.rows.push(Row {
                    ids,
                    place: four(&field.place, &ids, Vec3A::ZERO),
                    normal: four(&field.normal, &ids, Vec3A::Z),
                    bones: start..out.shares.len(),
                });
            }
            out.of_group.push(first..out.rows.len());
        }
        out
    }

    /// The points of a row.
    #[inline]
    pub(super) fn ids(&self, row: usize) -> &[u16; 4] {
        &self.rows[row].ids
    }

    /// Where the bones carry the points of a row, and their normals.
    #[inline]
    pub(super) fn carry(&self, row: usize, bones: &[Wide]) -> ([f32x4; 3], [f32x4; 3]) {
        let row = &self.rows[row];
        let mut mean = [[f32x4::ZERO; 3]; 4];
        for (bone, share) in &self.shares[row.bones.clone()] {
            for (mean, own) in mean.iter_mut().zip(&bones[usize::from(*bone)]) {
                for (mean, own) in mean.iter_mut().zip(own) {
                    *mean += *own * *share;
                }
            }
        }
        let [x, y, z, place] = mean;
        let turn = |v: &[f32x4; 3]| -> [f32x4; 3] {
            std::array::from_fn(|k| x[k] * v[0] + y[k] * v[1] + z[k] * v[2])
        };
        let (way, normal) = (turn(&row.place), turn(&row.normal));
        let long = dot(normal, normal).fast_max(f32x4::splat(1e-12));
        let scale = f32x4::ONE / long.sqrt();
        (
            std::array::from_fn(|k| way[k] + place[k]),
            normal.map(|v| v * scale),
        )
    }
}

/// Writes four vectors to their places in a list.
#[inline]
pub(super) fn spread(list: &mut [Vec3A], ids: &[u16; 4], [x, y, z]: [f32x4; 3]) {
    let rows = f32x4::transpose([x, y, z, f32x4::ZERO]);
    for (&k, v) in ids.iter().zip(rows) {
        list[usize::from(k)] = Vec3A::from_vec4(v.to_array().into());
    }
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
    /// How far the other groups of the same limb moved against each group so far, in metres,
    /// and the same for the groups around it alone. The knee can stand still while the foot
    /// below it swings.
    pub bent: Vec<[f64; 2]>,
}

/// A sample that was closer to the skin than this when it found it only asks how the groups
/// around that skin moved, in metres.
const CLOSE: f32 = 0.06;

/// Groups with a gap between them that is wider than this do not reach a sample that is
/// `CLOSE` to one of them, in metres.
const APART: f32 = CLOSE + NEAR;

/// Adds to `bent` how far the groups of each limb moved against each other. `was` and `now`
/// are the middles of the groups with the turns that bring them back to rest, and `size` is
/// the distance from the middle of a group to its farthest point.
pub(super) fn bend(
    skin: &Skin,
    size: &[f32],
    awake: &[u32],
    was: (&[Vec3A], &[Mat3A]),
    now: (&[Vec3A], &[Mat3A]),
    bent: &mut [[f64; 2]],
) {
    /// The end of a group moves farther than its middle.
    const ENDS: f32 = 1.5;
    /// Four groups: where they were, where they are, their sizes, and 1 for those that count.
    type Row = ([f32x4; 3], [f32x4; 3], f32x4, f32x4);
    let mut rows: Vec<Row> = Vec::new();
    for limb in &skin.of_limb {
        rows.clear();
        rows.extend(limb.clone().step_by(4).map(|first| {
            let counts = |k: usize| first + k < limb.end && awake[first + k] != 0;
            let get = |list: &[Vec3A]| {
                let four = std::array::from_fn(|k| {
                    let place = if counts(k) {
                        list[first + k]
                    } else {
                        Vec3A::ZERO
                    };
                    f32x4::new(place.extend(0.0).to_array())
                });
                let [x, y, z, _] = f32x4::transpose(four);
                [x, y, z]
            };
            let size = std::array::from_fn(|k| if counts(k) { size[first + k] } else { 0.0 });
            let mask = std::array::from_fn(|k| f32::from(u8::from(counts(k))));
            (get(was.0), get(now.0), f32x4::new(size), f32x4::new(mask))
        }));
        for own in limb.clone().filter(|&own| awake[own] != 0) {
            // Where another place is as the own group sees it.
            let seen = |(middle, back): (Vec3A, &Mat3A), at: &[f32x4; 3]| -> [f32x4; 3] {
                let m = middle.to_array();
                let way: [f32x4; 3] = std::array::from_fn(|k| at[k] - f32x4::splat(m[k]));
                let axes = [back.x_axis, back.y_axis, back.z_axis].map(|axis| axis.to_array());
                std::array::from_fn(|row| {
                    (way[0] * f32x4::splat(axes[0][row]) + way[1] * f32x4::splat(axes[1][row]))
                        + way[2] * f32x4::splat(axes[2][row])
                })
            };
            let reach = f32x4::splat(size[own] + APART);
            let (mut all, mut close) = (f32x4::ZERO, f32x4::ZERO);
            for (before, after, size, counts) in &rows {
                let before = seen((was.0[own], &was.1[own]), before);
                let after = seen((now.0[own], &now.1[own]), after);
                let went: [f32x4; 3] = std::array::from_fn(|k| after[k] - before[k]);
                let went = dot(went, went) * *counts;
                let reach = reach + *size;
                let near = dot(after, after).simd_lt(reach * reach);
                all = all.fast_max(went);
                close = close.fast_max(near.select(went, f32x4::ZERO));
            }
            for (bent, most) in bent[own].iter_mut().zip([all, close]) {
                let most = most.to_array().into_iter().fold(0.0, f32::max);
                *bent += f64::from(ENDS * most.sqrt());
            }
        }
    }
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
#[derive(Debug, Clone)]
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

/// How long a sample goes on with the surface that it found.
#[derive(Debug, Clone, Copy)]
pub(super) struct Trust {
    /// The surface is looked for again when the sample moved this much against it, in metres,
    /// or when its normal turned this much, in radians.
    same: f32,
    turned: f32,
}

/// The trust of a step that looks for the surfaces.
pub(super) const EXACT: Trust = Trust {
    same: 0.010,
    turned: 0.1,
};

/// The trust of the step between two such steps. A search takes much longer than everything
/// else that a sample needs, and the surface goes on nearly straight for 25 mm.
pub(super) const QUICK: Trust = Trust {
    same: 0.025,
    turned: 0.25,
};

/// What a sample knows about a limb counts until other parts of the limb moved this much, in
/// metres. From the first length on, a search must tell that no other part is closer.
const BENDS: [f32; 2] = [0.010, 0.03];

/// What a sample knows about a surface without looking for it again.
#[derive(Debug, Clone, Copy)]
pub(super) enum Seen {
    /// It is farther away than the distance that was asked for.
    Away,
    /// The sample is this far above it, and this is the way out.
    At(f32, Vec3A),
    /// The same, but the limb bent, and another part of it may be closer now.
    Perhaps(f32, Vec3A),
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
    /// `Field::bent` of the group at that time, and which of the two numbers counts.
    bent: f64,
    close: bool,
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
        bent: 0.0,
        close: false,
    };

    pub(super) fn new(field: &Field, point: u16, p: Vec3A, (far, normal): (f32, Vec3A)) -> Found {
        let k = usize::from(point);
        let group = field.group.get(k).copied().unwrap_or(0);
        let back = field.back[usize::from(group)];
        let close = p.distance_squared(field.place[k]) < CLOSE * CLOSE;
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
            bent: field.bent[usize::from(group)][usize::from(close)],
            close,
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

    /// Whether anything is known about the surface.
    pub(super) fn is_known(&self) -> bool {
        self.point != NONE
    }

    /// Whether the surface was away from the sample.
    pub(super) fn is_away(&self) -> bool {
        !self.known && self.clear > 0.0
    }

    /// What is still known when the sample is at `p` now. `most` is the distance that
    /// matters.
    #[inline]
    pub(super) fn seen(&self, field: &Field, p: Vec3A, most: f32) -> Seen {
        self.seen_with(field, p, most, &EXACT)
    }

    /// Does this with another trust in what was found.
    #[inline]
    pub(super) fn seen_with(&self, field: &Field, p: Vec3A, most: f32, trust: &Trust) -> Seen {
        if self.point == NONE {
            return Seen::Lost;
        }
        let k = usize::from(self.point);
        let back = &field.back[usize::from(self.group)];
        // How the sample moved against the surface since then.
        let moved = *back * (p - field.place[k]) - Vec3A::from(self.way);
        let way = moved.length_squared();
        // The limb may have bent since then, and another part of it came closer.
        let bent = field.bent[usize::from(self.group)][usize::from(self.close)];
        let bent = (bent - self.bent) as f32;
        let left = self.clear - most - bent;
        let (away, at) = (
            left > 0.0 && way < left * left,
            self.known && way < trust.same * trust.same && bent < BENDS[1],
        );
        if !away && !at {
            return Seen::Lost;
        }
        // How the normal changed.
        let turn = *back * field.normal[k] - Vec3A::from(self.up);
        let angle = turn.length_squared();
        if away && left - self.clear * angle.sqrt() > way.sqrt() {
            Seen::Away
        } else if at && angle < trust.turned * trust.turned {
            let normal = Vec3A::from(self.normal);
            let far = self.far + moved.dot(normal);
            let normal = back.transpose() * normal;
            if bent < BENDS[0] || far <= most {
                Seen::At(far, normal)
            } else {
                Seen::Perhaps(far, normal)
            }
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
