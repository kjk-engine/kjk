//! Baked light for a room's meshes without a lightmap, in an area drawn
//! with its bake (`LoadedScene::baked`, the options' Enhanced Lightmaps).
//!
//! Such a mesh (`kjk_game::lights::Lighting::room_flat`) is static, so the shader
//! gives it no ambient light, and the trial takes the game's lamps that lit
//! it away. Only its own self-illumination was left. The Refugee Landing
//! Pad (301nara) fills the hole in its floor under the Ebon Hawk with one,
//! a grate panel of `nar_tr03` with a self-illumination of 0.3, and it
//! showed as a black rectangle in the lit floor (10 December 2026).
//!
//! A vertex of such a mesh that lies in the plane of a lightmapped surface
//! of the same room takes that surface's baked light, read at the nearest
//! point of it. The panel then shows the light of the floor around it. The
//! mesh takes the light as its vertex colour, as a placeable that the bake
//! lit does (`placeable_light`), and the shader reads it in place of the
//! probes (`odyssey_bindings.wesl`'s `VERTEX_LIGHT`). A mesh that is not in the plane
//! of any lightmapped surface, a lamp hung in the air, keeps its light as
//! it was. An area whose bake asks for its unlit rooms to be dark
//! (`AreaLight::dark_unlit`, Nar Shaddaa's tunnels) is left out.
//!
//! A generated trunk is no such surface. Its lightmap, which its rebuilt
//! limbs share, holds thousands of small triangles facing every way, so the
//! plane of one of them passes through nearly any vertex within reach. With
//! the trunks among the surfaces, the glowing bamboo of Dxun's shade corner
//! took the trunk's dark light and lost its glow (2026-12-19).
//!
//! A mesh with a look of its own keeps it (`takes_light`): one that glows
//! in a colour or brightly, a lamp the fitted lights switch on, and one
//! whose vertex colours fade it. A mesh that takes the light loses its dim
//! grey glow, which would only add to the floor's light.

use std::collections::BTreeMap;

use asset_odyssey::model::{Matrix, MeshIr, ModelIr};
use asset_odyssey::texture::{Encoding, TextureIr};
use bevy::math::Vec3;

use kjk_game::stored_fill::StoredTexels;

/// A vertex is in a surface's plane when it is at most this far off it
/// (metres).
const PLANE_GAP: f32 = 0.15;
/// A surface is the vertex's own way when their normals' cosine is at
/// least this.
const SAME_WAY: f32 = 0.8;
/// The farthest point of a surface a vertex reads its light from (metres).
const REACH: f32 = 20.0;
/// The share of a mesh's vertices that must find a surface for the mesh to
/// take the light. The rest take the mean of the others.
const FOUND_SHARE: f32 = 0.75;
/// The shader shows a lightmap stored as 8 bits at twice its level, and a
/// `.klm` one at its level (`odyssey_bindings.wesl`'s `BAKED_GAIN`). A vertex's
/// light is stored as the 8-bit lightmaps are.
const BAKED_GAIN: f32 = 2.0;

/// One lightmapped triangle in the model's space.
struct Lit<'a> {
    corners: [Vec3; 3],
    uv2: [[f32; 2]; 3],
    normal: Vec3,
    map: &'a (StoredTexels, f32),
}

/// Whether mesh `part` of room `ir` is drawn as `Lighting::room_flat`.
pub fn is_room_flat(ir: &ModelIr, part: &MeshIr) -> bool {
    part.lightmap.is_none() && !part.referenced && !ir.in_room_object(part)
}

/// The brightest self-illumination a mesh may have and still take the
/// bake's light. `nar_tr03`'s 0.3 is a dim fill. A brighter glow is a lamp
/// or a screen, which shows its own light.
const DIM_GLOW: f32 = 0.5;
/// The most a grey self-illumination's channels differ. A glow in a colour
/// (Peragus' pink kolto tank plates) is the mesh's own look.
const GREY_SPREAD: f32 = 0.02;

