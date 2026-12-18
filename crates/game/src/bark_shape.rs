//! The shape of a tree's bark: its trunk cut into small triangles where the
//! camera can come close, and pushed out by the bark's own height, so single
//! pieces of bark stand out up close and the bark breaks the trunk's outline
//! from a distance (`kjk bake-bark`, `bark_bake`).
//!
//! The cut follows each corner's distance to the walkable ground, as the
//! rock walls' cut does: within `near_m` of it, no edge is longer than
//! `near_piece_m`. From there to `far_m` the longest edge grows by the same
//! factor each metre, up to `far_piece_m`, which it keeps further away. A
//! corner under the walkable ground, where KOTOR sinks a tree's foot, counts
//! as far away. Each new corner is first pushed onto the
//! round surface the trunk's smoothed normals describe (Phong tessellation,
//! Boubekeur and Alexa 2008), so KOTOR's flat faces do not show. Then every
//! corner moves along that round normal by the bark's height there, read
//! along the tree's texture coordinates as the shader reads the picture and
//! smoothed over twice the local edge, so a corner carries only the relief
//! its triangles can hold: `outline_m` out on the highest plate, as far in
//! in the deepest furrow, nothing where the smoothed height is the picture's
//! mean. The corners at one place move alike, so no crack opens at a seam
//! of the texture coordinates. The normals are then smoothed again from the
//! moved surface.
//!
//! This file uses only `bevy::math` and the standard library: a bake made
//! by other shaping code is stale in a development build (`bark_bake`).

use std::collections::HashMap;

use asset_odyssey::model::MeshIr;
use bevy::math::{Mat3, Mat4, Vec2, Vec3};

/// The bark's shape numbers (the bark file's `outline_m` and the cut's
/// numbers), with how its picture lies on the trunk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarkShape {
    /// How far the highest plate stands out of the trunk, and the deepest
    /// furrow sinks in, in metres.
    pub outline_m: f32,
    /// The longest edge near the walkable ground, the distance from it over
    /// which edges keep that length, the longest edge anywhere, and the
    /// distance from which edges are that long, in metres.
    pub near_piece_m: f32,
    pub near_m: f32,
    pub far_piece_m: f32,
    pub far_m: f32,
    /// The metres one repeat of the picture covers around the trunk, and how
    /// many times longer a repeat is up it.
    pub tile_m: f32,
    pub up_stretch: f32,
}

impl BarkShape {
    /// The longest edge at `distance` metres from the walkable ground.
    fn piece_at(&self, distance: f32) -> f32 {
        let far = self.far_piece_m.max(self.near_piece_m);
        let span = (self.far_m - self.near_m).max(0.01);
        let t = ((distance - self.near_m) / span).clamp(0.0, 1.0);
        self.near_piece_m * (far / self.near_piece_m).powf(t)
    }

    /// How far from the walkable ground the edges reach `far_piece_m`.
    fn far_reach(&self) -> f32 {
        self.far_m.max(self.near_m)
    }
}

/// How many times an edge may be halved.
const CUT_ROUNDS: usize = 10;

/// The bark's height map, with its smaller copies (each a quarter of the one
/// before, by the mean of four texels), down to one texel.
pub struct Heights {
    levels: Vec<(usize, usize, Vec<f32>)>,
    mean: f32,
}

