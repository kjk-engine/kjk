//! The shapes that the graphics card repeats over a crown: the twigs with
//! their leaves, in several forms from near to far, and the round wood.
//!
//! Every twig of a kind has `LEAVES` leaves, and they are the same leaf,
//! placed anew. So one list of triangles (`Shapes::indices`) serves all the
//! twigs of a form, and one draw holds them all. A form for a greater
//! distance keeps the first leaves of each twig and makes them larger. The
//! leaves are ordered so that the first ones stand far from each other.

use glam::{Mat3, Quat, Vec3};

use crate::{Dice, Kind};

/// The leaves of one twig.
pub const LEAVES: usize = 25;
/// The most corners of one leaf.
pub const LEAF_CORNERS: usize = 16;
/// The first corner number of a twig's own wood.
pub const STEM: u32 = 1024;

/// A form of a twig.
#[derive(Clone, Copy, Debug)]
pub struct Form {
    pub leaves: usize,
    /// How many rows of three corners a leaf has between its foot and its tip.
    /// With none it is two triangles.
    pub rows: usize,
    /// Whether the twig's wood and its thorns are drawn.
    pub stem: bool,
    pub thorns: bool,
}

/// From near to far.
pub const FORMS: [Form; 7] = [
    Form {
        leaves: LEAVES,
        rows: 4,
        stem: true,
        thorns: true,
    },
    Form {
        leaves: LEAVES,
        rows: 2,
        stem: true,
        thorns: false,
    },
    Form {
        leaves: LEAVES,
        rows: 0,
        stem: true,
        thorns: false,
    },
    Form {
        leaves: 12,
        rows: 0,
        stem: false,
        thorns: false,
    },
    Form {
        leaves: 6,
        rows: 0,
        stem: false,
        thorns: false,
    },
    Form {
        leaves: 3,
        rows: 0,
        stem: false,
        thorns: false,
    },
    Form {
        leaves: 1,
        rows: 0,
        stem: false,
        thorns: false,
    },
];

/// The sides and the rings of a piece of wood, from near to far.
pub const TUBES: [(usize, usize); 3] = [(9, 5), (5, 3), (3, 2)];
/// The most corners of one ring.
pub const TUBE_SIDES: usize = 16;

const STEM_RINGS: usize = 5;
const STEM_SIDES: usize = 3;

/// Four numbers as a shader reads them.
pub type Four = [f32; 4];

#[derive(Default)]
pub struct Shapes {
    /// For each form, `LEAF_CORNERS` corners of a leaf that is 1 m long: its
    /// place with how far along it is, and its normal with how far across.
    pub corners: Vec<[Four; 2]>,
    /// For each twig, its leaves: the foot with the length, the turn, and the
    /// leaf's random number with how far along the twig it stands.
    pub leaves: Vec<[Four; 3]>,
    /// For each twig, the corners of its wood: the place with how far along
    /// it is, and the normal with 1 for a thorn.
    pub stems: Vec<[Four; 2]>,
    /// The corners of `stems` for one twig.
    pub stem_corners: usize,
    /// For each form of the wood and each ring and side: how far along, and
    /// the cosine and the sine of the side.
    pub tubes: Vec<Four>,
    pub indices: Vec<u32>,
    /// For each form of a twig and then of the wood: its first index and how
    /// many it has.
    pub lists: Vec<[u32; 2]>,
    /// The sphere round a twig of scale 1: how far along it its middle is,
    /// and its radius.
    pub middle: f32,
    pub radius: f32,
    /// The area of one leaf of the mean length, in square metres.
    pub leaf_m2: f32,
}