/// Whether a room's mesh that `light` found the bake's light for shows it.
/// A mesh keeps its own look when it glows in a colour or brightly
/// (`glow`), when it is a lamp that the fitted lights switch on
/// (`switched`), or when its vertex colours fade it (`vertex_alpha`, a
/// `BlendVertex` or `Lighten` surface), since the light would replace them.
pub fn takes_light(glow: [f32; 3], switched: bool, vertex_alpha: bool) -> bool {
    let most = glow[0].max(glow[1]).max(glow[2]);
    let least = glow[0].min(glow[1]).min(glow[2]);
    !switched && !vertex_alpha && most <= DIM_GLOW && most - least <= GREY_SPREAD
}

/// The light of each vertex of each mesh of `draw` that is drawn as
/// `room_flat` and lies in the plane of a lightmapped mesh of `draw`, by
/// the mesh's number. `trunks` marks the meshes of `draw` that a generator
/// made (`replacement::generated_trunks`), whose lightmaps are left out.
/// `irs` holds the lightmaps the room is drawn with, the bake's.
pub fn light(
    ir: &ModelIr,
    draw: &[MeshIr],
    trunks: Option<&[Option<kjk_game::replacement::Trunk>]>,
    irs: &BTreeMap<String, TextureIr>,
) -> Vec<Option<Vec<[f32; 3]>>> {
    let mut found = vec![None; draw.len()];
    if !draw.iter().any(|part| is_room_flat(ir, part)) {
        return found;
    }
    let world = |part: &MeshIr| -> Matrix {
        ir.nodes
            .get(part.node)
            .map_or(asset_odyssey::model::IDENTITY, |node| node.world)
    };
    let trunk_maps: std::collections::BTreeSet<&str> = (trunks.into_iter().flatten())
        .zip(draw)
        .filter(|(trunk, _)| trunk.is_some())
        .filter_map(|(_, part)| part.lightmap.as_deref())
        .collect();
    let mut maps: BTreeMap<&str, Option<(StoredTexels, f32)>> = BTreeMap::new();
    for part in draw {
        if let Some(name) = part
            .lightmap
            .as_deref()
            .filter(|name| !trunk_maps.contains(name))
        {
            maps.entry(name).or_insert_with(|| {
                let texture = irs.get(name)?;
                let scale = if texture.encoding == Encoding::Rgba16Float {
                    1.0 / BAKED_GAIN
                } else {
                    1.0
                };
                Some((StoredTexels::of(texture)?, scale))
            });
        }
    }
    let mut lit = Vec::new();
    for part in draw {
        let Some(Some(map)) = part.lightmap.as_deref().and_then(|name| maps.get(name)) else {
            continue;
        };
        if part.uv2.len() != part.positions.len() {
            continue;
        }
        let m = world(part);
        let points: Vec<Vec3> = (part.positions.iter())
            .map(|p| Vec3::from_array(transform_point(&m, *p)))
            .collect();
        for tri in part.indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|k| k as usize);
            if a.max(b).max(c) >= points.len() {
                continue;
            }
            let corners = [points[a], points[b], points[c]];
            let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
            if normal.length_squared() < 1e-10 {
                continue;
            }
            lit.push(Lit {
                corners,
                uv2: [part.uv2[a], part.uv2[b], part.uv2[c]],
                normal: normal.normalize(),
                map,
            });
        }
    }
    if lit.is_empty() {
        return found;
    }
    for (index, part) in draw.iter().enumerate() {
        if !is_room_flat(ir, part) || part.positions.is_empty() {
            continue;
        }
        let m = world(part);
        let points: Vec<Vec3> = (part.positions.iter())
            .map(|p| Vec3::from_array(transform_point(&m, *p)))
            .collect();
        // Only the triangles within reach of the mesh's box are read, so a
        // room's load does not pass over all its lightmapped triangles for
        // every vertex.
        let (low, high) = points.iter().fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(low, high), p| (low.min(*p), high.max(*p)),
        );
        let (low, high) = (low - REACH, high + REACH);
        let near: Vec<&Lit> = (lit.iter())
            .filter(|tri| {
                let tri_low = tri.corners[0].min(tri.corners[1]).min(tri.corners[2]);
                let tri_high = tri.corners[0].max(tri.corners[1]).max(tri.corners[2]);
                tri_low.cmple(high).all() && tri_high.cmpge(low).all()
            })
            .collect();
        let near = Tree::new(near);
        let mut light: Vec<Option<[f32; 3]>> = Vec::with_capacity(points.len());
        for (k, at) in points.iter().enumerate() {
            let normal = part
                .normals
                .get(k)
                .map(|n| Vec3::from_array(transform_dir(&m, *n)));
            light.push(near.read(*at, normal));
        }
        let hits: Vec<[f32; 3]> = light.iter().flatten().copied().collect();
        if (hits.len() as f32) < FOUND_SHARE * light.len() as f32 {
            continue;
        }
        let mean = hits
            .iter()
            .fold([0.0; 3], |sum, c| [0, 1, 2].map(|i| sum[i] + c[i]))
            .map(|c| c / hits.len() as f32);
        found[index] = Some(light.into_iter().map(|c| c.unwrap_or(mean)).collect());
    }
    found
}

