//! Puts the sums of a slider bank onto a loaded model: its points, its
//! normals, its bones at rest and the bind matrices of its skins.
//!
//! The model stays an `asset_odyssey::model::ModelIr` as the game loads it.
//! The preview and the bake both use this file, so a baked character has the
//! same shape as the live one.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use asset_odyssey::model::{Matrix, MeshIr, ModelIr, matrix};
use glam::{Quat, Vec3};

use crate::bank::{Bank, BankSum, Changes, Side};
pub use crate::dressing::whole_name;

/// One mesh of the model that the bank moves.
#[derive(Debug, Clone)]
struct Part {
    /// Its place in `ModelIr::meshes`.
    mesh: usize,
    /// Its place in `Bank::meshes`.
    bank: usize,
}

/// A model with the bank's meshes and bones found in it. `base` is the model
/// as its file has it.
#[derive(Debug, Clone)]
pub struct Bound {
    pub base: Arc<ModelIr>,
    parts: Vec<Part>,
    /// For each bone in `Bank::nodes`, its node in the model.
    nodes: Vec<Option<usize>>,
    surfaces: Vec<Surface>,
}

/// The mesh of the face, without the packer's ending.
const FACE: &str = "hd_face";

/// Whether a mesh is skin or underwear, whose normals follow its shape. The
/// other parts of a head (eyes, teeth, lashes, brows) are open strips and
/// balls, and take the bank's stored normals. Clothes do the same.
fn is_surface(name: &str) -> bool {
    let name = whole_name(name);
    name == FACE
        || (!name.starts_with(crate::wardrobe::GARMENT)
            && (name.contains("body") || name.contains("underwear")))
}

impl Bound {
    /// Finds the bank's meshes in `base` by name and size, and its bones by
    /// name. None when the model has none of them. Several banks can share a
    /// model, such as a body with clothes on it.
    pub fn on(bank: &Bank, side: Side, base: Arc<ModelIr>) -> Option<Self> {
        let ir = &*base;
        let parts: Vec<Part> = ir
            .meshes
            .iter()
            .enumerate()
            .filter_map(|(mesh, part)| {
                let name = &ir.nodes.get(part.node)?.name;
                let found = bank.meshes.iter().position(|spec| {
                    spec.is_head == (side == Side::Head)
                        && spec.node_name.eq_ignore_ascii_case(name)
                        && spec.vert_count as usize == part.positions.len()
                })?;
                Some(Part { mesh, bank: found })
            })
            .collect();
        if parts.is_empty() {
            return None;
        }
        let nodes = bones_of(bank, side, ir);
        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (at, part) in parts.iter().enumerate() {
            let name = bank.meshes[part.bank].node_name.to_ascii_lowercase();
            if is_surface(&name) {
                groups
                    .entry(whole_name(&name).to_string())
                    .or_default()
                    .push(at);
            }
        }
        let surfaces = groups
            .into_values()
            .map(|members| Surface::new(ir, &parts, members))
            .collect();
        Some(Self {
            base,
            parts,
            nodes,
            surfaces,
        })
    }

    /// Whether the bank moves every piece of the face. The head of another person
    /// has pieces of other sizes, and the bank may still fit its eyes. The eyes
    /// would then move without the face.
    pub fn has_whole_face(&self) -> bool {
        let is_face = |mesh: &MeshIr| {
            let name = self.base.nodes[mesh.node].name.to_ascii_lowercase();
            whole_name(&name) == FACE
        };
        (self.base.meshes.iter().enumerate())
            .filter(|(_, mesh)| is_face(mesh))
            .all(|(at, _)| self.parts.iter().any(|part| part.mesh == at))
    }

    /// Where a point of the bank's mesh `bank` lies in the model as its file
    /// has it.
    pub fn point(&self, bank: usize, vertex: usize) -> Option<[f32; 3]> {
        let part = self.parts.iter().find(|part| part.bank == bank)?;
        let mesh = &self.base.meshes[part.mesh];
        mesh.positions.get(vertex).copied()
    }