impl Shapes {
    pub fn of(kind: &Kind) -> Shapes {
        let mut shapes = Shapes::default();
        let whole = leaf(kind, 24, 1.0);
        let whole_area = area(&whole);
        for form in FORMS {
            // A leaf with few corners is made wider until it covers as much.
            let share = whole_area / area(&leaf(kind, form.rows, 1.0)).max(1e-6);
            let mut own: Vec<[Four; 2]> = leaf(kind, form.rows, share);
            own.resize(LEAF_CORNERS, [[0.0; 4]; 2]);
            shapes.corners.extend(own);
        }
        let mut dice = Dice::new(kind.twig.seed);
        for _ in 0..kind.twig.models.max(1) {
            shapes.twig(kind, &mut dice);
        }
        shapes.leaf_m2 = whole_area * kind.leaf.length_m * kind.leaf.length_m;
        for form in FORMS {
            let first = shapes.indices.len();
            for leaf in 0..form.leaves as u32 {
                let corner = leaf * LEAF_CORNERS as u32;
                shapes
                    .indices
                    .extend(leaf_triangles(form.rows).iter().map(|k| corner + k));
            }
            if form.stem {
                for ring in 0..STEM_RINGS as u32 - 1 {
                    ring_triangles(
                        ring,
                        STEM_SIDES as u32,
                        STEM_SIDES as u32,
                        STEM,
                        &mut shapes.indices,
                    );
                }
            }
            if form.thorns {
                let foot = STEM + (STEM_RINGS * STEM_SIDES) as u32;
                for thorn in 0..kind.twig.thorns {
                    let at = foot + thorn * 4;
                    shapes.indices.extend([
                        at,
                        at + 1,
                        at + 3,
                        at + 1,
                        at + 2,
                        at + 3,
                        at + 2,
                        at,
                        at + 3,
                    ]);
                }
            }
            shapes
                .lists
                .push([first as u32, (shapes.indices.len() - first) as u32]);
        }
        for (sides, rings) in TUBES {
            let first = shapes.indices.len();
            for ring in 0..RINGS_MOST {
                for side in 0..TUBE_SIDES {
                    let angle = std::f32::consts::TAU * side as f32 / sides as f32;
                    let along = (ring as f32 / (rings - 1) as f32).min(1.0);
                    shapes.tubes.push([
                        along,
                        angle.cos(),
                        angle.sin(),
                        side as f32 / sides as f32,
                    ]);
                }
            }
            for ring in 0..rings as u32 - 1 {
                ring_triangles(
                    ring,
                    sides as u32,
                    TUBE_SIDES as u32,
                    0,
                    &mut shapes.indices,
                );
            }
            shapes
                .lists
                .push([first as u32, (shapes.indices.len() - first) as u32]);
        }
        let reach = kind.twig.length_m;
        shapes.middle = 0.55 * reach;
        let far = |at: Vec3| at.distance(Vec3::Y * shapes.middle);
        let foot = |leaf: &[Four; 3]| Vec3::from_slice(&leaf[0][..3]);
        let tip = |leaf: &[Four; 3]| foot(leaf) + Quat::from_array(leaf[1]) * Vec3::Y * leaf[0][3];
        shapes.radius = (shapes.leaves.iter())
            .map(|leaf| far(foot(leaf)).max(far(tip(leaf))))
            .fold(shapes.middle, f32::max);
        shapes
    }

    /// One twig: its wood, its thorns and its leaves.
    fn twig(&mut self, kind: &Kind, dice: &mut Dice) {
        let own = &kind.twig;
        let long = own.length_m;
        // It bends to one side and then up again.
        let bend = [
            dice.between([-0.20, 0.20]) * long,
            dice.between([-0.14, 0.14]) * long,
        ];
        let line = |t: f32| {
            let wave = (t * 3.4).sin();
            Vec3::new(
                bend[0] * wave,
                long * t,
                bend[1] * wave + 0.10 * long * t * t,
            )
        };
        let way = |t: f32| (line(t + 0.02) - line(t - 0.02)).normalize();
        let first = self.stems.len();
        for ring in 0..STEM_RINGS {
            let t = ring as f32 / (STEM_RINGS - 1) as f32;
            let (along, across) = (way(t), way(t).any_orthonormal_vector());
            let radius = own.radius_m * (1.0 - 0.6 * t);
            for side in 0..STEM_SIDES {
                let turn = Quat::from_axis_angle(
                    along,
                    std::f32::consts::TAU * side as f32 / STEM_SIDES as f32,
                );
                let out = turn * across;
                // It starts a little inside the wood that carries it.
                let at = line(t) + out * radius - along * if ring == 0 { 0.01 } else { 0.0 };
                self.stems.push([four(at, t), four(out, 0.0)]);
            }
        }
        for thorn in 0..own.thorns {
            let t = (thorn as f32 + 0.3 + 0.5 * dice.roll()) / own.thorns as f32 * 0.8;
            let along = way(t);
            let turn = Quat::from_axis_angle(along, thorn as f32 * 2.4 + dice.roll());
            let out = turn * along.any_orthonormal_vector();
            let side = along.cross(out);
            let wide = 0.10 * own.thorn_m;
            for k in 0..3 {
                let angle = std::f32::consts::TAU * k as f32 / 3.0;
                let round = side * angle.cos() + along * angle.sin();
                self.stems
                    .push([four(line(t) + round * wide, t), four(round, 1.0)]);
            }
            let tip =
                line(t) + (out + along * 0.25).normalize() * own.thorn_m * dice.between([0.7, 1.2]);
            self.stems.push([four(tip, t), four(out, 1.0)]);
        }
        self.stem_corners = self.stems.len() - first;
        self.leaves
            .extend(spread_out(leaves_of(kind, dice, &line, &way)));
    }
}