/// The most triangles in a leaf of the tree.
const LEAF: usize = 4;
/// Slack for the rounding of a node's bounds, so that they leave no triangle
/// out that the exact tests would take.
const SLACK: f32 = 1e-3;

/// What the triangles under a node have in common.
#[derive(Clone, Copy)]
struct Bounds {
    low: Vec3,
    high: Vec3,
    normal_low: Vec3,
    normal_high: Vec3,
}

/// Triangles in a tree by their place, for the nearest one whose plane holds
/// a point. The rebuilt sandcrawler of the Dune Sea has 1.7 million of them
/// in one room. A pass over all of them for each vertex took 20 seconds.
struct Tree<'a> {
    /// In the tree's order, each with its number in the room's order.
    lit: Vec<(u32, &'a Lit<'a>)>,
    /// The bounds of each node. The halves of node `n` are `2n + 1` and
    /// `2n + 2`, each over half of its triangles.
    nodes: Vec<Bounds>,
}

impl<'a> Tree<'a> {
    fn new(lit: Vec<&'a Lit<'a>>) -> Tree<'a> {
        let mut lit: Vec<(u32, &Lit)> = (0..).zip(lit).collect();
        let mut nodes = Vec::new();
        if !lit.is_empty() {
            build(&mut lit, 0, &mut nodes);
        }
        Tree { lit, nodes }
    }

    /// The baked light at the nearest point of the triangles whose plane
    /// holds `at` and that face the way of `normal`. Of two as near, the
    /// first in the room's order gives it.
    fn read(&self, at: Vec3, normal: Option<Vec3>) -> Option<[f32; 3]> {
        let mut best: Option<(f32, u32, &Lit, [f32; 3])> = None;
        let mut open = vec![(0, 0, self.lit.len())];
        while let Some((node, first, count)) = open.pop() {
            if count == 0 || !self.nodes[node].may_hold(at, normal, best.map_or(REACH, |b| b.0)) {
                continue;
            }
            if count > LEAF {
                let half = count / 2;
                let (left, right) = (2 * node + 1, 2 * node + 2);
                let mut halves = [(left, first, half), (right, first + half, count - half)];
                // The nearer half is read first, so that it rules out more.
                if self.nodes[left].distance(at) < self.nodes[right].distance(at) {
                    halves.reverse();
                }
                open.extend(halves);
                continue;
            }
            for &(number, tri) in &self.lit[first..first + count] {
                if normal.is_some_and(|n| n.dot(tri.normal) < SAME_WAY)
                    || (at - tri.corners[0]).dot(tri.normal).abs() > PLANE_GAP
                {
                    continue;
                }
                let (point, weights) = closest(tri.corners, at);
                let distance = point.distance(at);
                if distance > REACH || best.is_some_and(|(d, n, _, _)| (d, n) <= (distance, number))
                {
                    continue;
                }
                best = Some((distance, number, tri, weights));
            }
        }
        let (_, _, tri, w) = best?;
        let u = w[0] * tri.uv2[0][0] + w[1] * tri.uv2[1][0] + w[2] * tri.uv2[2][0];
        let v = w[0] * tri.uv2[0][1] + w[1] * tri.uv2[1][1] + w[2] * tri.uv2[2][1];
        let (texels, scale) = tri.map;
        Some((texels.at(u, v) * *scale).to_array())
    }
}