impl Heights {
    /// The heights of a picture `width` by `height` texels, from 0 to 1, row
    /// by row from the top.
    pub fn new(width: usize, height: usize, values: Vec<f32>) -> Heights {
        let mut levels = vec![(width.max(1), height.max(1), values)];
        loop {
            let (w, h, data) = levels.last().expect("one level");
            if *w == 1 && *h == 1 {
                break;
            }
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let mut next = vec![0.0; nw * nh];
            for y in 0..nh {
                for x in 0..nw {
                    let mut sum = 0.0;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let sx = (x * 2 + dx).min(w - 1);
                        let sy = (y * 2 + dy).min(h - 1);
                        sum += data[sy * w + sx];
                    }
                    next[y * nw + x] = sum * 0.25;
                }
            }
            levels.push((nw, nh, next));
        }
        let mean = levels.last().expect("one level").2[0];
        Heights { levels, mean }
    }

    /// The picture's size, in texels.
    pub fn size(&self) -> (usize, usize) {
        (self.levels[0].0, self.levels[0].1)
    }

    /// The mean height of the picture.
    pub fn mean(&self) -> f32 {
        self.mean
    }

    fn bilinear(&self, level: usize, uv: Vec2) -> f32 {
        let (w, h, data) = &self.levels[level.min(self.levels.len() - 1)];
        let x = uv.x * *w as f32 - 0.5;
        let y = uv.y * *h as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |x: f32, y: f32| {
            let xi = (x as i64).rem_euclid(*w as i64) as usize;
            let yi = (y as i64).rem_euclid(*h as i64) as usize;
            data[yi * w + xi]
        };
        let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1.0, y0) * fx;
        let bottom = at(x0, y0 + 1.0) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0) * fx;
        top * (1.0 - fy) + bottom * fy
    }

    /// The height at `uv`, in repeats of the picture, smoothed over about
    /// `texels` texels.
    pub fn at(&self, uv: Vec2, texels: f32) -> f32 {
        let level = texels.max(1.0).log2().min((self.levels.len() - 1) as f32);
        let low = level.floor() as usize;
        let share = level - low as f32;
        let a = self.bilinear(low, uv);
        if share < 1.0e-3 {
            return a;
        }
        a * (1.0 - share) + self.bilinear(low + 1, uv) * share
    }
}

/// The walkable ground's triangles, sorted into square cells, to find how
/// far a point is from them.
pub struct Walk {
    cell: f32,
    triangles: Vec<[Vec3; 3]>,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

impl Walk {
    /// The walkable ground made of `triangles`, in the game's space (z up).
    pub fn new(triangles: Vec<[Vec3; 3]>) -> Walk {
        let cell = 2.0;
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, t) in triangles.iter().enumerate() {
            let low = t[0].min(t[1]).min(t[2]);
            let high = t[0].max(t[1]).max(t[2]);
            for cx in (low.x / cell).floor() as i32..=(high.x / cell).floor() as i32 {
                for cy in (low.y / cell).floor() as i32..=(high.y / cell).floor() as i32 {
                    cells.entry((cx, cy)).or_default().push(i as u32);
                }
            }
        }
        Walk {
            cell,
            triangles,
            cells,
        }
    }

    /// Whether `p` lies under a walkable triangle, hidden in the ground.
    pub fn under(&self, p: Vec3) -> bool {
        let cell = (
            (p.x / self.cell).floor() as i32,
            (p.y / self.cell).floor() as i32,
        );
        let Some(list) = self.cells.get(&cell) else {
            return false;
        };
        list.iter().any(|&i| {
            let [a, b, c] = self.triangles[i as usize];
            let (v0, v1, v2) = ((b - a).truncate(), (c - a).truncate(), (p - a).truncate());
            let det = v0.x * v1.y - v0.y * v1.x;
            if det.abs() < 1.0e-9 {
                return false;
            }
            let s = (v2.x * v1.y - v2.y * v1.x) / det;
            let t = (v0.x * v2.y - v0.y * v2.x) / det;
            if s < 0.0 || t < 0.0 || s + t > 1.0 {
                return false;
            }
            a.z + s * (b.z - a.z) + t * (c.z - a.z) > p.z + 0.02
        })
    }

    /// How far `p` is from the nearest walkable triangle, up to `reach`.
    pub fn distance(&self, p: Vec3, reach: f32) -> f32 {
        let span = (reach / self.cell).ceil() as i32;
        let (cx, cy) = (
            (p.x / self.cell).floor() as i32,
            (p.y / self.cell).floor() as i32,
        );
        let mut best = reach * reach;
        for x in cx - span..=cx + span {
            for y in cy - span..=cy + span {
                let Some(list) = self.cells.get(&(x, y)) else {
                    continue;
                };
                for &i in list {
                    let [a, b, c] = self.triangles[i as usize];
                    best = best.min(closest_on_triangle(p, a, b, c).distance_squared(p));
                }
            }
        }
        best.sqrt()
    }
}

