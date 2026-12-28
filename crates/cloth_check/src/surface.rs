//! The true triangle mesh of a body or of a garment in motion, and how deep a
//! point lies in it. Nothing here uses the shapes that the solver collides
//! with, so the numbers show the solver's own faults too.

use std::collections::HashMap;

use asset_odyssey::model::ModelIr;
use glam::{Affine3A, Vec3, Vec3A};
use loose_wear::skin::to_mat4;

/// The side of the boxes that sort the points, in metres.
const BOX: f32 = 0.03;
/// How many boxes around a point are searched. A point deeper than this has
/// the depth of the search.
const RINGS: i32 = 2;

/// A mesh of the model on its bones.
pub struct Skin {
    pub mesh: usize,
    joints: Vec<(usize, Affine3A)>,
    points: Vec<(Vec3A, Vec3A)>,
    load: Vec<([u16; 4], [f32; 4])>,
}

impl Skin {
    pub fn new(ir: &ModelIr, mesh: usize) -> Option<Skin> {
        let own = &ir.meshes[mesh];
        let skin = own.skin.as_ref()?;
        Some(Skin {
            mesh,
            joints: (skin.joints.iter().zip(&skin.inverse_binds))
                .map(|(&node, bind)| (node, Affine3A::from_mat4(to_mat4(bind))))
                .collect(),
            points: (own.positions.iter().zip(&own.normals))
                .map(|(p, n)| (Vec3A::from_array(*p), Vec3A::from_array(*n)))
                .collect(),
            load: (skin.vertex_joints.iter().zip(&skin.vertex_weights))
                .map(|(j, w)| (*j, *w))
                .collect(),
        })
    }

    /// The places and the normals on the nodes `world`.
    pub fn posed(&self, world: &[Affine3A]) -> Vec<(Vec3, Vec3)> {
        let bones: Vec<Affine3A> = (self.joints.iter())
            .map(|(node, bind)| world[*node] * *bind)
            .collect();
        (self.points.iter().zip(&self.load))
            .map(|(&(p, n), (joints, weights))| {
                let (mut place, mut normal, mut sum) = (Vec3A::ZERO, Vec3A::ZERO, 0.0);
                for (&joint, &w) in joints.iter().zip(weights) {
                    if w > 0.0 {
                        let bone = &bones[usize::from(joint)];
                        place += bone.transform_point3a(p) * w;
                        normal += bone.transform_vector3a(n) * w;
                        sum += w;
                    }
                }
                ((place / sum).into(), normal.normalize_or(Vec3A::Z).into())
            })
            .collect()
    }
}

/// A closed surface made of several meshes, joined along their cuts.
pub struct Surface {
    /// The place of each mesh in the list that `Shape::new` gets, and the
    /// joined point of each of its points.
    parts: Vec<(usize, Vec<u32>)>,
    triangles: Vec<[u32; 3]>,
    /// The triangles around each joined point.
    around: Vec<Vec<u32>>,
    /// The limb of each joined point: the trunk, an arm or a leg.
    limb: Vec<u8>,
}

/// How a point lies in a surface.
#[derive(Clone, Copy)]
pub struct Depth {
    /// In metres. A point outside has a depth below 0.
    pub deep: f32,
    /// Whether another limb of the body lies in the surface at the same place,
    /// such as an upper arm that is pressed into the trunk. Cloth between the
    /// two cannot be seen.
    pub folded: bool,
}

/// The limb that a bone belongs to: 0 for the trunk and the head, 1 and 2 for the
/// left and the right arm, 3 and 4 for the legs.
pub fn limb(name: &str) -> u8 {
    let name = name.to_ascii_lowercase();
    let side = u8::from(name.starts_with('r'));
    let has = |parts: &[&str]| parts.iter().any(|part| name[1..].contains(part));
    match name.starts_with(['l', 'r']) {
        true if has(&["hand", "fngr", "finger", "thumb", "forearm", "bicep"]) => 1 + side,
        true if has(&["foot", "toe", "shin", "thigh"]) => 3 + side,
        _ => 0,
    }
}

/// The limb that a node belongs to. A helper bone of the new bodies, such as `rhlp_elbow_g`, belongs
/// to the limb that it hangs on. `loose_wear` follows the same rule.
pub fn limb_of(ir: &ModelIr, mut node: usize) -> u8 {
    while ir.nodes[node].name.to_ascii_lowercase().contains("hlp_") {
        let Some(parent) = ir.nodes[node].parent else {
            break;
        };
        node = parent;
    }
    limb(&ir.nodes[node].name)
}

