//! How deep a point is in a posed surface, and how far a point is from a
//! weapon.

use glam::{Vec3, Vec3A, Vec4};

use crate::spread::each;

/// The nearest point of a triangle to `p`, and whether it lies on the
/// triangle's inside (not on an edge or a corner).
pub fn nearest_on(p: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denominator = va + vb + vc;
    if denominator.abs() < 1e-20 {
        return a;
    }
    a + ab * (vb / denominator) + ac * (vc / denominator)
}

/// The solid angle of a triangle seen from `p`, over a whole turn. The sum
/// over a closed surface is 1 for a point inside it and 0 outside. A surface
/// with holes gives something in between, so a point counts as inside from
/// one half.
fn winding(p: Vec3, [a, b, c]: [Vec3; 3]) -> f32 {
    let (a, b, c) = (a - p, b - p, c - p);
    let (la, lb, lc) = (a.length(), b.length(), c.length());
    let det = a.dot(b.cross(c));
    let div = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
    2.0 * det.atan2(div) / (4.0 * std::f32::consts::PI)
}

/// Triangles in a grid of cells, for the depth of points in them. One
/// surface can hold several bodies: each triangle has a tag of bits, and a
/// question names the bits that it is about.
pub struct Surface {
    triangles: Vec<[Vec3; 3]>,
    tags: Vec<u8>,
    side: f32,
    low: Vec3,
    size: [i32; 3],
    /// Where each cell's triangles start in `held`, one more than the cells.
    starts: Vec<u32>,
    held: Vec<u32>,
    /// The triangles that a line along X and a line along Y can cross.
    lines: [Lines; 2],
}

/// The side of a cell, for a whole body (metres).
const CELL: f32 = 0.07;
/// The side of a cell of `Lines` (metres).
const LINE: f32 = 0.03;

/// The triangles over the cells of a plane, to count what a line across the
/// plane crosses.
struct Lines {
    /// The axis that the lines run along, and the two of the plane.
    axes: [usize; 3],
    low: [f32; 2],
    size: [i32; 2],
    starts: Vec<u32>,
    held: Vec<u32>,
}

impl Lines {
    fn new(triangles: &[[Vec3; 3]], axes: [usize; 3], low: Vec3, high: Vec3) -> Lines {
        let plane = [axes[1], axes[2]];
        let from = plane.map(|a| low[a]);
        let size = plane.map(|a| (((high[a] - low[a]) / LINE).floor() as i32 + 1).clamp(1, 1000));
        let mut lines = Lines {
            axes,
            low: from,
            size,
            starts: Vec::new(),
            held: Vec::new(),
        };
        let mut counts = vec![0u32; (size[0] * size[1]) as usize + 1];
        for t in triangles {
            lines.cells_of(t, |cell| counts[cell + 1] += 1);
        }
        for i in 1..counts.len() {
            counts[i] += counts[i - 1];
        }
        let mut held = vec![0u32; counts[counts.len() - 1] as usize];
        let mut next = counts.clone();
        for (index, t) in triangles.iter().enumerate() {
            lines.cells_of(t, |cell| {
                held[next[cell] as usize] = index as u32;
                next[cell] += 1;
            });
        }
        lines.starts = counts;
        lines.held = held;
        lines
    }

    fn cell(&self, i: usize, value: f32) -> i32 {
        (((value - self.low[i]) / LINE).floor() as i32).clamp(0, self.size[i] - 1)
    }

    fn cells_of(&self, t: &[Vec3; 3], mut each: impl FnMut(usize)) {
        let span = |i: usize| {
            let a = self.axes[i + 1];
            let low = t[0][a].min(t[1][a]).min(t[2][a]);
            let high = t[0][a].max(t[1][a]).max(t[2][a]);
            self.cell(i, low)..=self.cell(i, high)
        };
        for y in span(1) {
            for x in span(0) {
                each((x + self.size[0] * y) as usize);
            }
        }
    }

