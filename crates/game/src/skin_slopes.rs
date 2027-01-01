//! How fast the shares of the bones change around each vertex of living skin.
//!
//! A vertex moves with a mix of its bones, and Bevy turns its normal with the
//! same mix. That is right only where the shares stay the same. Where two
//! bones pull neighbouring skin apart or push it together, as in a cheek, a
//! lid or a lip, the skin folds and Bevy's normals stay behind. In a wide
//! smile they are up to 50 degrees off, and the folds get no shade.
//!
//! With the slopes of the shares, `skin.wesl` works out how the bones bend the
//! skin at the vertex, and so its true normal. The slopes come from the mesh
//! itself as it is made, so a model file needs nothing more.

use std::hash::{BuildHasher, Hasher};
use std::sync::{Mutex, PoisonError};

use asset_odyssey::model::{MeshIr, ModelIr, SkinIr};
use bevy::math::Vec3;
use bevy::mesh::{Mesh, MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexAttributeValues};
use bevy::platform::collections::HashMap;
use bevy::platform::hash::FixedHasher;
use bevy::render::render_resource::{
    RenderPipelineDescriptor, SpecializedMeshPipelineError, VertexFormat,
};

/// Up to four bones that move the skin around a vertex but not the vertex.
pub const JOINTS: MeshVertexAttribute =
    MeshVertexAttribute::new("SkinSlopeJoints", 988_540_941, VertexFormat::Uint16x4);
/// The slopes of the shares of the vertex's own bones, along the first and the
/// second direction of `across`.
pub const OWN: [MeshVertexAttribute; 2] = [
    MeshVertexAttribute::new("SkinSlopeOwn1", 988_540_942, VertexFormat::Float32x4),
    MeshVertexAttribute::new("SkinSlopeOwn2", 988_540_943, VertexFormat::Float32x4),
];
/// The same for the bones in `JOINTS`.
pub const MORE: [MeshVertexAttribute; 2] = [
    MeshVertexAttribute::new("SkinSlopeMore1", 988_540_944, VertexFormat::Float32x4),
    MeshVertexAttribute::new("SkinSlopeMore2", 988_540_945, VertexFormat::Float32x4),
];

/// The first of the five shader locations that `skin.wesl` names. Those before
/// it are Bevy's and `dangly::SLOT_LOCATION`.
const FIRST_LOCATION: u32 = 9;

/// The slopes of every vertex of a mesh, for each metre.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Slopes {
    pub joints: Vec<[u16; 4]>,
    pub own: [Vec<[f32; 4]>; 2],
    pub more: [Vec<[f32; 4]>; 2],
}

/// Two directions across the unit normal `n`. `skin.wesl` has the same sum.
pub fn across(n: Vec3) -> [Vec3; 2] {
    let side = if n.z >= 0.0 { 1.0 } else { -1.0 };
    let a = -1.0 / (side + n.z);
    let b = n.x * n.y * a;
    [
        Vec3::new(1.0 + side * n.x * n.x * a, side * b, -side * n.x),
        Vec3::new(b, side + n.y * n.y * a, -n.y),
    ]
}

/// The shares of the bones at a vertex, by the bones' nodes.
fn shares(skin: &SkinIr, vertex: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
    (skin.vertex_joints[vertex]
        .iter()
        .zip(skin.vertex_weights[vertex]))
    .filter(|&(_, share)| share > 0.0)
    .filter_map(|(&joint, share)| Some((*skin.joints.get(usize::from(joint))?, share)))
}

/// One place on the skin. Vertices of any mesh that lie there share it.
#[derive(Default)]
struct Place {
    at: Vec3,
    shares: Vec<(usize, f32)>,
}

