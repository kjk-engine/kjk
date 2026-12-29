//! The outside of a head or a trunk as the hair that hangs beside it meets
//! it. It is how far the skin and the clothes reach out from an upright
//! axis, by height and by angle.
//!
//! The ragdoll's capsules have no jaw, no cheek, no collar and no robe. Hair
//! that kept off them hung through the cheek and into the upper back. A
//! relief is made once per model from the triangles as they are drawn
//! (`Relief::new`). To ask how far a point lies outside it takes one look at
//! four of its cells, however many triangles there are.

use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};

use crate::Frame;

/// The height of one row of cells (metres).
const ROW: f32 = 0.008;
/// The number of cells around the axis. At 10 cm from the axis a cell is
/// about 1 cm wide.
const COLUMNS: usize = 64;
/// The most rows of a relief, which is 80 cm.
const MOST_ROWS: usize = 100;
/// A triangle that reaches farther around the axis than this (radians) has
/// the axis inside it, so it has no clear radius.
const WIDEST: f32 = 0.9 * PI;

/// How far a head or a trunk reaches out from an axis on one node.
#[derive(Debug, Clone, PartialEq)]
pub struct Relief {
    pub(crate) node: usize,
    /// The relief's own space in the node's. Its Z axis is the axis, and its
    /// rows start at the origin.
    pub(crate) place: Frame,
    rows: usize,
    /// The radius at each cell's middle, row by row. Above and below the
    /// part that was drawn, a column keeps the radius of its last cell there.
    /// A column in which nothing was drawn is 0.
    radii: Vec<f32>,
    /// The heights of the lowest and the highest drawn cell of each column.
    ends: Vec<[f32; 2]>,
}

impl Relief {
    /// The relief of `triangles`, given in its own space, up to the height
    /// `high` above its origin. `place` is that space in the space of
    /// `node`. `None` when no triangle lies there.
    pub fn new(
        node: usize,
        place: Frame,
        high: f32,
        triangles: impl Iterator<Item = [Vec3; 3]>,
    ) -> Option<Relief> {
        let rows = ((high / ROW).ceil() as usize + 1).clamp(2, MOST_ROWS);
        let mut radii = vec![0.0f32; rows * COLUMNS];
        for corners in triangles {
            let (low, top) =
                (corners.iter()).fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.z), h.max(p.z)));
            let first = (low / ROW).ceil().max(0.0) as usize;
            for row in first..rows {
                let z = row as f32 * ROW;
                if z > top {
                    break;
                }
                if let Some([p, q]) = cut(corners, z) {
                    reach(&mut radii[row * COLUMNS..(row + 1) * COLUMNS], p, q);
                }
            }
        }
        if radii.iter().all(|&radius| radius == 0.0) {
            return None;
        }
        // A cell without a triangle takes the mean of those beside it, and a
        // hole such as the gap behind a collar is raised a little, so that
        // the surface has no pits for a point to catch in.
        for _ in 0..3 {
            let was = radii.clone();
            for row in 0..rows {
                for column in 0..COLUMNS {
                    let beside = [
                        was[row * COLUMNS + (column + 1) % COLUMNS],
                        was[row * COLUMNS + (column + COLUMNS - 1) % COLUMNS],
                        was[(row + 1).min(rows - 1) * COLUMNS + column],
                        was[row.saturating_sub(1) * COLUMNS + column],
                    ];
                    let drawn = beside.iter().filter(|&&radius| radius > 0.0).count();
                    if drawn >= 2 {
                        let mean = beside.iter().sum::<f32>() / drawn as f32;
                        let cell = &mut radii[row * COLUMNS + column];
                        *cell = cell.max(mean);
                    }
                }
            }
        }
        // The edge of a neck or a collar is not level, so each column ends at
        // its own height.
        let ends = (0..COLUMNS)
            .map(|column| {
                let drawn = |&row: &usize| radii[row * COLUMNS + column] > 0.0;
                let (Some(low), Some(high)) = ((0..rows).find(drawn), (0..rows).rfind(drawn))
                else {
                    return [0.0; 2];
                };
                for row in (0..low).chain(high + 1..rows) {
                    radii[row * COLUMNS + column] = radii[row.clamp(low, high) * COLUMNS + column];
                }
                [low as f32 * ROW, high as f32 * ROW]
            })
            .collect();
        Some(Relief {
            node,
            place,
            rows,
            radii,
            ends,
        })
    }

    /// How deep `at`, in the relief's own space, lies inside the surface with
    /// `keep` around it (metres), and the way out. `None` outside it. Near the
    /// surface's upper and lower edge the depth is at most the distance to that
    /// edge, so a point that slips past the edge is not thrown out.
    #[inline]
    pub(crate) fn within(&self, at: Vec3, keep: f32) -> Option<(f32, Vec3)> {
        if !(0.0..(self.rows - 1) as f32 * ROW).contains(&at.z) {
            return None;
        }
        let (first, along) = column(at.truncate());
        let [a, b] = [self.ends[first], self.ends[(first + 1) % COLUMNS]];
        let [low, high] = [0, 1].map(|k| a[k] + (b[k] - a[k]) * along);
        let edge = (at.z - low).min(high - at.z);
        if edge <= 0.0 {
            return None;
        }
        let (out, way) = self.beside(at)?;
        (out < keep).then(|| ((keep - out).min(edge), way))
    }

    /// How far `at`, in the relief's own space, lies outside the surface
    /// (metres, below 0 inside it), and the way out. A point above or below
    /// the surface is measured from the surface's edge. `None` where nothing
    /// was drawn at any height.
    #[inline]
    pub(crate) fn beside(&self, at: Vec3) -> Option<(f32, Vec3)> {
        let from_axis = at.truncate();
        let radius = from_axis.length().max(1e-4);
        let out = from_axis / radius;
        let (first, along) = column(from_axis);
        let row = (at.z / ROW).clamp(0.0, (self.rows - 1) as f32);
        let low = (row as usize).min(self.rows - 2);
        let down = row - low as f32;
        let cell = |row: usize, column: usize| self.radii[row * COLUMNS + column % COLUMNS];
        let [a, b, c, d] = [
            cell(low, first),
            cell(low, first + 1),
            cell(low + 1, first),
            cell(low + 1, first + 1),
        ];
        let (near, far) = (a + (b - a) * along, c + (d - c) * along);
        let surface = near + (far - near) * down;
        if surface <= 0.0 {
            return None;
        }
        let turned = ((b - a) * (1.0 - down) + (d - c) * down) * (COLUMNS as f32 / TAU);
        let risen = (far - near) / ROW;
        let around = Vec2::new(-out.y, out.x) * (turned / radius);
        let way = (out - around).extend(-risen);
        let steep = way.length();
        Some(((radius - surface) / steep, way / steep))
    }
}