    /// How often the surface closes round `p` along the line, seen towards
    /// the line's end and towards its start. Both are 1 inside a closed
    /// surface and 0 outside it.
    fn round(&self, triangles: &[[Vec3; 3]], tags: (&[u8], u8), p: Vec3) -> [i32; 2] {
        let [k, i, j] = self.axes;
        let cell = (self.cell(0, p[i]) + self.size[0] * self.cell(1, p[j])) as usize;
        let mut round = [0, 0];
        for &index in &self.held[self.starts[cell] as usize..self.starts[cell + 1] as usize] {
            if tags.0[index as usize] & tags.1 == 0 {
                continue;
            }
            let t = triangles[index as usize];
            let side =
                |a: Vec3, b: Vec3| (b[i] - a[i]) * (p[j] - a[j]) - (b[j] - a[j]) * (p[i] - a[i]);
            let e = [side(t[1], t[2]), side(t[2], t[0]), side(t[0], t[1])];
            // An edge that runs through the point belongs to one of its two
            // triangles.
            let whole = e[0] + e[1] + e[2];
            if whole == 0.0
                || !e
                    .iter()
                    .all(|e| if whole > 0.0 { *e >= 0.0 } else { *e < 0.0 })
            {
                continue;
            }
            let at = (t[0][k] * e[0] + t[1][k] * e[1] + t[2][k] * e[2]) / whole;
            // `axes` is a right-handed order, so a positive area faces the
            // line's end.
            let way = if whole > 0.0 { 1 } else { -1 };
            if at > p[k] {
                round[0] += way;
            } else {
                round[1] -= way;
            }
        }
        round
    }
}

impl Surface {
    pub fn new(triangles: Vec<[Vec3; 3]>) -> Surface {
        let tags = vec![1; triangles.len()];
        Surface::tagged(triangles, tags, CELL)
    }

    /// `side` is the size of a cell of the grid. A fine mesh is quicker with
    /// small cells.
    pub fn tagged(triangles: Vec<[Vec3; 3]>, tags: Vec<u8>, side: f32) -> Surface {
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        for corner in triangles.iter().flatten() {
            low = low.min(*corner);
            high = high.max(*corner);
        }
        if triangles.is_empty() {
            (low, high) = (Vec3::ZERO, Vec3::ZERO);
        }
        let size = ((high - low) / side)
            .to_array()
            .map(|n| (n.floor() as i32 + 1).clamp(1, 200));
        let lines = [[0, 1, 2], [1, 2, 0]].map(|axes| Lines::new(&triangles, axes, low, high));
        let mut surface = Surface {
            triangles,
            tags,
            side,
            low,
            size,
            starts: Vec::new(),
            held: Vec::new(),
            lines,
        };
        let cells = (size[0] * size[1] * size[2]) as usize;
        let mut counts = vec![0u32; cells + 1];
        for triangle in &surface.triangles {
            surface.cells_of(triangle, |cell| counts[cell + 1] += 1);
        }
        for i in 1..counts.len() {
            counts[i] += counts[i - 1];
        }
        let mut held = vec![0u32; counts[cells] as usize];
        let mut next = counts.clone();
        for (index, triangle) in surface.triangles.iter().enumerate() {
            surface.cells_of(triangle, |cell| {
                held[next[cell] as usize] = index as u32;
                next[cell] += 1;
            });
        }
        surface.starts = counts;
        surface.held = held;
        surface
    }

    fn cell(&self, p: Vec3) -> [i32; 3] {
        let at = ((p - self.low) / self.side).to_array();
        [0, 1, 2].map(|i| at[i].floor() as i32)
    }

    fn cells_of(&self, triangle: &[Vec3; 3], mut each: impl FnMut(usize)) {
        let low = self.cell(triangle[0].min(triangle[1]).min(triangle[2]));
        let high = self.cell(triangle[0].max(triangle[1]).max(triangle[2]));
        let [w, d, h] = self.size;
        for z in low[2].max(0)..=high[2].min(h - 1) {
            for y in low[1].max(0)..=high[1].min(d - 1) {
                for x in low[0].max(0)..=high[0].min(w - 1) {
                    each((x + w * (y + d * z)) as usize);
                }
            }
        }
    }

    /// The distance from `p` to the nearest triangle, up to `most`.
    pub fn distance(&self, p: Vec3, most: f32) -> f32 {
        self.nearest(p, most, 1).map_or(most, |(far, _, _)| far)
    }