    /// Writes the present sum into `ir`, a copy of `base`, where `changes`
    /// says that something moved. Returns the meshes of `ir` whose points
    /// changed.
    pub fn apply(
        &self,
        bank: &Bank,
        sum: &BankSum,
        changes: &Changes,
        ir: &mut ModelIr,
    ) -> Vec<usize> {
        let touched = |part: &Part| changes.meshes.get(part.bank).copied().unwrap_or(true);
        let mut moved = Vec::new();
        for part in self.parts.iter().filter(|part| touched(part)) {
            let (base, now) = (&self.base.meshes[part.mesh], &mut ir.meshes[part.mesh]);
            add_all(&base.positions, &sum.pos[part.bank], &mut now.positions);
            if base.normals.len() == now.normals.len() {
                turn_all(&base.normals, &sum.nrm[part.bank], &mut now.normals);
            }
            moved.push(part.mesh);
        }
        for surface in &self.surfaces {
            if surface.members.iter().any(|&m| touched(&self.parts[m])) {
                surface.shade(&self.base, &self.parts, ir);
                // A neighbour's normals along a cut follow the changed piece.
                moved.extend(surface.members.iter().map(|&m| self.parts[m].mesh));
            }
        }
        moved.sort_unstable();
        moved.dedup();
        if changes.nodes {
            place_bones(&self.nodes, sum, &self.base, ir);
            if let (Some(now), Some(base)) = (&mut ir.face, &self.base.face) {
                now.file = Arc::new(sum.face_file(bank, &base.file));
            }
        }
        moved
    }
}

/// For each bone in `Bank::nodes`, its node in a model.
pub fn bones_of(bank: &Bank, side: Side, ir: &ModelIr) -> Vec<Option<usize>> {
    (bank.nodes.iter())
        .map(|(on, name)| {
            (*on == side).then_some(())?;
            (ir.nodes.iter()).position(|node| node.name.eq_ignore_ascii_case(name))
        })
        .collect()
}

/// Moves the bones at rest and the bind matrices of `ir`, a copy of `base`.
/// Both must change together, or the limbs come loose from their joints.
pub fn place_bones(bones: &[Option<usize>], sum: &BankSum, base: &ModelIr, ir: &mut ModelIr) {
    let mut binds: HashMap<usize, [f32; 3]> = HashMap::new();
    for (bone, node) in bones.iter().enumerate() {
        let Some(node) = *node else { continue };
        let (rest, d) = (base.nodes[node].translation, sum.bones[bone]);
        ir.nodes[node].translation = [rest[0] + d[0], rest[1] + d[1], rest[2] + d[2]];
        binds.insert(node, sum.binds[bone]);
    }
    settle_worlds(ir);
    for (now, base) in ir.meshes.iter_mut().zip(&base.meshes) {
        let (Some(now), Some(base)) = (&mut now.skin, &base.skin) else {
            continue;
        };
        for ((matrix, old), joint) in now
            .inverse_binds
            .iter_mut()
            .zip(&base.inverse_binds)
            .zip(&base.joints)
        {
            if let Some(d) = binds.get(joint) {
                *matrix = moved_before(old, d.map(|x| -x));
            }
        }
    }
}

/// `m` after a move by `d`: `m * translation(d)`.
pub fn moved_before(m: &Matrix, d: [f32; 3]) -> Matrix {
    let mut out = *m;
    for row in &mut out {
        row[3] += row[0] * d[0] + row[1] * d[1] + row[2] * d[2];
    }
    out
}

/// Works out every node's place in the model from its parents.
pub fn settle_worlds(ir: &mut ModelIr) {
    fn world(at: usize, ir: &ModelIr, done: &mut [Option<Matrix>]) -> Matrix {
        if let Some(m) = done[at] {
            return m;
        }
        let node = &ir.nodes[at];
        let local = matrix(node.translation, node.rotation);
        let m = match node.parent {
            Some(parent) if parent != at => product(&world(parent, ir, done), &local),
            _ => local,
        };
        done[at] = Some(m);
        m
    }
    let mut done = vec![None; ir.nodes.len()];
    for at in 0..ir.nodes.len() {
        world(at, ir, &mut done);
    }
    for (node, m) in ir.nodes.iter_mut().zip(done) {
        if let Some(m) = m {
            node.world = m;
        }
    }
}

pub fn product(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [[0.0; 4]; 4];
    for (row, a) in out.iter_mut().zip(a) {
        for (column, value) in row.iter_mut().enumerate() {
            *value = (0..4).map(|k| a[k] * b[k][column]).sum();
        }
    }
    out
}

/// The inverse of a matrix that only turns and moves.
pub fn rigid_inverse(m: &Matrix) -> Matrix {
    let mut out = [[0.0; 4]; 4];
    for (row, values) in out.iter_mut().enumerate().take(3) {
        for column in 0..3 {
            values[column] = m[column][row];
        }
        values[3] = -(0..3).map(|k| m[k][row] * m[k][3]).sum::<f32>();
    }
    out[3][3] = 1.0;
    out
}

fn add_all(base: &[[f32; 3]], moves: &[[f32; 3]], out: &mut [[f32; 3]]) {
    if moves.is_empty() {
        out.copy_from_slice(base);
        return;
    }
    for ((out, base), d) in out.iter_mut().zip(base).zip(moves) {
        *out = [base[0] + d[0], base[1] + d[1], base[2] + d[2]];
    }
}