/// The point of the triangle `a`, `b`, `c` nearest `p` (Ericson, Real-Time
/// Collision Detection, 5.1.5).
fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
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
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// The key of a corner's place, to a tenth of a millimetre.
pub(crate) fn place_key(p: [f32; 3]) -> [i64; 3] {
    p.map(|v| (f64::from(v) * 10_000.0).round() as i64)
}

/// Each corner's normal smoothed over every triangle that touches its
/// place, whichever corner of it a triangle names: the normals a flat-faced
/// prism would have if it were round.
pub(crate) fn smooth_normals(mesh: &MeshIr) -> Vec<Vec3> {
    let mut sums: HashMap<[i64; 3], Vec3> = HashMap::new();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| Vec3::from_array(mesh.positions[i as usize]));
        let face = (b - a).cross(c - a);
        for &i in triangle {
            *sums
                .entry(place_key(mesh.positions[i as usize]))
                .or_default() += face;
        }
    }
    mesh.positions
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let own = mesh
                .normals
                .get(i)
                .map_or(Vec3::Z, |n| Vec3::from_array(*n));
            sums.get(&place_key(*p))
                .and_then(|s| s.try_normalize())
                .unwrap_or(own)
        })
        .collect()
}

/// A tree mesh shaped: in its node's space, with each corner's height over
/// the tree's lowest corner as a share of `surface_bark::BARK_RISE_M`.
pub struct Shaped {
    pub mesh: MeshIr,
    pub rise: Vec<f32>,
    /// How far KOTOR's corners are from the walkable ground: the nearest,
    /// the median and the furthest, in metres (up to the cut's reach).
    pub distances: [f32; 3],
}

/// The tree `part` (in its node's space, `to_game` taking it to the game's
/// space, z up) shaped by `shape`, its picture's heights `heights` covering
/// `scale` repeats around the trunk per unit of its texture coordinates,
/// near the walkable ground `walk`. `rise_m` is the height the rise counts
/// up to.
pub fn shape(
    shape: &BarkShape,
    heights: &Heights,
    walk: &Walk,
    part: &MeshIr,
    to_game: Mat4,
    scale: f32,
    rise_m: f32,
) -> Shaped {
    let normal_to_game = Mat3::from_mat4(to_game).inverse().transpose();
    let mut mesh = part.clone();
    for p in &mut mesh.positions {
        *p = to_game.transform_point3(Vec3::from_array(*p)).to_array();
    }
    for n in &mut mesh.normals {
        *n = (normal_to_game * Vec3::from_array(*n))
            .normalize_or(Vec3::Z)
            .to_array();
    }
    let mut round = smooth_normals(&mesh);
    if mesh.normals.len() == mesh.positions.len() {
        for (n, r) in mesh.normals.iter_mut().zip(&round) {
            *n = r.to_array();
        }
    }
    let low = mesh
        .positions
        .iter()
        .map(|p| p[2])
        .fold(f32::INFINITY, f32::min);
    let reach = shape.far_reach();
    // Under the walkable ground no camera sees the bark: it is cut as if
    // it were far away.
    let mut distance: Vec<f32> = mesh
        .positions
        .iter()
        .map(|p| {
            let p = Vec3::from_array(*p);
            if walk.under(p) {
                reach
            } else {
                walk.distance(p, reach)
            }
        })
        .collect();
    let distances = {
        let mut sorted = distance.clone();
        sorted.sort_by(f32::total_cmp);
        let at = |share: f32| sorted.get(((sorted.len().saturating_sub(1)) as f32 * share) as usize).copied().unwrap_or(0.0);
        [at(0.0), at(0.5), at(1.0)]
    };
    cut(&mut mesh, &mut round, &mut distance, shape);

    // Each place moves once, by the height its first corner reads.
    let (width, height) = heights.size();
    let texels_per_m = Vec2::new(
        width as f32 / shape.tile_m,
        height as f32 / (shape.tile_m * shape.up_stretch),
    );
    let mut moved: HashMap<[i64; 3], Vec3> = HashMap::new();
    let has_uv = mesh.uv1.len() == mesh.positions.len();
    let positions: Vec<[f32; 3]> = (0..mesh.positions.len())
        .map(|i| {
            let p = Vec3::from_array(mesh.positions[i]);
            *moved.entry(place_key(mesh.positions[i])).or_insert_with(|| {
                if !has_uv || shape.outline_m <= 0.0 {
                    return p;
                }
                let uv = Vec2::from_array(mesh.uv1[i])
                    * scale
                    * Vec2::new(1.0, 1.0 / shape.up_stretch);
                let width_m = 2.0 * shape.piece_at(distance[i]);
                let texels = width_m * (texels_per_m.x * texels_per_m.y).sqrt();
                let h = heights.at(uv, texels);
                let push = (2.0 * (h - heights.mean())).clamp(-1.0, 1.0) * shape.outline_m;
                p + round[i] * push
            })
        })
        .map(|p| p.to_array())
        .collect();
    mesh.positions = positions;
    let normals = smooth_normals(&mesh);
    let rise = mesh
        .positions
        .iter()
        .map(|p| ((p[2] - low) / rise_m).clamp(0.0, 1.0))
        .collect();

    // Back to the node's space.
    let to_node = to_game.inverse();
    let normal_to_node = Mat3::from_mat4(to_game).transpose();
    for p in &mut mesh.positions {
        *p = to_node.transform_point3(Vec3::from_array(*p)).to_array();
    }
    mesh.normals = normals
        .iter()
        .map(|n| (normal_to_node * *n).normalize_or(Vec3::Z).to_array())
        .collect();
    Shaped {
        mesh,
        rise,
        distances,
    }
}