/// The most rings of `TUBES`.
pub const RINGS_MOST: usize = 5;

/// The leaves of a twig, from its foot to its tip.
fn leaves_of(
    kind: &Kind,
    dice: &mut Dice,
    line: &impl Fn(f32) -> Vec3,
    way: &impl Fn(f32) -> Vec3,
) -> Vec<[Four; 3]> {
    let fan = (kind.twig.fan.max(1) as usize).min(LEAVES);
    let fans = LEAVES.div_ceil(fan);
    let mut leaves = Vec::with_capacity(LEAVES);
    for k in 0..fans {
        // They stand closer toward the tip, where the last one is.
        let share = k as f32 / (fans - 1).max(1) as f32;
        let t = 0.10 + 0.90 * share.powf(0.72);
        let along = way(t);
        let last = k + 1 == fans;
        // They go round the twig, and lean to its upper side for the light.
        let round = Quat::from_axis_angle(along, k as f32 * 2.399 + 0.5 * dice.roll());
        let out = round * along.any_orthonormal_vector();
        let angle = if last {
            0.15
        } else {
            kind.twig.angle_deg.to_radians() * dice.between([0.65, 1.35]) * (1.15 - 0.35 * t)
        };
        // The older leaves near its foot hang a little, the young ones rise.
        let lift = 0.34 * t - 0.12;
        let way = (along * angle.cos() + out * angle.sin() + Vec3::Z * lift).normalize();
        let up = (Vec3::Z * 0.9 + along * 0.3 + dice.way() * 0.55)
            .reject_from(way)
            .normalize_or(way.any_orthonormal_vector());
        let stand = Quat::from_mat3(&Mat3::from_cols(way.cross(up), way, up));
        let dice_of = dice.roll();
        for leaflet in 0..fan {
            if leaves.len() == LEAVES {
                break;
            }
            let long = kind.leaf.length_m * dice.between([0.66, 1.22]) * (1.12 - 0.28 * t * t);
            let (turn, long) = if fan == 1 {
                (stand, long)
            } else {
                // The leaflets of a fan open like the fingers of a hand, and
                // the middle one is the longest.
                let side = 2.0 * leaflet as f32 / (fan - 1) as f32 - 1.0;
                let open = Quat::from_rotation_z(-side * 1.15);
                let hang = Quat::from_rotation_x(-0.22 - 0.12 * side.abs());
                (stand * open * hang, long * (1.0 - 0.28 * side * side))
            };
            let own = if fan == 1 {
                dice_of
            } else {
                (dice_of + 0.07 * leaflet as f32).fract()
            };
            leaves.push([
                four(line(t), long),
                turn.normalize().to_array(),
                [own, t, 0.0, 0.0],
            ]);
        }
    }
    leaves
}

/// The same leaves, each next one as far as it can be from those before it.
fn spread_out(mut left: Vec<[Four; 3]>) -> Vec<[Four; 3]> {
    let middle = |leaf: &[Four; 3]| {
        Vec3::from_slice(&leaf[0][..3]) + Quat::from_array(leaf[1]) * Vec3::Y * (0.5 * leaf[0][3])
    };
    let mean = left.iter().map(middle).sum::<Vec3>() / left.len().max(1) as f32;
    let mut out: Vec<[Four; 3]> = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let score = |leaf: &[Four; 3]| match out.is_empty() {
            // The first one stands in the middle, for the farthest form.
            true => -middle(leaf).distance(mean),
            false => (out.iter())
                .map(|one| middle(one).distance(middle(leaf)))
                .fold(f32::INFINITY, f32::min),
        };
        let best = (0..left.len()).max_by(|&a, &b| score(&left[a]).total_cmp(&score(&left[b])));
        out.push(left.swap_remove(best.unwrap_or(0)));
    }
    out
}

fn four(v: Vec3, w: f32) -> Four {
    [v.x, v.y, v.z, w]
}