    /// The nearest triangle to `p` within `most`: how far it is, the point
    /// on it, and its index.
    pub fn nearest(&self, p: Vec3, most: f32, tag: u8) -> Option<(f32, Vec3, usize)> {
        let here = self.cell(p);
        let [w, d, h] = self.size;
        let mut best = most;
        let mut found = None;
        let rings = (most / self.side).ceil() as i32;
        for ring in 0..=rings {
            if (ring - 1) as f32 * self.side > best {
                break;
            }
            for z in (here[2] - ring).max(0)..=(here[2] + ring).min(h - 1) {
                for y in (here[1] - ring).max(0)..=(here[1] + ring).min(d - 1) {
                    let shell = (z - here[2]).abs() == ring || (y - here[1]).abs() == ring;
                    let step = if shell || ring == 0 { 1 } else { 2 * ring };
                    let mut x = here[0] - ring;
                    while x <= here[0] + ring {
                        if (0..w).contains(&x) {
                            let cell = (x + w * (y + d * z)) as usize;
                            let (from, to) = (self.starts[cell], self.starts[cell + 1]);
                            for &index in &self.held[from as usize..to as usize] {
                                if self.tags[index as usize] & tag == 0 {
                                    continue;
                                }
                                let near = nearest_on(p, self.triangles[index as usize]);
                                let far = near.distance(p);
                                if far < best {
                                    best = far;
                                    found = Some((far, near, index as usize));
                                }
                            }
                        }
                        x += step;
                    }
                }
            }
        }
        found
    }

    /// Whether `p` lies inside the surface.
    pub fn inside(&self, p: Vec3, tag: u8) -> bool {
        let high = self.low
            + Vec3::new(
                self.size[0] as f32,
                self.size[1] as f32,
                self.size[2] as f32,
            ) * self.side;
        if p.cmplt(self.low).any() || p.cmpgt(high).any() {
            return false;
        }
        let round = self
            .lines
            .each_ref()
            .map(|l| l.round(&self.triangles, (&self.tags, tag), p));
        let inside = round.iter().flatten().filter(|n| **n > 0).count();
        match inside {
            0 => false,
            4 => true,
            // A line leaves through a hole of the surface.
            _ => {
                let mine = self
                    .triangles
                    .iter()
                    .zip(&self.tags)
                    .filter(|t| t.1 & tag != 0);
                mine.map(|(t, _)| winding(p, *t)).sum::<f32>() > 0.5
            }
        }
    }

    /// How deep `p` lies in the surface (metres), 0 outside it. `most` is
    /// the depth from which a point counts as outside.
    pub fn depth(&self, p: Vec3, most: f32, tag: u8) -> f32 {
        if !self.inside(p, tag) {
            return 0.0;
        }
        self.nearest(p, most, tag).map_or(0.0, |(far, _, _)| far)
    }
}

/// The distance from a rigid shape at the points of a grid: below 0 inside.
#[derive(Debug, Clone)]
pub struct Field {
    low: Vec3,
    high: Vec3,
    step: f32,
    /// The grid's points in one metre.
    per: f32,
    size: [usize; 3],
    /// The last cell each way, and how far apart in `values` two points are
    /// that lie beside each other in each way.
    last: Vec3A,
    strides: Vec3A,
    values: Vec<f32>,
    /// Points of the shape's surface, `APART` from each other.
    pub(crate) points: Vec<Vec3>,
}

/// How far apart they are (metres).
const APART: f32 = 0.03;

/// The corners of `triangles`, and points on them where they are large, none
/// nearer than `apart` to another one (metres).
pub fn points(triangles: &[[Vec3; 3]], apart: f32) -> Vec<Vec3> {
    let mut cells = std::collections::HashSet::new();
    let mut points = Vec::new();
    for &[a, b, c] in triangles {
        let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
        let steps = (longest / apart).ceil().clamp(1.0, 60.0) as usize;
        for i in 0..=steps {
            for j in 0..=steps - i {
                let [u, v] = [i, j].map(|k| k as f32 / steps as f32);
                let p = a + (b - a) * u + (c - a) * v;
                if cells.insert((p / apart).round().as_ivec3().to_array()) {
                    points.push(p);
                }
            }
        }
    }
    points
}

/// The most points that the grid of a `Field` has.
const CELLS: f32 = 2.0e6;