/// `mesh` with every edge longer than the shape asks at its ends' mean
/// distance from the walkable ground halved, round after round, each new
/// corner pushed from the edge's middle onto the round surface its two
/// ends' `round` normals describe: the mean of the middle's projections
/// onto the planes through each end square to its normal (Phong
/// tessellation). Whether an edge is cut, and where its new corner goes,
/// depend on its ends' places, round normals and distances alone, so the
/// triangles on either side of a seam cut it alike and no crack opens.
fn cut(mesh: &mut MeshIr, round: &mut Vec<Vec3>, distance: &mut Vec<f32>, shape: &BarkShape) {
    let has_normals = mesh.normals.len() == mesh.positions.len();
    let has_uv1 = mesh.uv1.len() == mesh.positions.len();
    let has_uv2 = mesh.uv2.len() == mesh.positions.len();
    let long = |mesh: &MeshIr, distance: &[f32], a: u32, b: u32| {
        let piece = shape.piece_at((distance[a as usize] + distance[b as usize]) * 0.5);
        Vec3::from_array(mesh.positions[a as usize])
            .distance_squared(Vec3::from_array(mesh.positions[b as usize]))
            > piece * piece
    };
    for _ in 0..CUT_ROUNDS {
        let triangles: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
        let flags: Vec<[bool; 3]> = triangles
            .iter()
            .map(|&[a, b, c]| {
                [
                    long(mesh, distance, a, b),
                    long(mesh, distance, b, c),
                    long(mesh, distance, c, a),
                ]
            })
            .collect();
        if !flags.iter().any(|f| f.iter().any(|&x| x)) {
            break;
        }
        let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
        let mut middle = |mesh: &mut MeshIr,
                          round: &mut Vec<Vec3>,
                          distance: &mut Vec<f32>,
                          a: u32,
                          b: u32|
         -> u32 {
            *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                // The ends in an order of their places, so both sides of a
                // seam reckon alike.
                let (a, b) = if place_key(mesh.positions[a as usize])
                    <= place_key(mesh.positions[b as usize])
                {
                    (a as usize, b as usize)
                } else {
                    (b as usize, a as usize)
                };
                let (pa, pb) = (
                    Vec3::from_array(mesh.positions[a]),
                    Vec3::from_array(mesh.positions[b]),
                );
                let (na, nb) = (round[a], round[b]);
                let m = (pa + pb) * 0.5;
                let onto_a = m - na * (m - pa).dot(na);
                let onto_b = m - nb * (m - pb).dot(nb);
                mesh.positions.push(((onto_a + onto_b) * 0.5).to_array());
                round.push((na + nb).normalize_or(na));
                distance.push((distance[a] + distance[b]) * 0.5);
                if has_normals {
                    let n = (Vec3::from_array(mesh.normals[a]) + Vec3::from_array(mesh.normals[b]))
                        .normalize_or(na);
                    mesh.normals.push(n.to_array());
                }
                if has_uv1 {
                    mesh.uv1.push(
                        ((Vec2::from_array(mesh.uv1[a]) + Vec2::from_array(mesh.uv1[b])) * 0.5)
                            .to_array(),
                    );
                }
                if has_uv2 {
                    mesh.uv2.push(
                        ((Vec2::from_array(mesh.uv2[a]) + Vec2::from_array(mesh.uv2[b])) * 0.5)
                            .to_array(),
                    );
                }
                (mesh.positions.len() - 1) as u32
            })
        };
        let mut indices = Vec::with_capacity(mesh.indices.len() * 2);
        for ([a, b, c], [ab, bc, ca]) in triangles.into_iter().zip(flags) {
            let mut m = |x, y| middle(mesh, round, distance, x, y);
            match (ab, bc, ca) {
                (false, false, false) => indices.extend([a, b, c]),
                (true, false, false) => {
                    let mab = m(a, b);
                    indices.extend([a, mab, c, mab, b, c]);
                }
                (false, true, false) => {
                    let mbc = m(b, c);
                    indices.extend([a, b, mbc, a, mbc, c]);
                }
                (false, false, true) => {
                    let mca = m(c, a);
                    indices.extend([a, b, mca, mca, b, c]);
                }
                (true, true, false) => {
                    let mab = m(a, b);
                    let mbc = m(b, c);
                    indices.extend([mab, b, mbc, a, mab, mbc, a, mbc, c]);
                }
                (false, true, true) => {
                    let mbc = m(b, c);
                    let mca = m(c, a);
                    indices.extend([mca, mbc, c, a, b, mbc, a, mbc, mca]);
                }
                (true, false, true) => {
                    let mab = m(a, b);
                    let mca = m(c, a);
                    indices.extend([a, mab, mca, mab, b, c, mab, c, mca]);
                }
                (true, true, true) => {
                    let mab = m(a, b);
                    let mbc = m(b, c);
                    let mca = m(c, a);
                    indices.extend([a, mab, mca, mab, b, mbc, mca, mbc, c, mab, mbc, mca]);
                }
            }
        }
        mesh.indices = indices;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A smoothed height of a picture that is the same everywhere is that
    /// value, whatever the smoothing.
    #[test]
    fn an_even_picture_reads_even() {
        let heights = Heights::new(8, 4, vec![0.25; 32]);
        for texels in [1.0, 3.0, 100.0] {
            assert!((heights.at(Vec2::new(0.3, 0.7), texels) - 0.25).abs() < 1.0e-6);
        }
        assert!((heights.mean() - 0.25).abs() < 1.0e-6);
    }

    /// The nearest point of a triangle to a point above its inside is the
    /// point under it, and to a point past a corner, that corner.
    #[test]
    fn the_nearest_point_of_a_triangle() {
        let (a, b, c) = (Vec3::ZERO, Vec3::X * 2.0, Vec3::Y * 2.0);
        let under = closest_on_triangle(Vec3::new(0.5, 0.5, 3.0), a, b, c);
        assert!(under.distance(Vec3::new(0.5, 0.5, 0.0)) < 1.0e-6);
        assert_eq!(closest_on_triangle(Vec3::new(-1.0, -1.0, 0.0), a, b, c), a);
    }
}