impl Surface {
    pub fn new(ir: &ModelIr, meshes: &[usize]) -> Surface {
        Surface::of(ir, meshes, |_, _| true)
    }

    /// The triangles of the meshes for which `counts` is true. It gets the number of the
    /// mesh and the corners.
    pub fn of(
        ir: &ModelIr,
        meshes: &[usize],
        counts: impl Fn(usize, &[u32; 3]) -> bool,
    ) -> Surface {
        let mut known: HashMap<[i32; 3], u32> = HashMap::new();
        let mut parts = Vec::new();
        let mut triangles = Vec::new();
        let mut limbs = HashMap::new();
        for &mesh in meshes {
            let own = &ir.meshes[mesh];
            let ids: Vec<u32> = (own.positions.iter())
                .map(|p| {
                    let key = p.map(|x| (x / 2e-5).round() as i32);
                    let next = known.len() as u32;
                    *known.entry(key).or_insert(next)
                })
                .collect();
            if let Some(skin) = &own.skin {
                for (&id, (joints, weights)) in ids
                    .iter()
                    .zip(skin.vertex_joints.iter().zip(&skin.vertex_weights))
                {
                    let most = (0..4)
                        .max_by(|&a, &b| weights[a].total_cmp(&weights[b]))
                        .unwrap_or(0);
                    limbs.insert(id, limb_of(ir, skin.joints[usize::from(joints[most])]));
                }
            }
            for t in own.indices.as_chunks::<3>().0 {
                if !counts(mesh, t) {
                    continue;
                }
                let t = t.map(|k| ids[k as usize]);
                if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                    triangles.push(t);
                }
            }
            parts.push((mesh, ids));
        }
        let mut around = vec![Vec::new(); known.len()];
        for (at, t) in triangles.iter().enumerate() {
            for &k in t {
                around[k as usize].push(at as u32);
            }
        }
        let limb = (0..known.len() as u32)
            .map(|k| limbs.get(&k).copied().unwrap_or(0))
            .collect();
        Surface {
            parts,
            triangles,
            around,
            limb,
        }
    }

    /// Turns the side of a cape that faces away from the body into a surface that has its
    /// inside there. So a point that came through the cape lies in this surface. `rest`
    /// has the points at rest, and `middle` is a place on the upright line through the
    /// body.
    pub fn over(
        ir: &ModelIr,
        meshes: &[usize],
        rest: &[Vec<(Vec3, Vec3)>],
        middle: Vec3,
    ) -> Surface {
        let mut out = Surface::new(ir, meshes);
        let mut place = vec![Vec3::ZERO; out.around.len()];
        for (mesh, ids) in &out.parts {
            for (&id, (p, _)) in ids.iter().zip(&rest[*mesh]) {
                place[id as usize] = *p;
            }
        }
        out.triangles.retain_mut(|t| {
            let [a, b, c] = t.map(|k| place[k as usize]);
            let way = ((a + b + c) / 3.0 - middle) * Vec3::new(1.0, 1.0, 0.0);
            t.swap(1, 2);
            (b - a).cross(c - a).dot(way) > 0.0
        });
        out.around.iter_mut().for_each(Vec::clear);
        for (at, t) in out.triangles.iter().enumerate() {
            for &k in t {
                out.around[k as usize].push(at as u32);
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// The surface where `posed` has the points of each mesh of the model.
    pub fn shape<'a>(&'a self, posed: &[Vec<(Vec3, Vec3)>]) -> Shape<'a> {
        let mut place = vec![Vec3A::ZERO; self.around.len()];
        for (mesh, ids) in &self.parts {
            for (&id, (p, _)) in ids.iter().zip(&posed[*mesh]) {
                place[id as usize] = (*p).into();
            }
        }
        let mut normal = vec![Vec3A::ZERO; place.len()];
        for t in &self.triangles {
            let [a, b, c] = t.map(|k| place[k as usize]);
            let n = (b - a).cross(c - a);
            for &k in t {
                normal[k as usize] += n;
            }
        }
        normal.iter_mut().for_each(|n| *n = n.normalize_or_zero());
        let used = |k: usize| !self.around[k].is_empty();
        let low = (place.iter().enumerate().filter(|x| used(x.0)))
            .fold(Vec3A::splat(f32::MAX), |low, (_, p)| low.min(*p));
        let high = (place.iter().enumerate().filter(|x| used(x.0)))
            .fold(Vec3A::splat(f32::MIN), |high, (_, p)| high.max(*p));
        let size = ((high - low) / BOX).floor().max(Vec3A::ZERO).as_ivec3() + glam::IVec3::ONE;
        let cells = (size.x * size.y * size.z) as usize;
        let cell = |p: Vec3A| {
            let c = ((p - low) / BOX).as_ivec3();
            (c.x + size.x * (c.y + size.y * c.z)) as usize
        };
        let mut start = vec![0u32; cells + 1];
        for (_, p) in place.iter().enumerate().filter(|x| used(x.0)) {
            start[cell(*p) + 1] += 1;
        }
        for k in 0..cells {
            start[k + 1] += start[k];
        }
        let mut next = start.clone();
        let mut inside = vec![0u32; start[cells] as usize];
        for (k, p) in place.iter().enumerate().filter(|x| used(x.0)) {
            let slot = &mut next[cell(*p)];
            inside[*slot as usize] = k as u32;
            *slot += 1;
        }
        Shape {
            surface: self,
            place,
            normal,
            low,
            size,
            start,
            inside,
        }
    }
}