/// Fills node `node` over `lit`, and the nodes below it.
fn build(lit: &mut [(u32, &Lit)], node: usize, nodes: &mut Vec<Bounds>) {
    let none = Bounds {
        low: Vec3::splat(f32::MAX),
        high: Vec3::splat(f32::MIN),
        normal_low: Vec3::splat(f32::MAX),
        normal_high: Vec3::splat(f32::MIN),
    };
    let bounds = lit.iter().fold(none, |all, (_, tri)| {
        let [a, b, c] = tri.corners;
        Bounds {
            low: all.low.min(a).min(b).min(c),
            high: all.high.max(a).max(b).max(c),
            normal_low: all.normal_low.min(tri.normal),
            normal_high: all.normal_high.max(tri.normal),
        }
    });
    if nodes.len() <= node {
        nodes.resize(node + 1, none);
    }
    nodes[node] = bounds;
    if lit.len() <= LEAF {
        return;
    }
    let size = bounds.high - bounds.low;
    let axis = size.max_position();
    let half = lit.len() / 2;
    lit.select_nth_unstable_by(half, |a, b| {
        let middle = |tri: &Lit| tri.corners[0][axis] + tri.corners[1][axis] + tri.corners[2][axis];
        middle(a.1).total_cmp(&middle(b.1))
    });
    let (left, right) = lit.split_at_mut(half);
    build(left, 2 * node + 1, nodes);
    build(right, 2 * node + 2, nodes);
}

impl Bounds {
    /// How far `at` is from the box.
    fn distance(&self, at: Vec3) -> f32 {
        (self.low - at).max(at - self.high).max(Vec3::ZERO).length()
    }

    /// Whether a triangle under the node may be within `reach` of `at`, face
    /// the way of `normal` and hold `at` in its plane.
    fn may_hold(&self, at: Vec3, normal: Option<Vec3>, reach: f32) -> bool {
        if self.distance(at) > reach + SLACK {
            return false;
        }
        // The most and the least of a sum of products, part by part.
        if let Some(n) = normal {
            let most = (n * self.normal_low)
                .max(n * self.normal_high)
                .element_sum();
            if most < SAME_WAY - SLACK {
                return false;
            }
        }
        let (from, to) = (at - self.high, at - self.low);
        let parts = [
            from * self.normal_low,
            from * self.normal_high,
            to * self.normal_low,
            to * self.normal_high,
        ];
        let least = parts.into_iter().fold(Vec3::MAX, Vec3::min).element_sum();
        let most = parts.into_iter().fold(Vec3::MIN, Vec3::max).element_sum();
        least <= PLANE_GAP + SLACK && most >= -PLANE_GAP - SLACK
    }
}

/// Applies a row-major matrix to a point.
fn transform_point(m: &Matrix, p: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
}

/// Applies a row-major matrix's rotation to a direction, renormalised.
fn transform_dir(m: &Matrix, d: [f32; 3]) -> [f32; 3] {
    let v = [0, 1, 2].map(|r| m[r][0] * d[0] + m[r][1] * d[1] + m[r][2] * d[2]);
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-12 {
        v.map(|c| c / len)
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// The point of triangle `t` nearest `p`, and its barycentric weights
/// (Ericson, Real-Time Collision Detection, 5.1.5).
fn closest(t: [Vec3; 3], p: Vec3) -> (Vec3, [f32; 3]) {
    let [a, b, c] = t;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}