impl Field {
    /// The field of `triangles` in a box `margin` larger than they are, which
    /// ends `most` from the origin on every side.
    pub fn new(triangles: &[[Vec3; 3]], step: f32, (margin, most): (f32, f32)) -> Field {
        Self::grid(triangles, step, (margin, most), None)
    }

    /// The union with a closed hand. The gun already has a field made from
    /// its own triangles. Take the smaller signed distance so that surfaces
    /// hidden inside the fist do not count as places to rest a finger.
    pub(crate) fn with_hand(&self, triangles: &[[Vec3; 3]]) -> Field {
        Self::grid(triangles, 0.003, (0.045, 0.21), Some(self))
    }

    fn grid(
        triangles: &[[Vec3; 3]],
        step: f32,
        (margin, most): (f32, f32),
        gun: Option<&Field>,
    ) -> Field {
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        for corner in triangles.iter().flatten() {
            low = low.min(*corner);
            high = high.max(*corner);
        }
        low = (low - margin).max(Vec3::splat(-most));
        high = (high + margin).min(Vec3::splat(most));
        // A shape that fills its box gets a coarser grid.
        let fine = ((high - low) / step).max(Vec3::ONE).element_product();
        let step = step * (fine / CELLS).cbrt().max(1.0);
        let size = ((high - low) / step)
            .to_array()
            .map(|n| (n.ceil() as usize + 1).max(2));
        // The small triangles of a hand need a finer grid.
        let surface = if gun.is_some() {
            Surface::tagged(triangles.to_vec(), vec![1; triangles.len()], 0.01)
        } else {
            Surface::new(triangles.to_vec())
        };
        let rows = size[1] * size[2];
        let values = each(rows, |row| {
            let (y, z) = (row % size[1], row / size[1]);
            (0..size[0])
                .map(|x| {
                    let p = low + Vec3::new(x as f32, y as f32, z as f32) * step;
                    let far = surface.distance(p, margin + 0.05);
                    let hand = if surface.inside(p, 1) { -far } else { far };
                    gun.map_or(hand, |g| hand.min(g.at(p)))
                })
                .collect::<Vec<f32>>()
        })
        .concat();
        let high = low + Vec3::from_array(size.map(|n| (n - 1) as f32)) * step;
        Field {
            low,
            high,
            step,
            per: step.recip(),
            size,
            last: Vec3::from_array(size.map(|n| (n - 2) as f32)).into(),
            strides: Vec3::new(1.0, size[0] as f32, (size[0] * size[1]) as f32).into(),
            values,
            points: points(triangles, APART),
        }
    }

    /// The distance at `p`. Outside the box it is the value at the box's
    /// edge and the way there.
    pub fn at(&self, p: Vec3) -> f32 {
        self.near(p.into())
    }

    /// `at`, which the search for a finger's place calls most.
    pub(crate) fn near(&self, p: Vec3A) -> f32 {
        let held = p.clamp(self.low.into(), self.high.into());
        let at = (held - Vec3A::from(self.low)) * self.per;
        let cell = at.floor().min(self.last);
        let part = at - cell;
        // Below 2^24 a whole number is exact.
        let first = cell.dot(self.strides) as usize;
        let (row, floor) = (self.size[0], self.size[0] * self.size[1]);
        let pair = |i: usize| match self.values.get(i..i + 2) {
            Some(&[a, b]) => (a, b),
            _ => (0.0, 0.0),
        };
        let [a, b, c, d] = [first, first + row, first + floor, first + floor + row].map(pair);
        let low = Vec4::new(a.0, b.0, c.0, d.0);
        let along = low + (Vec4::new(a.1, b.1, c.1, d.1) - low) * part.x;
        let front = along.x + (along.y - along.x) * part.y;
        let far = along.z + (along.w - along.z) * part.y;
        front + (far - front) * part.z + held.distance(p)
    }

    /// The way in which the distance grows at `p`.
    pub fn slope(&self, p: Vec3) -> Vec3 {
        let far = |way: Vec3| self.at(p + way * self.step) - self.at(p - way * self.step);
        Vec3::new(far(Vec3::X), far(Vec3::Y), far(Vec3::Z)).normalize_or_zero()
    }
}