/// The column whose middle lies next before the angle of `from_axis`, and how
/// far the angle is from there to the next column, from 0 to 1.
fn column(from_axis: Vec2) -> (usize, f32) {
    let at = from_axis.y.atan2(from_axis.x).rem_euclid(TAU) / TAU * COLUMNS as f32;
    (at as usize % COLUMNS, (at - at.floor()).clamp(0.0, 1.0))
}

/// Where the triangle meets the level at height `z`: the two ends of that
/// line, seen from above.
fn cut(corners: [Vec3; 3], z: f32) -> Option<[Vec2; 2]> {
    let mut found = [Vec2::ZERO; 2];
    let mut count = 0;
    for k in 0..3 {
        let (a, b) = (corners[k], corners[(k + 1) % 3]);
        if (a.z <= z) != (b.z <= z) && count < 2 {
            found[count] = a.lerp(b, (z - a.z) / (b.z - a.z)).truncate();
            count += 1;
        }
    }
    (count == 2).then_some(found)
}

/// Raises the cells of one row to the line from `p` to `q`, where the ray
/// from the axis through a cell's middle meets it.
fn reach(row: &mut [f32], p: Vec2, q: Vec2) {
    let turn = p.angle_to(q);
    if !turn.is_finite() || turn.abs() > WIDEST {
        return;
    }
    let (from, over) = if turn >= 0.0 { (p, turn) } else { (q, -turn) };
    let wide = TAU / COLUMNS as f32;
    let start = from.y.atan2(from.x) / wide;
    let first = start.ceil() as i32;
    let last = (start + over / wide).floor() as i32;
    let way = q - p;
    for column in first..=last {
        let ray = Vec2::from_angle(column as f32 * wide);
        let radius = p.perp_dot(way) / ray.perp_dot(way);
        if radius.is_finite() && radius > 0.0 {
            let cell = &mut row[column.rem_euclid(COLUMNS as i32) as usize];
            *cell = cell.max(radius);
        }
    }
}