fn turn_all(base: &[[f32; 3]], moves: &[[f32; 3]], out: &mut [[f32; 3]]) {
    if moves.is_empty() {
        out.copy_from_slice(base);
        return;
    }
    for ((out, base), d) in out.iter_mut().zip(base).zip(moves) {
        if *d == [0.0; 3] {
            *out = *base;
            continue;
        }
        let n = Vec3::from_array(*base) + Vec3::from_array(*d);
        *out = n.try_normalize().map_or(*base, |n| n.to_array());
    }
}

/// The pieces of one mesh, joined along the packer's cuts and along the
/// seams of the texture. Its normals are worked out from its shape.
///
/// The stored change of a normal is right for one slider alone. The sum of
/// many sliders' changes is not, because normals do not add up. So the
/// surface's own normals are worked out before and after the change, and the
/// turn from one to the other is applied to the normals of the file. Points on
/// an open edge, such as the cut at the neck, keep the stored sum, because the
/// surface next to them is in another model.
#[derive(Debug, Clone)]
struct Surface {
    /// Its pieces, as places in `Bound::parts`.
    members: Vec<usize>,
    /// For each piece, the joined point of each of its points.
    joined: Vec<Vec<u32>>,
    triangles: Vec<[u32; 3]>,
    /// For each joined point, one piece and point that lies there.
    source: Vec<(u32, u32)>,
    open: Vec<bool>,
    rest: Vec<Vec3>,
}

impl Surface {
    fn new(ir: &ModelIr, parts: &[Part], members: Vec<usize>) -> Self {
        let mut at_place: HashMap<[u32; 3], u32> = HashMap::new();
        let mut source = Vec::new();
        let mut joined = Vec::new();
        let mut triangles = Vec::new();
        for (piece, &member) in members.iter().enumerate() {
            let mesh = &ir.meshes[parts[member].mesh];
            let ids: Vec<u32> = mesh
                .positions
                .iter()
                .enumerate()
                .map(|(point, place)| {
                    // Zero and minus zero are the same place.
                    let key = place.map(|x| (x + 0.0).to_bits());
                    *at_place.entry(key).or_insert_with(|| {
                        source.push((piece as u32, point as u32));
                        source.len() as u32 - 1
                    })
                })
                .collect();
            for t in mesh.indices.as_chunks::<3>().0 {
                let t = t.map(|i| ids[i as usize]);
                if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                    triangles.push(t);
                }
            }
            joined.push(ids);
        }
        let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
        for t in &triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        let mut open = vec![false; source.len()];
        for ((a, b), count) in edges {
            if count == 1 {
                open[a as usize] = true;
                open[b as usize] = true;
            }
        }
        let mut surface = Self {
            members,
            joined,
            triangles,
            source,
            open,
            rest: Vec::new(),
        };
        surface.rest = surface.normals(parts, ir);
        surface
    }

    /// The normals of the joined points, each the sum of its triangles'
    /// normals weighed by their areas.
    fn normals(&self, parts: &[Part], ir: &ModelIr) -> Vec<Vec3> {
        let places: Vec<Vec3> = self
            .source
            .iter()
            .map(|&(piece, point)| {
                let mesh = parts[self.members[piece as usize]].mesh;
                Vec3::from_array(ir.meshes[mesh].positions[point as usize])
            })
            .collect();
        let mut sums = vec![Vec3::ZERO; places.len()];
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| places[i as usize]);
            let n = (b - a).cross(c - a);
            for i in t {
                sums[*i as usize] += n;
            }
        }
        sums.iter().map(|n| n.normalize_or_zero()).collect()
    }

    fn shade(&self, base: &ModelIr, parts: &[Part], ir: &mut ModelIr) {
        let now = self.normals(parts, ir);
        let turns: Vec<Option<Quat>> = self
            .rest
            .iter()
            .zip(&now)
            .zip(&self.open)
            .map(|((rest, now), open)| {
                (!open && *rest != Vec3::ZERO && *now != Vec3::ZERO)
                    .then(|| Quat::from_rotation_arc(*rest, *now))
            })
            .collect();
        for (&member, ids) in self.members.iter().zip(&self.joined) {
            let mesh = parts[member].mesh;
            let (old, new) = (&base.meshes[mesh].normals, &mut ir.meshes[mesh].normals);
            if old.len() != ids.len() || new.len() != ids.len() {
                continue;
            }
            for ((new, old), &id) in new.iter_mut().zip(old).zip(ids) {
                if let Some(turn) = turns[id as usize] {
                    *new = (turn * Vec3::from_array(*old)).to_array();
                }
            }
        }
    }
}