/// The slopes of the skinned mesh `part` of `ir`. None for a mesh without a
/// skin or without normals.
pub fn slopes(ir: &ModelIr, part: &MeshIr) -> Option<Slopes> {
    let skin = whole(part)?;
    if part.normals.len() != part.positions.len() {
        return None;
    }
    // A skin with many bones is cut into several meshes. At the cuts, the skin
    // goes on in the next mesh.
    let mut at: HashMap<[u32; 3], usize> = HashMap::default();
    let mut places: Vec<Place> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut place = |at: &mut HashMap<[u32; 3], usize>, mesh: &MeshIr, skin: &SkinIr, vertex| {
        let position: &[f32; 3] = &mesh.positions[vertex];
        *at.entry(ModelIr::same_place(position)).or_insert_with(|| {
            places.push(Place {
                at: Vec3::from_array(*position),
                shares: shares(skin, vertex).collect(),
            });
            places.len() - 1
        })
    };
    let own: Vec<usize> = (0..part.positions.len())
        .map(|vertex| place(&mut at, part, skin, vertex))
        .collect();
    let mut is_own = vec![false; own.iter().max().map_or(0, |last| last + 1)];
    for &place in &own {
        is_own[place] = true;
    }
    let mut join = |mesh: &MeshIr, places: &[usize]| {
        for corners in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = corners.map(|corner| places.get(corner as usize).copied());
            let (Some(a), Some(b), Some(c)) = (a, b, c) else {
                continue;
            };
            for (from, to) in [(a, b), (b, a), (b, c), (c, b), (c, a), (a, c)] {
                if from != to && is_own.get(from) == Some(&true) {
                    pairs.push((from, to));
                }
            }
        }
    };
    join(part, &own);
    for other in &ir.meshes {
        if !std::ptr::eq(other, part)
            && ir.one_skin(part, other)
            && let Some(skin) = whole(other)
        {
            // Only the triangles at the cut count.
            let shared: Vec<bool> = (other.positions.iter())
                .map(|position| {
                    let known = at.get(&ModelIr::same_place(position));
                    known.is_some_and(|&place| is_own.get(place) == Some(&true))
                })
                .collect();
            let mut near = vec![false; shared.len()];
            for corners in other.indices.as_chunks::<3>().0 {
                if (corners.iter()).any(|&corner| shared.get(corner as usize) == Some(&true)) {
                    for &corner in corners {
                        if let Some(near) = near.get_mut(corner as usize) {
                            *near = true;
                        }
                    }
                }
            }
            let its: Vec<usize> = (near.iter().enumerate())
                .map(|(vertex, near)| match near {
                    true => place(&mut at, other, skin, vertex),
                    false => usize::MAX,
                })
                .collect();
            join(other, &its);
        }
    }
    pairs.sort_unstable();
    pairs.dedup();
    let mut starts = vec![0; is_own.len() + 1];
    for &(from, _) in &pairs {
        starts[from + 1] += 1;
    }
    for place in 0..is_own.len() {
        starts[place + 1] += starts[place];
    }

    let joint_of: HashMap<usize, u16> = (skin.joints.iter().enumerate())
        .rev()
        .map(|(joint, &node)| (node, joint as u16))
        .collect();
    let mut out = Slopes::default();
    let mut around: Vec<(usize, [f32; 2])> = Vec::new();
    for (vertex, &place) in own.iter().enumerate() {
        let here = &places[place];
        let normal = Vec3::from_array(part.normals[vertex]).normalize_or(Vec3::Z);
        let [first, second] = across(normal);
        // The slopes that fit the shares of the neighbours best, the near ones first.
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        around.clear();
        for &(_, to) in &pairs[starts[place]..starts[place + 1]] {
            let there = &places[to];
            let way = there.at - here.at;
            let (x, y) = (way.dot(first), way.dot(second));
            let near = 1.0 / (way.length_squared() + 1e-10);
            xx += near * x * x;
            xy += near * x * y;
            yy += near * y * y;
            let mut add = |node: usize, change: f32| {
                let sum = [near * change * x, near * change * y];
                match around.iter_mut().find(|(known, _)| *known == node) {
                    Some((_, now)) => {
                        now[0] += sum[0];
                        now[1] += sum[1];
                    }
                    None => around.push((node, sum)),
                }
            };
            for &(node, share) in &there.shares {
                add(node, share);
            }
            for &(node, share) in &here.shares {
                add(node, -share);
            }
        }
        let steady = 1e-4 * (xx + yy) + 1e-9;
        let (xx, yy) = (xx + steady, yy + steady);
        let size = xx * yy - xy * xy;
        for (_, sum) in &mut around {
            let [x, y] = *sum;
            *sum = [(yy * x - xy * y) / size, (xx * y - xy * x) / size];
        }
        around.sort_by(|(_, a), (_, b)| {
            let much = |slope: &[f32; 2]| slope[0].abs() + slope[1].abs();
            much(b).total_cmp(&much(a))
        });
        let mut own = [[0.0; 4]; 2];
        let mut more = [[0.0; 4]; 2];
        let mut joints = [0u16; 4];
        let mut left = [0.0f32; 2];
        let mut used = 0;
        for &(node, slope) in &around {
            let slot = (0..4).find(|&slot| {
                skin.vertex_weights[vertex][slot] > 0.0
                    && skin
                        .joints
                        .get(usize::from(skin.vertex_joints[vertex][slot]))
                        == Some(&node)
            });
            let joint = joint_of.get(&node);
            for (axis, value) in slope.into_iter().enumerate() {
                match (slot, joint) {
                    (Some(slot), _) => own[axis][slot] += value,
                    (None, Some(&joint)) if used < 4 => {
                        joints[used] = joint;
                        more[axis][used] = value;
                    }
                    _ => continue,
                }
                left[axis] += value;
            }
            if slot.is_none() && joint.is_some() && used < 4 {
                used += 1;
            }
        }
        // The shares always sum to 1, so their slopes sum to 0. Without that,
        // a normal would change with the character's place in the world.
        for axis in 0..2 {
            for (slope, share) in own[axis].iter_mut().zip(skin.vertex_weights[vertex]) {
                *slope -= left[axis] * share;
            }
        }
        out.joints.push(joints);
        for axis in 0..2 {
            out.own[axis].push(own[axis]);
            out.more[axis].push(more[axis]);
        }
    }
    Some(out)
}