/// A surface in one pose.
pub struct Shape<'a> {
    surface: &'a Surface,
    place: Vec<Vec3A>,
    normal: Vec<Vec3A>,
    low: Vec3A,
    size: glam::IVec3,
    start: Vec<u32>,
    inside: Vec<u32>,
}

impl Shape<'_> {
    /// How `p` lies in the surface. None when the surface is far away.
    pub fn depth(&self, p: Vec3) -> Option<Depth> {
        let p = Vec3A::from(p);
        let at = ((p - self.low) / BOX).floor().as_ivec3();
        let (low, high) = (at - RINGS, at + RINGS);
        if high.cmplt(glam::IVec3::ZERO).any() || low.cmpge(self.size).any() {
            return None;
        }
        let (low, high) = (low.max(glam::IVec3::ZERO), high.min(self.size - 1));
        let mut best = (f32::MAX, u32::MAX);
        for z in low.z..=high.z {
            for y in low.y..=high.y {
                let row = self.size.x * (y + self.size.y * z);
                let (from, to) = (
                    self.start[(row + low.x) as usize],
                    self.start[(row + high.x) as usize + 1],
                );
                for &k in &self.inside[from as usize..to as usize] {
                    let far = self.place[k as usize].distance_squared(p);
                    if far < best.0 {
                        best = (far, k);
                    }
                }
            }
        }
        if best.1 == u32::MAX {
            return None;
        }
        let mut near = (f32::MAX, 0.0, Vec3A::ZERO, Vec3A::ZERO);
        for &t in &self.surface.around[best.1 as usize] {
            let t = self.surface.triangles[t as usize];
            let [a, b, c] = t.map(|k| self.place[k as usize]);
            let [u, v, w] = closest(p, a, b, c);
            let on = a * u + b * v + c * w;
            let way = p - on;
            let far = way.length_squared();
            if far < near.0 {
                let [na, nb, nc] = t.map(|k| self.normal[k as usize]);
                let n = na * u + nb * v + nc * w;
                near = (far, way.dot(n), on, n);
            }
        }
        // The way from the surface to a place inside goes straight in. A
        // place beside the open end of a sleeve or of the neck lies sideways
        // of the nearest point.
        let far = near.0.sqrt();
        if near.1 >= -0.5 * far {
            return Some(Depth {
                deep: -far,
                folded: false,
            });
        }
        let own = self.surface.limb[best.1 as usize];
        let mut folded = false;
        for z in low.z..=high.z {
            for y in low.y..=high.y {
                let row = self.size.x * (y + self.size.y * z);
                let (from, to) = (
                    self.start[(row + low.x) as usize],
                    self.start[(row + high.x) as usize + 1],
                );
                folded |= self.inside[from as usize..to as usize].iter().any(|&k| {
                    let q = self.place[k as usize];
                    self.surface.limb[k as usize] != own
                        && q.distance_squared(p) < 0.025 * 0.025
                        && (q - near.2).dot(near.3) < 0.0
                        && self.normal[k as usize].dot(near.3) < 0.0
                });
            }
        }
        Some(Depth { deep: far, folded })
    }
}

/// The parts of the three corners at the point of a triangle closest to `p`
/// (Ericson, "Real-Time Collision Detection", 5.1.5).
fn closest(p: Vec3A, a: Vec3A, b: Vec3A, c: Vec3A) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return [0.0, 1.0, 0.0];
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [1.0 - v, v, 0.0];
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return [0.0, 0.0, 1.0];
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [1.0 - w, 0.0, w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [0.0, 1.0 - w, w];
    }
    let sum = 1.0 / (va + vb + vc);
    let (v, w) = (vb * sum, vc * sum);
    [1.0 - v - w, v, w]
}