/// The corners of a leaf that is 1 m long, `wider` times as wide as the kind
/// says. It grows along Y, and its upper side is Z.
fn leaf(kind: &Kind, rows: usize, wider: f32) -> Vec<[Four; 2]> {
    let own = &kind.leaf;
    let fold = own.fold_deg.to_radians();
    let hang = |t: f32| -own.droop * t * t;
    let slope = |t: f32| Vec3::new(0.0, 2.0 * own.droop * t, 1.0).normalize();
    let corner = |t: f32, side: f32| {
        let half = 0.5 * own.width * wider * outline(own, t);
        let at = Vec3::new(
            side * half * fold.cos(),
            t,
            hang(t) + side.abs() * half * fold.sin(),
        );
        let normal = Quat::from_rotation_y(-side * fold * 1.2) * slope(t);
        [four(at, t), four(normal, side)]
    };
    let mut out = vec![corner(0.0, 0.0)];
    if rows == 0 {
        let wide = own.stalk + (1.0 - own.stalk) * own.widest;
        out.extend([corner(wide, -1.0), corner(wide, 1.0)]);
    }
    for row in 0..rows {
        // The first of several rows is the end of the stalk.
        let share = match rows {
            1 => own.widest,
            2 => [0.30, 0.68][row],
            4 => [0.03, 0.30, 0.58, 0.82][row],
            _ => (row as f32 + 0.5) / rows as f32,
        };
        let t = own.stalk + (1.0 - own.stalk) * share;
        out.extend([corner(t, -1.0), corner(t, 0.0), corner(t, 1.0)]);
    }
    out.push(corner(1.0, 0.0));
    out
}

/// Half the width of a leaf at `t` along it, 1 where it is widest.
fn outline(own: &crate::kind::Leaf, t: f32) -> f32 {
    let s = (t - own.stalk) / (1.0 - own.stalk);
    if s <= 0.0 || s >= 1.0 {
        return 0.05;
    }
    let widest = own.widest.clamp(0.1, 0.9);
    let (a, b) = (0.95 * widest / 0.5, 0.95 * (1.0 - widest) / 0.5);
    let most = widest.powf(a) * (1.0 - widest).powf(b);
    (s.powf(a) * (1.0 - s).powf(b) / most).max(0.05)
}

/// The triangles of a leaf with `rows` rows, as numbers of its corners.
fn leaf_triangles(rows: usize) -> Vec<u32> {
    if rows == 0 {
        // Folded along the line from its foot to its tip.
        return vec![0, 3, 1, 0, 2, 3];
    }
    let mut out = vec![0, 2, 1, 0, 3, 2];
    for row in 0..rows as u32 - 1 {
        let a = 1 + 3 * row;
        let b = a + 3;
        out.extend([
            a,
            a + 1,
            b + 1,
            a,
            b + 1,
            b,
            a + 1,
            a + 2,
            b + 2,
            a + 1,
            b + 2,
            b + 1,
        ]);
    }
    let last = 1 + 3 * (rows as u32 - 1);
    out.extend([last, last + 1, last + 3, last + 1, last + 2, last + 3]);
    out
}

/// The triangles between the ring `ring` and the next one.
fn ring_triangles(ring: u32, sides: u32, stride: u32, first: u32, out: &mut Vec<u32>) {
    let at = |ring: u32, side: u32| first + ring * stride + side % sides;
    for side in 0..sides {
        let [a, b] = [at(ring, side), at(ring, side + 1)];
        let [c, d] = [at(ring + 1, side), at(ring + 1, side + 1)];
        out.extend([a, b, d, a, d, c]);
    }
}

/// The area of a leaf's corners as `leaf` gives them.
fn area(corners: &[[Four; 2]]) -> f32 {
    let rows = if corners.len() == 4 {
        0
    } else {
        (corners.len() - 2) / 3
    };
    let at = |k: u32| Vec3::from_slice(&corners[k as usize][0][..3]);
    (leaf_triangles(rows).as_chunks::<3>().0.iter())
        .map(|&[a, b, c]| 0.5 * (at(b) - at(a)).cross(at(c) - at(a)).length())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_has_the_area_of_the_whole_leaf() {
        let kind = Kind::default();
        let shapes = Shapes::of(&kind);
        let whole = area(&leaf(&kind, 24, 1.0));
        for (form, corners) in FORMS
            .iter()
            .zip(shapes.corners.as_chunks::<LEAF_CORNERS>().0)
        {
            let count = if form.rows == 0 { 4 } else { 2 + 3 * form.rows };
            let own = area(&corners[..count]);
            assert!(
                (own / whole - 1.0).abs() < 0.04,
                "{form:?} has {own} of {whole}"
            );
        }
    }

    #[test]
    fn a_fan_has_as_many_leaves() {
        let mut kind = Kind::default();
        kind.twig.fan = 5;
        let shapes = Shapes::of(&kind);
        assert_eq!(shapes.leaves.len(), LEAVES * kind.twig.models as usize);
        assert_eq!(shapes.lists.len(), FORMS.len() + TUBES.len());
    }
}