/// Slopes that a loading thread made, for the frame that shows the model.
struct Ahead {
    key: Key,
    slopes: Slopes,
    /// How many models that show them are on their way.
    wanted: usize,
}

static AHEAD: Mutex<Vec<Ahead>> = Mutex::new(Vec::new());

/// How many meshes can have slopes that no model has taken yet.
const MOST_AHEAD: usize = 64;

/// What tells the slopes of a mesh from those of every other one.
#[derive(PartialEq)]
struct Key {
    model: String,
    points: usize,
    /// Of the mesh with its skin, and of the sizes of the other parts of its
    /// skin, which come from the same file.
    hash: u64,
}

fn key(ir: &ModelIr, part: &MeshIr) -> Option<Key> {
    let skin = whole(part)?;
    let mut hash = FixedHasher.build_hasher();
    for other in ir.meshes.iter().filter(|other| ir.one_skin(part, other)) {
        hash.write_usize(other.positions.len());
        hash.write_usize(other.indices.len());
    }
    skin.joints
        .iter()
        .for_each(|joint| hash.write_usize(*joint));
    part.indices
        .iter()
        .for_each(|corner| hash.write_u32(*corner));
    let numbers = (part.positions.iter().flatten())
        .chain(part.normals.iter().flatten())
        .chain(skin.vertex_weights.iter().flatten());
    numbers.for_each(|number| hash.write_u32(number.to_bits()));
    skin.vertex_joints
        .iter()
        .flatten()
        .for_each(|joint| hash.write_u16(*joint));
    Some(Key {
        model: ir.name.clone(),
        points: part.positions.len(),
        hash: hash.finish(),
    })
}

/// Makes the slopes of the mesh `part` of `ir` before the frame that shows it.
/// They take up to 160 ms for a head, so the thread that loads the model makes
/// them. `take` then gives them out.
pub fn prepare(ir: &ModelIr, part: &MeshIr) {
    let Some(key) = key(ir, part) else { return };
    let ahead = || AHEAD.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = ahead().iter_mut().find(|known| known.key == key) {
        known.wanted += 1;
        return;
    }
    let Some(slopes) = slopes(ir, part) else {
        return;
    };
    let mut ahead = ahead();
    match ahead.iter_mut().find(|known| known.key == key) {
        Some(known) => known.wanted += 1,
        None => {
            // A model that never came to the scene leaves its slopes here.
            if ahead.len() >= MOST_AHEAD {
                ahead.remove(0);
            }
            ahead.push(Ahead {
                key,
                slopes,
                wanted: 1,
            });
        }
    }
}

/// The slopes of the mesh `part` of `ir`, from `prepare` or made now.
pub fn take(ir: &ModelIr, part: &MeshIr) -> Option<Slopes> {
    if let Some(key) = key(ir, part) {
        let mut ahead = AHEAD.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = ahead.iter().position(|known| known.key == key) {
            if ahead[at].wanted > 1 {
                ahead[at].wanted -= 1;
                return Some(ahead[at].slopes.clone());
            }
            return Some(ahead.remove(at).slopes);
        }
    }
    slopes(ir, part)
}

fn whole(part: &MeshIr) -> Option<&SkinIr> {
    (part.skin.as_ref()).filter(|skin| {
        skin.vertex_joints.len() == part.positions.len()
            && skin.vertex_weights.len() == part.positions.len()
    })
}

impl Slopes {
    /// Puts the slopes on the mesh, whose vertices are in the same order.
    pub fn put(self, mesh: &mut Mesh) {
        mesh.insert_attribute(JOINTS, VertexAttributeValues::Uint16x4(self.joints));
        for (attribute, values) in OWN
            .into_iter()
            .chain(MORE)
            .zip(self.own.into_iter().chain(self.more))
        {
            mesh.insert_attribute(attribute, values);
        }
    }
}

/// Gives a pipeline the slopes of a mesh that has them. True when it does, and
/// the pipeline's vertex shader must then be `skin.wesl`.
pub fn attributes(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<bool, SpecializedMeshPipelineError> {
    if !descriptor.vertex.shader_defs.contains(&"SKINNED".into()) || !layout.0.contains(JOINTS) {
        return Ok(false);
    }
    let all = [JOINTS, OWN[0], OWN[1], MORE[0], MORE[1]];
    let placed: [_; 5] =
        std::array::from_fn(|n| all[n].at_shader_location(FIRST_LOCATION + n as u32));
    let slopes = layout.0.get_layout(&placed)?;
    if let Some(buffer) = descriptor.vertex.buffers.first_mut() {
        buffer.attributes.extend(slopes.attributes);
    }
    Ok(true)
}
