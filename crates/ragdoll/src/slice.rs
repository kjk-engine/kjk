//! Planar slicing of skinned and rigid meshes along an arbitrary 3D cut plane,
//! watertight cross-section capping (inset rim ring + 2D ear-clipping with hole
//! bridging), zero-pop un-skinning back to rest space, and band-clipped exterior
//! scorch collar extraction.
//!
//! All plane and pose math runs in Game Z-up metres.

use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

use glam::{Mat3, Mat4, Vec2, Vec3};

use crate::Group;
use crate::enclosed::Points;
use crate::outline::Outline;

/// A quick hash for the small whole numbers that the tables of a cut have as
/// keys. A cut looks up tens of thousands of them within one frame. The order
/// of such a table is the same in every run, and so is the cut.
#[derive(Default, Clone, Copy)]
struct QuickHash(u64);

impl Hasher for QuickHash {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(u64::from(byte));
        }
    }

    fn write_u8(&mut self, value: u8) {
        self.write_u64(u64::from(value));
    }

    fn write_u16(&mut self, value: u16) {
        self.write_u64(u64::from(value));
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(u64::from(value));
    }

    fn write_i32(&mut self, value: i32) {
        self.write_u64(u64::from(value.cast_unsigned()));
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(23) ^ value).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }

    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
}

type HashMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<QuickHash>>;

/// A 3D cut plane in Game Z-up metres. `normal` is unit length and points from
/// `Side::Neg` (stays on the original root) toward `Side::Pos` (severs away).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlicePlane {
    pub point: Vec3,
    pub normal: Vec3,
}

impl SlicePlane {
    pub fn new(point: Vec3, normal: Vec3) -> Self {
        Self {
            point,
            normal: normal.normalize_or_zero(),
        }
    }

    #[inline]
    pub fn signed_distance(&self, p: Vec3) -> f32 {
        (p - self.point).dot(self.normal)
    }

    /// Orthonormal right-handed basis `(u, v)` in the cut plane (`u x v == normal`).
    pub fn basis(&self) -> (Vec3, Vec3) {
        let up = if self.normal.z.abs() < 0.9 {
            Vec3::Z
        } else {
            Vec3::X
        };
        let u = up.cross(self.normal).normalize_or_zero();
        let v = self.normal.cross(u).normalize_or_zero();
        (u, v)
    }
}

/// Which side of a [`SlicePlane`] a vertex, triangle, or bone belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Neg,
    Pos,
}

/// A mesh (skinned or rigid) ready for planar slicing, preserving every
/// attribute that `OdysseyMaterial`, `skin_once`, and `ray_structures` expect.
#[derive(Debug, Clone, Default)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub uvs1: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 4]>,
    /// Empty for rigid (non-skinned) meshes.
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

impl MeshData {
    #[inline]
    pub fn is_skinned(&self) -> bool {
        !self.joints.is_empty() && self.joints.len() == self.positions.len()
    }
}

/// Watertight cross-section cap geometry for one side of a planar cut.
#[derive(Debug, Clone, Default)]
pub struct CapMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Plane-space `(u, v)` coordinates in metres (world-uniform crack/noise scale).
    pub uvs: Vec<[f32; 2]>,
    /// `[rim_dist_norm (0=outer rim, 1=interior), cut_seed, 0.0, 1.0]`.
    pub colors: Vec<[f32; 4]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// Cross-section centroid in Game Z-up world metres.
    pub centroid: Vec3,
    /// Total 2D cross-section area (m^2).
    pub area: f32,
    /// Approximate chord endpoints across the cut plane (Game Z-up metres).
    pub chord: Option<[Vec3; 2]>,
    /// Dominant bone slot on this side (if skinned).
    pub dominant_slot: Option<u16>,
}

/// Exterior `0..band_width` molten-wrap & scorch collar geometry clipped along
/// the cut plane, carrying cut-local 3D metric coordinates shared with `CapMesh`.
#[derive(Debug, Clone, Default)]
pub struct CollarMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Cut-local plane-space `(u, v)` coordinates in metres (identical to `CapMesh::uvs`).
    pub uvs: Vec<[f32; 2]>,
    /// `[abs_plane_dist_m, cut_seed, signed_z_m, 1.0]`.
    pub colors: Vec<[f32; 4]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

/// Result of slicing a single mesh against a [`SlicePlane`].
#[derive(Debug, Clone, Default)]
pub struct SliceOutput {
    pub neg: MeshData,
    pub pos: MeshData,
    pub neg_cap: CapMesh,
    pub pos_cap: CapMesh,
    pub neg_collar: CollarMesh,
    pub pos_collar: CollarMesh,
    /// `true` when triangles existed on both sides of the plane.
    pub straddled: bool,
    /// When `!straddled`, the single side containing the entire mesh.
    pub whole_side: Option<Side>,
}

/// Parameters controlling planar mesh slicing.
pub struct SliceArgs<'a> {
    pub plane: SlicePlane,
    /// For skinned meshes: per-slot `M_j = (cut_root * cut_pose[node_of(j)]) * inv_bind[j]`
    /// in Game Z-up metres. For rigid meshes: a single-element slice `[node_world_mat4]`.
    pub skin_matrices: &'a [Mat4],
    /// Side ownership of each bone slot: `Some(Neg)`, `Some(Pos)`, or `None` if
    /// the bone is split across the plane (valid on BOTH sides).
    pub slot_side: &'a dyn Fn(u16) -> Option<Side>,
    /// Optional Game Z-up world position of each bone slot (for nearest-bone
    /// fallback when a vertex's original weights all lie on the opposite side).
    pub slot_positions: &'a [Vec3],
    /// How the bones belong together. A vertex whose own bones are all on the
    /// other side binds to the nearest of its kin, and the place only decides
    /// between equal ones. With `Kin::NONE` the place alone decides.
    pub kin: &'a Kin,
    /// Optional physics island ID per bone slot on the `-` side (`0` if the bone
    /// has no `-`-side body, `1..` for each disconnected `-`-side island). When
    /// multiple `-` islands exist, each connected mesh component of `out.neg`,
    /// `out.neg_cap`, and `out.neg_collar` binds to a single island.
    pub slot_neg_island: &'a [u8],
    /// Optional physics island ID per bone slot on the `+` side (`0` if the bone
    /// has no `+`-side body, `1..` for each disconnected `+`-side island). When
    /// multiple `+` islands exist, each connected mesh component of `out.pos`,
    /// `out.pos_cap`, and `out.pos_collar` binds to a single island.
    pub slot_pos_island: &'a [u8],
    /// Fallback `(neg_slot, pos_slot)` when a vertex had 100% opposite-side weights.
    pub fallback_slot: (u16, u16),
    /// `true` for single-sided cloth/robe/cape meshes (clips cleanly, emits no cap/collar).
    pub open_sheet: bool,
    /// Optional per-vertex mask of single-sided cloth vertices (e.g. draped robe
    /// skirt vertices sharing a solid body mesh): triangles cutting only open
    /// cloth vertices skip solid cap generation so solid torso/limbs still cap!
    pub open_verts: Option<&'a [bool]>,
    /// Optional per-bone-slot mask restricting which skinned vertices may enter
    /// `Side::Pos` (`None` = whole mesh, standard lightsaber planar slice;
    /// `Some(mask)` = scoped limb/head slice for edged melee weapons so torso
    /// and non-target limbs stay untouched on `Side::Neg` even where the
    /// infinite plane passes through them).
    pub allow_pos_slots: Option<&'a [bool]>,
    /// Deterministic per-cut variation seed in `[0.0, 1.0]`.
    pub cut_seed: f32,
    /// Exterior scorch band width in metres (e.g. `0.025` for saber cuts, `0.0` to disable).
    pub collar_width: f32,
}

/// How one skeleton node is posed after a cut: the island that moves it on
/// each side of the plane. An island of 0 means that no body poses the node
/// on that side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeDriver {
    pub neg: u8,
    pub pos: u8,
}

impl NodeDriver {
    /// A node that no body poses on either side.
    pub const UNPOSED: NodeDriver = NodeDriver { neg: 0, pos: 0 };

    /// The island that poses the node on `side`, or 0.
    #[inline]
    pub fn island(self, side: Side) -> u8 {
        match side {
            Side::Neg => self.neg,
            Side::Pos => self.pos,
        }
    }

    /// Whether a body poses the node on `side`.
    #[inline]
    pub fn on(self, side: Side) -> bool {
        self.island(side) > 0
    }

    /// The one side the node is posed on, or `None` when it is posed on
    /// both. A node posed on neither side counts as `Side::Neg`.
    pub fn side(self) -> Option<Side> {
        match (self.on(Side::Neg), self.on(Side::Pos)) {
            (true, true) => None,
            (false, true) => Some(Side::Pos),
            _ => Some(Side::Neg),
        }
    }
}

/// How every node of a skeleton (`parents[i]` is node `i`'s parent) is
/// posed after `result` cut the ragdoll of `template`.
///
/// A node's owner is the node itself when it is a part or a rider, else its
/// nearest ancestor that is one. The node takes the islands of its owner's
/// bodies on each side. A node with no owner, such as `rootdummy` above
/// every part, is posed on neither side: `Ragdolls::draw` leaves it at the
/// body's root.
pub fn node_drivers(
    template: &crate::Template,
    parents: &[Option<usize>],
    result: &crate::SliceResult,
) -> Vec<NodeDriver> {
    let n = parents.len();
    let island = |body: Option<usize>, map: fn(u8) -> u8| -> u8 {
        body.and_then(|b| result.body_islands.get(b).copied())
            .map_or(0, map)
    };
    let mut own: Vec<Option<NodeDriver>> = vec![None; n];
    for (pi, part) in template.parts.iter().enumerate() {
        if part.node < n
            && let Some(&(nb, pb)) = result.part_bodies.get(pi)
        {
            own[part.node] = Some(NodeDriver {
                neg: island(nb, neg_island),
                pos: island(pb, pos_island),
            });
        }
    }
    for (ri, rider) in template.riders.iter().enumerate() {
        if rider.node < n
            && let Some(&(body, side)) = result.rider_bodies.get(ri)
        {
            own[rider.node] = Some(match side {
                Side::Neg => NodeDriver {
                    neg: island(Some(body), neg_island),
                    pos: 0,
                },
                Side::Pos => NodeDriver {
                    neg: 0,
                    pos: island(Some(body), pos_island),
                },
            });
        }
    }
    (0..n)
        .map(|node| {
            let mut at = Some(node);
            let mut steps = 0usize;
            while let Some(i) = at {
                if let Some(driver) = own[i] {
                    return driver;
                }
                steps += 1;
                if steps > n {
                    break;
                }
                at = parents[i];
            }
            NodeDriver::UNPOSED
        })
        .collect()
}

/// The island that moves the node `node` on `side`. A node that no body poses
/// there hangs on the node above it. 0 when no node above it has a body either.
pub fn moved_by(drivers: &[NodeDriver], parents: &[Option<usize>], node: usize, side: Side) -> u8 {
    let mut at = Some(node);
    for _ in 0..=parents.len() {
        let Some(node) = at else { break };
        match drivers.get(node).map_or(0, |driver| driver.island(side)) {
            0 => at = parents.get(node).copied().flatten(),
            island => return island,
        }
    }
    0
}

/// The island number of a `-` body from `SliceResult::body_islands`: 1 for
/// the main piece and 2 or more for each piece cut loose on `-`.
#[inline]
fn neg_island(raw: u8) -> u8 {
    if raw == 0 {
        1
    } else if raw >= 128 {
        raw.saturating_sub(126).max(2)
    } else {
        0
    }
}

/// The island number of a `+` body from `SliceResult::body_islands`.
#[inline]
fn pos_island(raw: u8) -> u8 {
    if (1..=127).contains(&raw) { raw } else { 0 }
}

/// What moves one bone slot of a skin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotNode {
    /// A node of the body's skeleton.
    Body(usize),
    /// A joint of a child skeleton hung on a body node, such as a head model
    /// hung on `headhook`.
    Child,
}

/// The side and island tables of one skin's bone slots after a cut, in the
/// form `SliceArgs` takes them.
#[derive(Clone, Debug, Default)]
pub struct SkinSlots {
    pub sides: Vec<Option<Side>>,
    pub neg_island: Vec<u8>,
    pub pos_island: Vec<u8>,
    /// The `(neg, pos)` slot a vertex binds to when nothing better is found.
    pub fallback: (u16, u16),
}

/// The slot tables of a skin whose slots are moved by `slots`. `hook` is the
/// body node the skin's model hangs on. A child skeleton's joints take the
/// hook's driver, so a head cut in two keeps every joint on both sides and a
/// head on one side keeps them all there.
pub fn skin_slots(drivers: &[NodeDriver], slots: &[SlotNode], hook: Option<usize>) -> SkinSlots {
    let driver = |node: Option<usize>| -> NodeDriver {
        node.and_then(|n| drivers.get(n).copied())
            .unwrap_or(NodeDriver::UNPOSED)
    };
    let hook_driver = driver(hook);
    let mut out = SkinSlots {
        sides: Vec::with_capacity(slots.len()),
        neg_island: Vec::with_capacity(slots.len()),
        pos_island: Vec::with_capacity(slots.len()),
        fallback: (0, 0),
    };
    let (mut neg_fallback, mut pos_fallback) = (None, None);
    for (j, slot) in slots.iter().enumerate() {
        let d = match *slot {
            SlotNode::Body(bi) => driver(Some(bi)),
            SlotNode::Child => hook_driver,
        };
        if d.on(Side::Neg) && neg_fallback.is_none() {
            neg_fallback = Some(j as u16);
        }
        if d.on(Side::Pos) && pos_fallback.is_none() {
            pos_fallback = Some(j as u16);
        }
        out.sides.push(d.side());
        out.neg_island.push(d.neg);
        out.pos_island.push(d.pos);
    }
    out.fallback = (neg_fallback.unwrap_or(0), pos_fallback.unwrap_or(0));
    out
}

/// The connected pieces that a cut through the whole body leaves of its skin,
/// and the loose piece of the ragdoll that each one follows.
///
/// The ragdoll falls apart by its parts, and a cut can leave skin on a side
/// where none of its bones has a body. Everything that still hangs together has
/// to move as one, so the skin decides and not the nearest bone. Clothes and
/// closed ends follow the skin below them.
#[derive(Debug, Default)]
pub struct SkinPieces([Vec<BoneSkin>; 2]);

/// The skin of one node on one side: its points and the island of each.
#[derive(Clone, Debug, Default)]
struct BoneSkin {
    points: Vec<(Vec3, u8)>,
    /// Whether the points have more than one island.
    is_mixed: bool,
}

impl BoneSkin {
    /// How far the nearest point is from `at`, squared, and its island.
    fn nearest(&self, at: Vec3) -> Option<(f32, u8)> {
        (self.points.iter())
            .map(|(point, island)| (point.distance_squared(at), *island))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    fn island(&self, at: Vec3) -> Option<u8> {
        match self.is_mixed {
            true => self.nearest(at).map(|(_, island)| island),
            false => self.points.first().map(|(_, island)| *island),
        }
    }
}

/// The pieces of the whole skin `skin` of a body after a cut along `plane`, and
/// `drivers` for the skin and the clothes. `nodes` has the node that moves each
/// bone slot of the skin, and `bones` has the matrix and the place of each slot
/// and how they belong together.
///
/// A cut through the shoulder can take the upper arm away and leave the forearm
/// as a loose piece of the ragdoll, while the skin of the arm still hangs on the
/// trunk below the armpit. Such a loose piece stays with the larger one that it
/// hangs on: no skin follows its own bodies any more.
pub fn skin_pieces(
    skin: &MeshData,
    bones: (&[Mat4], &[Vec3], &Kin),
    plane: SlicePlane,
    nodes: &[usize],
    drivers: &[NodeDriver],
) -> (Vec<NodeDriver>, SkinPieces) {
    let (matrices, places, kin) = bones;
    let mut out = drivers.to_vec();
    let mut held = SkinPieces::default();
    let mut posed: Vec<(Vec3, f32)> = Vec::new();
    for side in [Side::Neg, Side::Pos] {
        let mut islands: Vec<u8> = (nodes.iter())
            .map(|&node| drivers.get(node).map_or(0, |driver| driver.island(side)))
            .collect();
        let mut present = islands.iter().filter(|&&island| island > 0);
        let first = present.next();
        if present.all(|island| Some(island) == first) {
            continue;
        }
        if posed.is_empty() {
            posed = (0..skin.positions.len())
                .map(|at| {
                    let rest = Vec3::from_array(skin.positions[at]);
                    let at = blend_skin_pos(matrices, skin.joints[at], skin.weights[at], rest);
                    let away = plane.signed_distance(at);
                    (at, away)
                })
                .collect();
        }
        let is_there = |at: u32| (posed[at as usize].1 > 0.0) == (side == Side::Pos);
        let mut pieces = Pieces::new(&islands);
        let mut there: Vec<(u32, u32, f32)> = Vec::new();
        for corners in skin.indices.as_chunks::<3>().0 {
            let [a, b, c] = corners.map(|at| posed[at as usize].0);
            let area = (b - a).cross(c - a).length() / 6.0;
            let mut last = None;
            let mut join = |pieces: &mut Pieces, point: u32| {
                if let Some(last) = last.replace(point) {
                    pieces.join([last, point, point]);
                }
            };
            for n in 0..3 {
                let (from, to) = (corners[n], corners[(n + 1) % 3]);
                if is_there(from) {
                    let point = pieces.point(posed[from as usize].0);
                    there.push((from, point, area));
                    join(&mut pieces, point);
                }
                // A thin strip hangs together only by the points of the cut.
                if is_there(from) != is_there(to) {
                    let [(from, before), (to, after)] = [from, to].map(|at| posed[at as usize]);
                    let point = pieces.point(from.lerp(to, before / (before - after)));
                    join(&mut pieces, point);
                }
            }
        }
        let bone = |at: u32| main_bone(skin.joints[at as usize], skin.weights[at as usize]);
        for &(at, point, area) in &there {
            let piece = pieces.piece(point);
            pieces.middle[piece].0 += posed[at as usize].0;
            pieces.middle[piece].1 += 1;
            let Some(bone) = bone(at) else { continue };
            match islands.get(usize::from(bone)) {
                Some(&island) if island > 0 => pieces.weigh(piece, island, area),
                _ => pieces.miss(piece, bone, area),
            }
        }
        // The piece of skin that has most of each island decides.
        let sizes: Vec<&[f32]> = pieces.scores.chunks(pieces.islands).collect();
        let hangs = |island: u8| {
            let own = usize::from(island);
            (sizes.iter())
                .max_by(|a, b| a[own].total_cmp(&b[own]))
                .is_some_and(|piece| piece.iter().any(|&size| size > piece[own]))
        };
        let hanging: Vec<u8> = (1..pieces.islands as u8).filter(|&at| hangs(at)).collect();
        for driver in &mut out {
            let island = match side {
                Side::Neg => &mut driver.neg,
                Side::Pos => &mut driver.pos,
            };
            if hanging.contains(island) {
                *island = 0;
            }
        }
        for island in islands.iter_mut().filter(|own| hanging.contains(own)) {
            *island = 0;
        }
        let settled: Vec<u8> = (pieces.scores.chunks(pieces.islands).enumerate())
            .map(|(piece, sizes)| {
                let own = (sizes.iter().enumerate())
                    .filter(|(island, size)| **size > 0.0 && !hanging.contains(&(*island as u8)))
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .map(|(island, _)| island as u8);
                let (sum, count) = pieces.middle[piece];
                let middle = sum / count.max(1) as f32;
                let lost = pieces.missed(piece);
                own.or_else(|| {
                    let is_there = |slot: u16| islands[usize::from(slot)] > 0;
                    let bone = kin.nearest(lost, middle, places, &is_there)?;
                    Some(islands[usize::from(bone)])
                })
                .unwrap_or(0)
            })
            .collect();
        let bones = &mut held.0[usize::from(side == Side::Pos)];
        bones.resize(drivers.len(), BoneSkin::default());
        let mut known = vec![false; skin.positions.len()];
        for &(at, point, _) in &there {
            let node = bone(at).and_then(|bone| nodes.get(usize::from(bone)));
            let Some(bone) = node.and_then(|&node| bones.get_mut(node)) else {
                continue;
            };
            let island = settled[pieces.piece(point)];
            if island > 0 && !std::mem::replace(&mut known[at as usize], true) {
                bone.is_mixed |= bone.points.first().is_some_and(|(_, own)| *own != island);
                bone.points.push((posed[at as usize].0, island));
            }
        }
    }
    (out, held)
}

/// How the bones of a skin belong together.
///
/// A slice of a thigh can lie on a side where the ragdoll has no thigh. The
/// hand often hangs nearer to it than the joint of the hip does, but the slice
/// belongs to the hip.
#[derive(Clone, Debug, Default)]
pub struct Kin {
    /// How many steps along the skeleton lie between each two bones, row by row.
    /// Bones that have nothing in common, such as the joints of a head model,
    /// are 255 steps apart.
    steps: Vec<u8>,
    /// The arm or the leg that each bone moves with. The head counts as trunk.
    limbs: Vec<Group>,
    /// Whether each bone lies beyond the elbow or the knee.
    is_outer: Vec<bool>,
    /// The node of the body that moves each bone.
    nodes: Vec<Option<usize>>,
    /// The skin of the body, after a cut through all of it.
    skin: Option<Arc<SkinPieces>>,
}

impl Kin {
    /// Nothing is known about the bones.
    pub const NONE: Self = Self {
        steps: Vec::new(),
        limbs: Vec::new(),
        is_outer: Vec::new(),
        nodes: Vec::new(),
        skin: None,
    };

    /// `parents[i]` is the parent of node `i` of the body that `template` is the
    /// ragdoll of.
    pub fn of(slots: &[SlotNode], parents: &[Option<usize>], template: &crate::Template) -> Self {
        let way_up = |slot: &SlotNode| -> Vec<usize> {
            let mut way = Vec::new();
            let mut at = match *slot {
                SlotNode::Body(node) => Some(node),
                SlotNode::Child => None,
            };
            while let Some(node) = at.filter(|_| way.len() < usize::from(u8::MAX) / 2) {
                way.push(node);
                at = parents.get(node).copied().flatten();
            }
            way
        };
        let ways: Vec<Vec<usize>> = slots.iter().map(way_up).collect();
        let mut steps = Vec::with_capacity(slots.len() * slots.len());
        for from in &ways {
            for to in &ways {
                let shared = (from.iter().rev().zip(to.iter().rev()))
                    .take_while(|(a, b)| a == b)
                    .count();
                steps.push(match shared {
                    0 => u8::MAX,
                    _ => (from.len() + to.len() - 2 * shared) as u8,
                });
            }
        }
        // The parts of the ragdoll on the way from each bone to the root.
        let parts: Vec<Vec<Group>> = (ways.iter())
            .map(|way| {
                let part = |node: &usize| template.parts.iter().find(|part| part.node == *node);
                way.iter().filter_map(part).map(|part| part.group).collect()
            })
            .collect();
        let limb = |groups: &Vec<Group>| match groups.first() {
            None | Some(Group::Head) => Group::Core,
            Some(&group) => group,
        };
        let is_outer =
            |groups: &Vec<Group>| limb(groups) != Group::Core && groups.get(1) == groups.first();
        Self {
            limbs: parts.iter().map(limb).collect(),
            is_outer: parts.iter().map(is_outer).collect(),
            nodes: (slots.iter())
                .map(|slot| match *slot {
                    SlotNode::Body(node) => Some(node),
                    SlotNode::Child => None,
                })
                .collect(),
            skin: None,
            steps,
        }
    }

    /// The same bones on a body whose skin a cut left in the pieces `skin`.
    pub fn with_skin(self, skin: Option<&Arc<SkinPieces>>) -> Self {
        Self {
            skin: skin.cloned(),
            ..self
        }
    }

    /// How many steps along the skeleton lie between the bones `from` and `to`.
    fn steps(&self, from: Option<u16>, to: usize) -> u8 {
        let row = |from: u16| usize::from(from) * self.nodes.len();
        (from
            .and_then(|from| self.steps.get(row(from) + to))
            .copied())
        .unwrap_or(0)
    }

    /// The slot that `valid` accepts and that is the fewest bones away from the
    /// bone `own`. Of equal ones it is the one nearest to `at`. `places` has the
    /// place of each slot.
    fn nearest(
        &self,
        own: Option<u16>,
        at: Vec3,
        places: &[Vec3],
        valid: &dyn Fn(u16) -> bool,
    ) -> Option<u16> {
        (places.iter().enumerate())
            .filter(|(slot, _)| valid(*slot as u16))
            .map(|(slot, place)| {
                let steps = self.steps(own, slot);
                (steps, place.distance_squared(at), slot as u16)
            })
            .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, _, slot)| slot)
    }

    /// The island of the skin on `side` that is nearest to `at`, on the bone
    /// `own` or on the nearest bones that have skin there. None when the pieces
    /// of the skin are not known or do not matter.
    pub fn skin_island(&self, side: Side, own: Option<u16>, at: Vec3) -> Option<u8> {
        let bones = &self.skin.as_ref()?.0[usize::from(side == Side::Pos)];
        let skin = |slot: usize| {
            let bone = bones.get((*self.nodes.get(slot)?)?)?;
            (!bone.points.is_empty()).then_some(bone)
        };
        let own = own.filter(|own| {
            self.nodes
                .get(usize::from(*own))
                .is_some_and(Option::is_some)
        })?;
        if let Some(bone) = skin(usize::from(own)) {
            return bone.island(at);
        }
        let near: Vec<(u8, &BoneSkin)> = (0..self.nodes.len())
            .filter_map(|slot| Some((self.steps(Some(own), slot), skin(slot)?)))
            .collect();
        let fewest = near.iter().map(|(steps, _)| *steps).min()?;
        (near.iter().filter(|(steps, _)| *steps == fewest))
            .filter_map(|(_, bone)| bone.nearest(at))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, island)| island)
    }

    /// The arm or the leg that the bone `slot` moves with, or the trunk.
    pub fn limb(&self, slot: u16) -> Group {
        (self.limbs.get(usize::from(slot)).copied()).unwrap_or(Group::Core)
    }

    /// Whether a surface can reach from the bone `a` to the bone `b` without a
    /// long stretch: both are on one arm or leg, or none of them lies beyond the
    /// elbow or the knee.
    pub fn is_beside(&self, a: u16, b: u16) -> bool {
        self.limb(a) == self.limb(b) || self.outer_limb(a) == self.outer_limb(b)
    }

    /// The arm or the leg of a bone beyond the elbow or the knee. The skin of the
    /// upper arm and the thigh runs on into the trunk, so they count as trunk.
    fn outer_limb(&self, slot: u16) -> Group {
        match self.is_outer.get(usize::from(slot)) {
            Some(true) => self.limb(slot),
            _ => Group::Core,
        }
    }
}

/// The bone with the most weight.
pub fn main_bone(joints: [u16; 4], weights: [f32; 4]) -> Option<u16> {
    (joints.into_iter().zip(weights))
        .filter(|(_, weight)| *weight > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(joint, _)| joint)
}

/// What a cut does to a rigid mesh hung on one body node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RigidCut {
    /// The mesh stays as it is, on `-`.
    Keep,
    /// The mesh goes whole to one side.
    Whole(Side),
    /// The plane decides: the mesh is cut, or goes whole to the side it lies on.
    ByPlane,
}

/// What a cut does to a rigid mesh hung on body node `hook`. A mesh whose
/// hook is posed on one side goes whole to that side. A mesh whose hook is
/// posed on both sides is cut by the plane. A mesh whose hook is posed on
/// neither side stays as it is.
pub fn rigid_cut(drivers: &[NodeDriver], hook: Option<usize>) -> RigidCut {
    let d = hook
        .and_then(|h| drivers.get(h).copied())
        .unwrap_or(NodeDriver::UNPOSED);
    match (d.on(Side::Neg), d.on(Side::Pos)) {
        (true, true) => RigidCut::ByPlane,
        (true, false) => RigidCut::Whole(Side::Neg),
        (false, true) => RigidCut::Whole(Side::Pos),
        (false, false) => RigidCut::Keep,
    }
}

/// Settles the skin of a mesh that lies wholly on `side` of a cut.
///
/// Only the vertices that triangles use count. When no slot those vertices
/// weight is posed on `side` but one is posed on the other side, the mesh goes
/// to the other side. When none is posed on either side, the mesh stays on `-`
/// untouched. Every weight on a slot that may not skin the vertex is dropped,
/// and a vertex left with no weight binds to the nearest slot that may. When the
/// side has two or more islands, each connected piece of the mesh keeps the
/// bones of one island. Returns the side the mesh goes to and whether `data`
/// was rewritten.
pub fn settle_whole_side(data: &mut MeshData, side: Side, args: &SliceArgs<'_>) -> (Side, bool) {
    let n_verts = data.positions.len();
    if n_verts == 0 || !data.is_skinned() {
        return (side, false);
    }
    let rules = SlotRules { args };
    let used = used_vertices(&data.indices, n_verts);
    let side = match weighted_sides(data, &used, rules) {
        _ if rules.follows_skin() => side,
        (true, true) => side,
        (true, false) => Side::Neg,
        (false, true) => Side::Pos,
        (false, false) => return (Side::Neg, false),
    };
    let fallbacks = SideFallbacks::new(rules, side);
    let skin_mats = args.skin_matrices;
    let posed = |data: &MeshData, vi: usize| -> Vec3 {
        blend_skin_pos(
            skin_mats,
            data.joints[vi],
            data.weights[vi],
            Vec3::from_array(data.positions[vi]),
        )
    };

    let mut vert_target_isl = vec![0u8; n_verts];
    if let Some(first_isl) = rules.multi_island(side)
        && data.indices.len() >= 3
    {
        let islands = rules.islands(side);
        let mut pieces = Pieces::new(islands);
        let mut posed_pos = vec![Vec3::ZERO; n_verts];
        let mut points = vec![0u32; n_verts];
        for vi in (0..n_verts).filter(|&vi| used[vi]) {
            posed_pos[vi] = posed(data, vi);
            points[vi] = pieces.point(posed_pos[vi]);
        }
        for tri in data.indices.as_chunks::<3>().0 {
            if tri.iter().all(|&i| (i as usize) < n_verts) {
                pieces.join(tri.map(|i| points[i as usize]));
            }
        }
        for vi in (0..n_verts).filter(|&vi| used[vi]) {
            let piece = pieces.piece(points[vi]);
            pieces.middle[piece].0 += posed_pos[vi];
            pieces.middle[piece].1 += 1;
            let bone = main_bone(data.joints[vi], data.weights[vi]);
            if let Some(island) = args.kin.skin_island(side, bone, posed_pos[vi]) {
                pieces.weigh(piece, island, 1.0);
                continue;
            }
            for k in 0..4 {
                let (w, slot) = (data.weights[vi][k], data.joints[vi][k]);
                if w > 0.0 && rules.on(slot, side) {
                    let isl = islands.get(usize::from(slot)).copied().unwrap_or(0);
                    pieces.weigh(piece, isl, w);
                } else if w > 0.0 {
                    pieces.miss(piece, slot, w);
                }
            }
        }
        let settled = pieces.settle(rules, side, first_isl);
        for vi in (0..n_verts).filter(|&vi| used[vi]) {
            vert_target_isl[vi] = settled[pieces.piece(points[vi])];
        }
    }

    let mut rewrote = false;
    for vi in (0..n_verts).filter(|&vi| used[vi]) {
        let target_isl = vert_target_isl[vi];
        let wp = posed(data, vi);
        let (fj, fw, changed) = filter_skin_for_side(
            data.joints[vi],
            data.weights[vi],
            wp,
            &|slot| rules.valid(slot, side, target_isl),
            args,
            fallbacks.of(target_isl),
        );
        if !changed {
            continue;
        }
        let n0 = data
            .normals
            .get(vi)
            .copied()
            .map_or(Vec3::Z, Vec3::from_array);
        let wn = blend_skin_norm(skin_mats, data.joints[vi], data.weights[vi], n0);
        let (rp, rn) = unskin_point_normal(skin_matrix_of(skin_mats, fj, fw), wp, wn);
        data.positions[vi] = rp;
        if vi < data.normals.len() {
            data.normals[vi] = rn;
        }
        data.joints[vi] = fj;
        data.weights[vi] = fw;
        rewrote = true;
    }
    (side, rewrote)
}

/// Which bone slots may skin a vertex on each side of a cut.
#[derive(Clone, Copy)]
struct SlotRules<'a, 'b> {
    args: &'a SliceArgs<'b>,
}

impl SlotRules<'_, '_> {
    /// The island of every slot on `side`, or an empty table.
    fn islands(&self, side: Side) -> &[u8] {
        match side {
            Side::Neg => self.args.slot_neg_island,
            Side::Pos => self.args.slot_pos_island,
        }
    }

    /// Whether `slot` is posed on `side`. The side's island table decides when
    /// it is given, and `slot_side` decides when it is empty. On `+`, a slot
    /// outside `allow_pos_slots` is never posed.
    fn on(&self, slot: u16, side: Side) -> bool {
        let s = usize::from(slot);
        let table = self.islands(side);
        let posed = if table.is_empty() {
            slot_allowed(slot, side, self.args.slot_side)
        } else {
            table.get(s).is_some_and(|&isl| isl > 0)
        };
        posed
            && (side == Side::Neg
                || self
                    .args
                    .allow_pos_slots
                    .is_none_or(|mask| mask.get(s).copied().unwrap_or(false)))
    }

    /// Whether `slot` may skin a vertex of a piece on `side` that belongs to
    /// island `isl`. An island of 0 means the side has one island.
    fn valid(&self, slot: u16, side: Side, isl: u8) -> bool {
        self.on(slot, side) && (isl == 0 || self.islands(side).get(usize::from(slot)) == Some(&isl))
    }

    /// Whether the plane alone divides the mesh. The cut left the skin of the body
    /// in known pieces, and each point of clothes on that body follows the piece
    /// next to it, also where none of its own bones is on that side.
    fn follows_skin(&self) -> bool {
        let kin = self.args.kin;
        let is_posed = |side| (0..self.slot_count()).any(|slot| self.on(slot as u16, side));
        kin.skin.is_some()
            && kin.nodes.iter().any(Option::is_some)
            && is_posed(Side::Neg)
            && is_posed(Side::Pos)
    }

    fn slot_count(&self) -> usize {
        self.args
            .skin_matrices
            .len()
            .max(self.args.slot_neg_island.len())
            .max(self.args.slot_pos_island.len())
    }

    /// The first island of `side` when the posed slots of that side belong to
    /// two or more islands, else `None`.
    fn multi_island(&self, side: Side) -> Option<u8> {
        let mut first = 0u8;
        for (slot, &isl) in self.islands(side).iter().enumerate() {
            if isl == 0 || !self.on(slot as u16, side) {
                continue;
            }
            if first == 0 {
                first = isl;
            } else if isl != first {
                return Some(first);
            }
        }
        None
    }

    /// The island of the posed slots of `side`, when they have the same one. 0
    /// when there is no such slot or no table.
    fn only_island(&self, side: Side) -> u8 {
        (self.islands(side).iter().enumerate())
            .find(|&(slot, &isl)| isl > 0 && self.on(slot as u16, side))
            .map_or(0, |(_, &isl)| isl)
    }

    /// The island of the skin at the place `at` on the bone `own`. When the skin
    /// is not known, it is the island of the posed slot on `side` that
    /// `nearest_valid_slot` finds, or `default` when there is none.
    fn nearest_island(&self, side: Side, own: Option<u16>, at: Vec3, default: u8) -> u8 {
        if let Some(island) = self.args.kin.skin_island(side, own, at) {
            return island;
        }
        let islands = self.islands(side);
        let island = |slot: u16| islands.get(usize::from(slot)).copied().unwrap_or(0);
        let valid = |slot: u16| island(slot) > 0 && self.on(slot, side);
        nearest_valid_slot(own, at, &valid, self.args, None).map_or(default, island)
    }
}

/// The slots a vertex on one side of a cut binds to when none of its own
/// bones may skin it, computed once per mesh.
struct SideFallbacks {
    side: Option<u16>,
    island: [Option<u16>; 256],
}

impl SideFallbacks {
    fn new(rules: SlotRules<'_, '_>, side: Side) -> Self {
        let given = match side {
            Side::Neg => rules.args.fallback_slot.0,
            Side::Pos => rules.args.fallback_slot.1,
        };
        let side_fallback = if rules.on(given, side) {
            Some(given)
        } else {
            (0..rules.slot_count())
                .map(|s| s as u16)
                .find(|&s| rules.on(s, side))
        };
        let mut island = [None; 256];
        for (slot, &isl) in rules.islands(side).iter().enumerate() {
            let entry = &mut island[usize::from(isl)];
            if isl > 0 && entry.is_none() && rules.on(slot as u16, side) {
                *entry = Some(slot as u16);
            }
        }
        Self {
            side: side_fallback,
            island,
        }
    }

    /// The fallback slot of a piece in island `isl`, where 0 means the side
    /// has one island.
    fn of(&self, isl: u8) -> Option<u16> {
        if isl > 0 {
            self.island[usize::from(isl)].or(self.side)
        } else {
            self.side
        }
    }
}

/// The connected pieces of a mesh, and how much of the weights of each piece
/// lies on each island of one side. Points closer than 2 mm count as one
/// point, so a seam of the texture does not part a piece.
struct Pieces {
    /// The point of the grid that each place has.
    grid: HashMap<(i32, i32, i32), u32>,
    /// The next point on the way to the first point of the piece.
    parent: Vec<u32>,
    /// The number of the piece that each first point begins, or `u32::MAX`.
    number: Vec<u32>,
    /// For each piece and each island, the sum of the weights.
    scores: Vec<f32>,
    /// For each piece, the sum of its points and their count.
    middle: Vec<(Vec3, usize)>,
    /// How much each bone that is not on the side weighs in each piece.
    missing: HashMap<(usize, u16), f32>,
    /// How many islands the side has, and one more for the number 0.
    islands: usize,
}

impl Pieces {
    fn new(islands: &[u8]) -> Self {
        Self {
            grid: HashMap::default(),
            parent: Vec::new(),
            number: Vec::new(),
            scores: Vec::new(),
            middle: Vec::new(),
            missing: HashMap::default(),
            islands: 1 + usize::from(islands.iter().copied().max().unwrap_or(0)),
        }
    }

    /// The point of the grid at the place `at`.
    fn point(&mut self, at: Vec3) -> u32 {
        let key = (at * 500.0).round().as_ivec3();
        *(self.grid.entry((key.x, key.y, key.z))).or_insert_with(|| {
            let point = self.parent.len() as u32;
            self.parent.push(point);
            point
        })
    }

    /// The first point of the piece that `point` belongs to.
    fn first(&mut self, mut point: u32) -> u32 {
        while self.parent[point as usize] != point {
            let next = self.parent[point as usize];
            self.parent[point as usize] = self.parent[next as usize];
            point = self.parent[point as usize];
        }
        point
    }

    /// Joins the pieces of the three corners of a triangle.
    fn join(&mut self, corners: [u32; 3]) {
        let [a, b, c] = corners.map(|corner| self.first(corner));
        self.parent[b as usize] = a;
        self.parent[c as usize] = a;
    }

    /// The number of the piece of `point`. All triangles have to be joined.
    fn piece(&mut self, point: u32) -> usize {
        let first = self.first(point) as usize;
        self.number.resize(self.parent.len(), u32::MAX);
        if self.number[first] == u32::MAX {
            self.number[first] = self.middle.len() as u32;
            self.middle.push((Vec3::ZERO, 0));
            self.scores.resize(self.scores.len() + self.islands, 0.0);
        }
        self.number[first] as usize
    }

    fn weigh(&mut self, piece: usize, island: u8, weight: f32) {
        self.scores[piece * self.islands + usize::from(island)] += weight;
    }

    /// Counts a weight on a bone that is not on the side.
    fn miss(&mut self, piece: usize, slot: u16, weight: f32) {
        *self.missing.entry((piece, slot)).or_insert(0.0) += weight;
    }

    /// The bone with the most weight in a piece that has none on the side.
    fn missed(&self, piece: usize) -> Option<u16> {
        (self.missing.iter())
            .filter(|((own, _), _)| *own == piece)
            .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.1.cmp(&a.0.1)))
            .map(|((_, slot), _)| *slot)
    }

    /// The island of each piece: the one with most of its weights, or the
    /// nearest one when no weight counts.
    fn settle(&self, rules: SlotRules<'_, '_>, side: Side, first_isl: u8) -> Vec<u8> {
        (self.scores.chunks(self.islands))
            .zip(&self.middle)
            .enumerate()
            .map(|(piece, (scores, &(sum, count)))| {
                (scores.iter().enumerate())
                    .filter(|(_, score)| **score > 0.0)
                    .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(&a.0)))
                    .map_or_else(
                        || {
                            let middle = sum / count.max(1) as f32;
                            rules.nearest_island(side, self.missed(piece), middle, first_isl)
                        },
                        |(island, _)| island as u8,
                    )
            })
            .collect()
    }
}

/// Marks the vertices that some whole triangle of `indices` uses.
fn used_vertices(indices: &[u32], n_verts: usize) -> Vec<bool> {
    let mut used = vec![false; n_verts];
    for tri in indices.as_chunks::<3>().0 {
        if tri.iter().all(|&i| (i as usize) < n_verts) {
            for &i in tri {
                used[i as usize] = true;
            }
        }
    }
    used
}

/// Whether any slot that a used vertex weights is posed on `-` and on `+`.
fn weighted_sides(mesh: &MeshData, used: &[bool], rules: SlotRules<'_, '_>) -> (bool, bool) {
    let mut weighted = vec![false; rules.slot_count()];
    for (vi, _) in used.iter().enumerate().filter(|&(_, &u)| u) {
        for k in 0..4 {
            if mesh.weights[vi][k] > 0.0
                && let Some(w) = weighted.get_mut(usize::from(mesh.joints[vi][k]))
            {
                *w = true;
            }
        }
    }
    let any_on = |side: Side| {
        weighted
            .iter()
            .enumerate()
            .any(|(slot, &w)| w && rules.on(slot as u16, side))
    };
    (any_on(Side::Neg), any_on(Side::Pos))
}

/// The share of its weights that a point needs on the bones of a limb to go
/// with it in a cut of that limb alone (`SliceArgs::allow_pos_slots`). Right at
/// the plane a small share is enough, so the plane alone draws the line of the
/// cut there, also in the cloth and skin next to a joint. `SCOPE_FAR_M` metres
/// past the plane and farther, half of the weights have to be on the limb.
const SCOPE_AT_PLANE: f32 = 0.1;
const SCOPE_FAR: f32 = 0.5;
const SCOPE_FAR_M: f32 = 0.08;

/// How many metres of skin or cloth one whole share of the weights stands for.
/// Near a joint the share goes from 0 to 1 over about this length.
const SCOPE_METRES: f32 = 0.12;

/// Whether a point goes with the limb in a cut of that limb alone. `share` is
/// the share of its weights on the bones of the limb, and `past` is how far it
/// lies past the plane, in metres. The point goes with the limb where the
/// result is 0 or more. The result changes evenly from point to point, so the
/// line where it is 0 is smooth.
#[inline]
pub fn scope_of(share: f32, past: f32) -> f32 {
    let far = (past / SCOPE_FAR_M).clamp(0.0, 1.0);
    share - (SCOPE_AT_PLANE + (SCOPE_FAR - SCOPE_AT_PLANE) * far)
}

/// The two bounds of the piece that a cut takes away, for each point of a
/// mesh. A point goes with the piece where both are 0 or more.
#[derive(Default)]
struct Bounds {
    /// How far the point lies past the plane, in metres.
    plane: Vec<f32>,
    /// `scope_of` of the point. Empty when the cut goes through the whole body.
    scope: Vec<f32>,
    /// The share of the weights on the bones of the limb, or empty.
    share: Vec<f32>,
}

impl Bounds {
    /// Where the edge from the point `from` of the piece to the point `to`
    /// outside of it leaves the piece: 0 at `from` and 1 at `to`.
    fn exit(&self, from: usize, to: usize) -> f32 {
        [&self.plane, &self.scope]
            .into_iter()
            .filter_map(|bound| Some((*bound.get(from)?, *bound.get(to)?)))
            .map(|(inside, outside)| exit_of(inside, outside))
            .fold(1.0, f32::min)
    }
}

/// Where an edge leaves a bound whose value is `inside` at its first end, which
/// is 0 or more, and `outside` at its second: 0 at the first end, 1 at the
/// second, and 1 when the second end keeps the bound too.
#[inline]
fn exit_of(inside: f32, outside: f32) -> f32 {
    match outside < 0.0 {
        true => (inside / (inside - outside)).clamp(0.0, 1.0),
        false => 1.0,
    }
}

/// An edge of a posed mesh between a point that belongs to a limb and a point
/// that belongs to the rest of the body. Each end has its place and the share
/// of its weights on the bones of the limb.
#[derive(Clone, Copy, Debug)]
pub struct LimbEdge([(Vec3, f32); 2]);

/// How far the end of a limb may leave the plane of its cut and still count as
/// flat, in metres.
const FLAT_END_M: f32 = 0.001;

impl LimbEdge {
    /// Whether the cut of the limb alone leaves `plane` on this edge.
    fn leaves(&self, plane: SlicePlane) -> bool {
        let past = self.0.map(|(at, _)| plane.signed_distance(at));
        if past[0].max(past[1]) <= FLAT_END_M {
            return false;
        }
        let scope = [0, 1].map(|end| scope_of(self.0[end].1, past[end]));
        [(0, 1), (1, 0)].into_iter().any(|(from, to)| {
            past[from] >= 0.0 && scope[from] >= 0.0 && scope[to] < 0.0 && {
                let along = exit_of(past[from], past[to]).min(exit_of(scope[from], scope[to]));
                past[from] + (past[to] - past[from]) * along > FLAT_END_M
            }
        })
    }
}

/// The edges of a skinned mesh where it stops belonging to a limb. `limb` says
/// for each bone slot whether the bone belongs to the limb. Edges between two
/// points of `open_verts` are left out, because a cut closes no single cloth.
pub fn limb_edges(
    mesh: &MeshData,
    skin_matrices: &[Mat4],
    limb: &[bool],
    open_verts: Option<&[bool]>,
) -> Vec<LimbEdge> {
    if !mesh.is_skinned() {
        return Vec::new();
    }
    let shares: Vec<f32> = (mesh.joints.iter().zip(&mesh.weights))
        .map(|(joints, weights)| {
            let (mut on_limb, mut all) = (0.0, 0.0);
            for (joint, weight) in joints.iter().zip(weights).filter(|(_, w)| **w > 0.0) {
                all += weight;
                if limb.get(usize::from(*joint)).copied().unwrap_or(false) {
                    on_limb += weight;
                }
            }
            if all > 0.0 { on_limb / all } else { 0.0 }
        })
        .collect();
    let is_open = |at: u32| open_verts.is_some_and(|open| open.get(at as usize) == Some(&true));
    let mut edges: Vec<(u32, u32)> = Vec::new();
    for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            let (Some(first), Some(second)) = (shares.get(from as usize), shares.get(to as usize))
            else {
                continue;
            };
            if first.max(*second) >= SCOPE_AT_PLANE
                && first.min(*second) < SCOPE_FAR
                && !(is_open(from) && is_open(to))
            {
                edges.push((from.min(to), from.max(to)));
            }
        }
    }
    edges.sort_unstable();
    edges.dedup();
    let end = |at: u32| {
        let at = at as usize;
        let rest = Vec3::from_array(mesh.positions[at]);
        let place = blend_skin_pos(skin_matrices, mesh.joints[at], mesh.weights[at], rest);
        (place, shares[at])
    };
    (edges.into_iter())
        .map(|(from, to)| LimbEdge([end(from), end(to)]))
        .collect()
}

/// A bone of a limb: the joint it starts at, its direction and its length.
#[derive(Clone, Copy, Debug)]
pub struct LimbBone {
    pub joint: Vec3,
    pub along: Vec3,
    pub length: f32,
}

/// How far a cut may move down the bone to find a flat end, in metres and as a
/// share of the bone from its joint, and how far apart the tried places are.
const MOVE_MOST_M: f32 = 0.12;
const MOVE_MOST_SHARE: f32 = 0.8;
const MOVE_STEP_M: f32 = 0.01;

/// The plane nearest to `plane` that goes through the limb alone.
///
/// A plane that crosses the armpit or the crotch also crosses the trunk. A cut
/// of the limb alone then has to leave the plane where the trunk begins, and
/// its end is bent. This function moves the plane down the bone and turns it
/// toward a right angle to the bone, as little as it can, until the end is flat.
/// `layers` has the `limb_edges` of each mesh that the cut goes through. When no
/// plane gives all of them a flat end, the plane with the most flat ends wins.
pub fn plane_through_limb(
    plane: SlicePlane,
    bone: LimbBone,
    layers: &[Vec<LimbEdge>],
) -> SlicePlane {
    let bent = |plane: SlicePlane| {
        (layers.iter())
            .filter(|edges| edges.iter().any(|edge| edge.leaves(plane)))
            .count()
    };
    let mut best = (bent(plane), plane);
    if best.0 == 0 {
        return plane;
    }
    let start = (plane.point - bone.joint).dot(bone.along);
    let most = (bone.length * MOVE_MOST_SHARE - start).min(MOVE_MOST_M);
    let steps = (most / MOVE_STEP_M).floor().max(0.0) as usize;
    let mut tries: Vec<(f32, SlicePlane)> = Vec::new();
    for turn in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let normal = plane.normal.lerp(bone.along, turn).normalize_or_zero();
        for step in 0..=steps {
            let moved = step as f32 * MOVE_STEP_M;
            // A turn by 10 degrees counts as much as a move by 1 cm.
            let cost = moved * 100.0 + plane.normal.angle_between(normal).to_degrees() * 0.1;
            let point = plane.point + bone.along * moved;
            tries.push((cost, SlicePlane::new(point, normal)));
        }
    }
    tries.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, tried) in tries {
        let count = bent(tried);
        if count < best.0 {
            best = (count, tried);
        }
        if count == 0 {
            break;
        }
    }
    best.1
}

const PLANE_EPS: f32 = 1.0e-5;
const WELD_SCALE: f32 = 2000.0; // 0.5 mm spatial weld grid
const MAX_BRIDGE_GAP: f32 = 0.022; // 2.2 cm KOTOR seam bridge tolerance
const MIN_LOOP_AREA: f32 = 1.5e-4; // 1.5 cm^2 minimum cappable cross-section
const MIN_GARMENT_AREA: f32 = 1.0e-5; // 0.1 cm^2, for a strap or a buckle beside a limb
const COLLAR_PUSH_M: f32 = 0.0016; // 1.6 mm outward push against Z-fighting
/// A cap vertex whose rim distance (the cap colour's red) is below this lies
/// on the cut's seam with the body and stays on the cut plane.
pub const CAP_SEAM_RIM_DIST: f32 = 0.05;
/// How far the cap's rounded lip rises off the cut plane inside the seam.
pub const CAP_DOME_M: f32 = 0.0022;
/// How far the cap's slag relief moves a vertex up or down on top of the lip.
pub const CAP_RELIEF_M: f32 = 0.0014;

#[derive(Clone, Copy)]
struct CutVert {
    world_pos: Vec3,
    world_norm: Vec3,
    uv: [f32; 2],
    uv1: [f32; 2],
    color: [f32; 4],
    joints: [u16; 4],
    weights: [f32; 4],
    /// The point of the whole mesh that lies next to it.
    near: u32,
}

/// An oriented cut-plane segment `(a -> b)` in CCW order as seen from `+normal`
/// (i.e. capping `Side::Neg`).
#[derive(Clone, Copy)]
struct CutSeg {
    a: usize,
    b: usize,
}

/// The edge that a cut leaves on one garment, before it is closed
/// (`close_garments`).
#[derive(Default)]
pub struct Rim {
    verts: Vec<CutVert>,
    segs: Vec<CutSeg>,
    /// The island of each point on the `-` and on the `+` side.
    islands: [Vec<u8>; 2],
}

impl Rim {
    /// Gives the points the bone slots of another model. `slots_of` has the slots
    /// that follow a bone there, with the share of each one. A weight on a bone
    /// without a slot is left out.
    pub fn rebind(&mut self, slots_of: &dyn Fn(u16) -> Vec<(u16, f32)>) {
        let mut known: HashMap<u16, Vec<(u16, f32)>> = HashMap::default();
        for vert in &mut self.verts {
            let mut all: Vec<(u16, f32)> = Vec::new();
            for (joint, weight) in vert.joints.into_iter().zip(vert.weights) {
                if weight <= 0.0 {
                    continue;
                }
                for &(slot, share) in &*known.entry(joint).or_insert_with(|| slots_of(joint)) {
                    match all.iter_mut().find(|(own, _)| *own == slot) {
                        Some((_, own)) => *own += weight * share,
                        None => all.push((slot, weight * share)),
                    }
                }
            }
            (vert.joints, vert.weights) = top4_normalized(&mut all, None);
        }
    }

    fn add(&mut self, other: Self) {
        let first = self.verts.len();
        self.segs.extend(other.segs.iter().map(|seg| CutSeg {
            a: first + seg.a,
            b: first + seg.b,
        }));
        self.verts.extend(other.verts);
        for (own, other) in self.islands.iter_mut().zip(other.islands) {
            own.extend(other);
        }
    }

    /// Where each point lies in `plane`, as in `CapMesh::uvs`, and the number of
    /// the point of the whole mesh next to it.
    pub fn points(&self, plane: SlicePlane) -> impl Iterator<Item = (Vec2, u32)> + '_ {
        let (u_axis, v_axis) = plane.basis();
        self.verts.iter().map(move |vert| {
            let from = vert.world_pos - plane.point;
            (Vec2::new(from.dot(u_axis), from.dot(v_axis)), vert.near)
        })
    }
}

/// What `slice` does with the edge that the cut leaves.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ends {
    /// Closes it. A hole in the mesh stays a hole in the end.
    Closed,
    /// Closes it, and the holes inside of it too.
    Covered,
    /// Leaves it open and gives it back.
    Open,
}

#[inline]
fn blend_skin_pos(matrices: &[Mat4], joints: [u16; 4], weights: [f32; 4], rest_pos: Vec3) -> Vec3 {
    // Fast path for single-bone vertices (~85%+ of KOTOR skin vertices).
    if weights[1] == 0.0 && weights[2] == 0.0 && weights[3] == 0.0 && weights[0] > 0.0 {
        return matrices
            .get(usize::from(joints[0]))
            .copied()
            .unwrap_or(Mat4::IDENTITY)
            .transform_point3(rest_pos);
    }
    let mut m = Mat4::ZERO;
    let mut total = 0.0f32;
    for i in 0..4 {
        let w = weights[i];
        if w > 0.0
            && let Some(&jm) = matrices.get(usize::from(joints[i]))
        {
            m += jm * w;
            total += w;
        }
    }
    if total <= 1.0e-6 {
        return matrices
            .first()
            .copied()
            .unwrap_or(Mat4::IDENTITY)
            .transform_point3(rest_pos);
    }
    if (total - 1.0).abs() > 1.0e-4 {
        m *= 1.0 / total;
    }
    m.transform_point3(rest_pos)
}

#[inline]
fn blend_skin_norm(
    matrices: &[Mat4],
    joints: [u16; 4],
    weights: [f32; 4],
    rest_norm: Vec3,
) -> Vec3 {
    if weights[1] == 0.0 && weights[2] == 0.0 && weights[3] == 0.0 && weights[0] > 0.0 {
        let m = matrices
            .get(usize::from(joints[0]))
            .copied()
            .unwrap_or(Mat4::IDENTITY);
        return (Mat3::from_mat4(m) * rest_norm).normalize_or_zero();
    }
    let mut m = Mat4::ZERO;
    let mut total = 0.0f32;
    for i in 0..4 {
        let w = weights[i];
        if w > 0.0
            && let Some(&jm) = matrices.get(usize::from(joints[i]))
        {
            m += jm * w;
            total += w;
        }
    }
    if total <= 1.0e-6 {
        let fallback = matrices.first().copied().unwrap_or(Mat4::IDENTITY);
        return (Mat3::from_mat4(fallback) * rest_norm).normalize_or_zero();
    }
    if (total - 1.0).abs() > 1.0e-4 {
        m *= 1.0 / total;
    }
    (Mat3::from_mat4(m) * rest_norm).normalize_or_zero()
}

#[inline]
fn unskin_point_normal(mat: Mat4, world_pos: Vec3, world_norm: Vec3) -> ([f32; 3], [f32; 3]) {
    let inv = if mat.determinant().abs() > 1.0e-8 {
        mat.inverse()
    } else {
        Mat4::IDENTITY
    };
    let rest_p = inv.transform_point3(world_pos);
    // Forward normal skinning is `(M^-1)^T * N_rest`; inverse back to rest space is `M^T * N_world`.
    // For rigid rotations `M^T == M^-1`; for non-uniform scale `M^T` is the exact inverse of `(M^-1)^T`.
    let rest_n = (Mat3::from_mat4(mat).transpose() * world_norm).normalize_or_zero();
    (rest_p.to_array(), rest_n.to_array())
}

#[inline]
fn unskin_point_normal_cached(
    matrices: &[Mat4],
    inv_matrices: &[Mat4],
    joints: [u16; 4],
    weights: [f32; 4],
    world_pos: Vec3,
    world_norm: Vec3,
) -> ([f32; 3], [f32; 3]) {
    // O(1) lookup without 4x4 matrix inversion for single-bone vertices.
    if weights[1] == 0.0 && weights[2] == 0.0 && weights[3] == 0.0 && weights[0] > 0.0 {
        let slot = usize::from(joints[0]);
        if let (Some(&mat), Some(&inv)) = (matrices.get(slot), inv_matrices.get(slot)) {
            let rest_p = inv.transform_point3(world_pos);
            let rest_n = (Mat3::from_mat4(mat).transpose() * world_norm).normalize_or_zero();
            return (rest_p.to_array(), rest_n.to_array());
        }
    }
    let mat = skin_matrix_of(matrices, joints, weights);
    unskin_point_normal(mat, world_pos, world_norm)
}

#[inline]
fn slot_allowed(slot: u16, side: Side, slot_side: &dyn Fn(u16) -> Option<Side>) -> bool {
    match slot_side(slot) {
        None => true, // split bone exists on both sides
        Some(s) => s == side,
    }
}

/// The slot that `valid` accepts and that is the fewest bones away from the bone
/// `own` (`SliceArgs::kin`). Of equal ones it is the one nearest to
/// `world_pos`. It is `fallback` when no slot position is known or no slot is
/// accepted.
fn nearest_valid_slot(
    own: Option<u16>,
    world_pos: Vec3,
    valid: &dyn Fn(u16) -> bool,
    args: &SliceArgs<'_>,
    fallback: Option<u16>,
) -> Option<u16> {
    (args.kin.nearest(own, world_pos, args.slot_positions, valid)).or(fallback)
}

/// Drops every weight on a slot that `valid` rejects and renormalizes the
/// rest. A vertex left with no weight, or with none to begin with, binds
/// wholly to the nearest accepted slot. Returns the skin and whether it changed.
fn filter_skin_for_side(
    joints: [u16; 4],
    weights: [f32; 4],
    world_pos: Vec3,
    valid: &dyn Fn(u16) -> bool,
    args: &SliceArgs<'_>,
    fallback: Option<u16>,
) -> ([u16; 4], [f32; 4], bool) {
    let mut out_w = weights;
    let mut changed = false;
    let mut kept = 0.0f32;
    for i in 0..4 {
        if out_w[i] > 0.0 {
            if valid(joints[i]) {
                kept += out_w[i];
            } else {
                out_w[i] = 0.0;
                changed = true;
            }
        }
    }
    if kept > 1.0e-4 {
        if !changed {
            return (joints, weights, false);
        }
        let inv = 1.0 / kept;
        let mut comp_j = [0u16; 4];
        let mut comp_w = [0.0f32; 4];
        let mut dst = 0usize;
        for i in 0..4 {
            if out_w[i] > 0.0 {
                comp_j[dst] = joints[i];
                comp_w[dst] = out_w[i] * inv;
                dst += 1;
            }
        }
        return (comp_j, comp_w, true);
    }
    let own = main_bone(joints, weights);
    match nearest_valid_slot(own, world_pos, valid, args, fallback) {
        Some(pick) => ([pick, 0, 0, 0], [1.0, 0.0, 0.0, 0.0], true),
        None => (joints, weights, false),
    }
}

fn skin_matrix_of(matrices: &[Mat4], joints: [u16; 4], weights: [f32; 4]) -> Mat4 {
    let mut m = Mat4::ZERO;
    let mut total = 0.0f32;
    for i in 0..4 {
        let w = weights[i];
        if w > 0.0
            && let Some(&jm) = matrices.get(usize::from(joints[i]))
        {
            m += jm * w;
            total += w;
        }
    }
    if total <= 1.0e-6 {
        matrices.first().copied().unwrap_or(Mat4::IDENTITY)
    } else if (total - 1.0).abs() > 1.0e-4 {
        m * (1.0 / total)
    } else {
        m
    }
}

fn merge_interp_skin(
    ja: [u16; 4],
    wa: [f32; 4],
    jb: [u16; 4],
    wb: [f32; 4],
    t: f32,
) -> ([u16; 4], [f32; 4]) {
    let mut entries: [(u16, f32); 8] = [(0, 0.0); 8];
    let mut len = 0usize;
    let mut add = |slot: u16, weight: f32| {
        if weight <= 1.0e-6 {
            return;
        }
        for e in &mut entries[..len] {
            if e.0 == slot {
                e.1 += weight;
                return;
            }
        }
        if len < 8 {
            entries[len] = (slot, weight);
            len += 1;
        }
    };
    let s = 1.0 - t;
    for i in 0..4 {
        add(ja[i], wa[i] * s);
        add(jb[i], wb[i] * t);
    }
    entries[..len].sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out_j = [0u16; 4];
    let mut out_w = [0.0f32; 4];
    let keep = len.min(4);
    let mut sum = 0.0f32;
    for i in 0..keep {
        out_j[i] = entries[i].0;
        out_w[i] = entries[i].1;
        sum += entries[i].1;
    }
    if sum > 1.0e-6 {
        let inv = 1.0 / sum;
        for w in &mut out_w[..keep] {
            *w *= inv;
        }
    } else {
        out_j[0] = ja[0];
        out_w[0] = 1.0;
    }
    (out_j, out_w)
}

#[inline]
fn lerp2(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

#[inline]
fn lerp4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

/// Slices a skinned or rigid mesh along `args.plane`, emitting `-` and `+`
/// meshes, watertight caps (unless `open_sheet`), and exterior scorch collars.
pub fn slice_mesh(mesh: &MeshData, args: &SliceArgs<'_>) -> SliceOutput {
    slice(mesh, args, true, Ends::Closed).0
}

/// Slices a garment that a limb goes through, as `slice_mesh` does. The limb
/// fills what the inner side of the garment leaves open, for example inside a
/// hem that is folded in, so the ends of the garment have no holes.
pub fn slice_garment(mesh: &MeshData, args: &SliceArgs<'_>) -> SliceOutput {
    slice(mesh, args, true, Ends::Covered).0
}

/// Slices one mesh of an outfit and leaves its ends open. The outline of a
/// sleeve can run through several meshes, so no single mesh has the whole of
/// it. `close_garments` closes the ends of all of them together.
pub fn slice_open_garment(mesh: &MeshData, args: &SliceArgs<'_>) -> (SliceOutput, Rim) {
    slice(mesh, args, true, Ends::Open)
}

/// The two closed ends of a limb's clothes, on the `-` and on the `+` side.
/// `rims` has the edges of all meshes of the outfit. `args` belongs to the
/// model that moves the ends, and `Rim::rebind` gave the edges its bone slots.
/// The ends have no holes, as those of `slice_garment`.
///
/// `skin` has the edge of the limb itself, when it is known. Where the clothes
/// leave a wide opening, such as a collar, the skin inside of it closes the
/// outline.
pub fn close_garments(rims: Vec<Rim>, skin: Option<Rim>, args: &SliceArgs<'_>) -> [CapMesh; 2] {
    let mut all = Rim::default();
    for rim in rims {
        all.add(rim);
    }
    let clothes = all.segs.len();
    if let Some(skin) = skin {
        all.add(skin);
    }
    let [mut neg_cap, mut pos_cap] = [CapMesh::default(), CapMesh::default()];
    if clothes == 0 || args.plane.normal.length_squared() < 0.5 {
        return [neg_cap, pos_cap];
    }
    let rules = SlotRules { args };
    for (side, islands) in [Side::Neg, Side::Pos].into_iter().zip(&mut all.islands) {
        let Some(first) = rules.multi_island(side) else {
            continue;
        };
        for (vert, island) in all.verts.iter().zip(islands).filter(|(_, own)| **own == 0) {
            let bone = main_bone(vert.joints, vert.weights);
            *island = rules.nearest_island(side, bone, vert.world_pos, first);
        }
    }
    let inverse: Vec<Mat4> = args.skin_matrices.iter().map(inverse_of).collect();
    let (u_axis, v_axis) = args.plane.basis();
    let project = |at: Vec3| {
        let from = at - args.plane.point;
        Vec2::new(from.dot(u_axis), from.dot(v_axis))
    };
    build_caps(
        rules,
        (
            &SideFallbacks::new(rules, Side::Neg),
            &SideFallbacks::new(rules, Side::Pos),
        ),
        &inverse,
        true,
        (u_axis, v_axis),
        &all.verts,
        &all.segs,
        &project,
        (&all.islands[0], &all.islands[1]),
        (&mut neg_cap, &mut pos_cap),
        Some(clothes),
    );
    [neg_cap, pos_cap]
}

/// The inverse of a skin matrix, or no change for a matrix without one.
fn inverse_of(matrix: &Mat4) -> Mat4 {
    match matrix.determinant().abs() > 1.0e-8 {
        true => matrix.inverse(),
        false => Mat4::IDENTITY,
    }
}

/// The closed ends and the bands around them that `slice_mesh` would make,
/// without the two halves of the mesh.
/// The edge of the cut is for `close_garments`.
pub fn slice_ends(mesh: &MeshData, args: &SliceArgs<'_>) -> (SliceOutput, Rim) {
    slice(mesh, args, false, Ends::Closed)
}

fn slice(
    mesh: &MeshData,
    args: &SliceArgs<'_>,
    wants_halves: bool,
    ends: Ends,
) -> (SliceOutput, Rim) {
    let n_verts = mesh.positions.len();
    if n_verts == 0 || mesh.indices.len() < 3 || args.plane.normal.length_squared() < 0.5 {
        return Default::default();
    }
    let skinned = mesh.is_skinned();
    let has_normals = mesh.normals.len() == n_verts;
    let has_uvs = mesh.uvs.len() == n_verts;
    let has_uvs1 = mesh.uvs1.len() == n_verts;
    let has_colors = mesh.colors.len() == n_verts;

    let rules = SlotRules { args };
    let whole = |side: Side| {
        let out = SliceOutput {
            straddled: false,
            whole_side: Some(side),
            ..SliceOutput::default()
        };
        (out, Rim::default())
    };
    // Only vertices that some triangle uses decide where the mesh goes. A mesh
    // puts geometry only on a side where a bone its used vertices weight is
    // posed, and stays whole on `-` when no such bone is posed on either side.
    // Clothes are divided like the skin inside of them instead.
    let used = used_vertices(&mesh.indices, n_verts);
    if skinned && !rules.follows_skin() {
        match weighted_sides(mesh, &used, rules) {
            (true, true) => {}
            (false, true) => return whole(Side::Pos),
            _ => return whole(Side::Neg),
        }
    }

    let rigid_mat = args
        .skin_matrices
        .first()
        .copied()
        .unwrap_or(Mat4::IDENTITY);
    let rigid_rot = Mat3::from_mat4(rigid_mat);

    let scoped = skinned && args.allow_pos_slots.is_some();
    let mut posed_pos = Vec::with_capacity(n_verts);
    let mut dist = Vec::with_capacity(n_verts);
    let mut bounds = Bounds::default();
    let mut any_neg = false;
    let mut any_pos = false;

    // Position-only pass: skip normal transforms & normalizations for the ~95%
    // of vertices that never touch the cut plane or get re-skinned.
    for (v, &is_used) in used.iter().enumerate() {
        if !is_used {
            posed_pos.push(Vec3::ZERO);
            dist.push(0.0);
            if scoped {
                bounds.plane.push(0.0);
                bounds.scope.push(0.0);
                bounds.share.push(0.0);
            }
            continue;
        }
        let p0 = Vec3::from_array(mesh.positions[v]);
        let pw = if skinned {
            blend_skin_pos(args.skin_matrices, mesh.joints[v], mesh.weights[v], p0)
        } else {
            rigid_mat.transform_point3(p0)
        };
        let mut d = args.plane.signed_distance(pw);
        if skinned && let Some(mask) = args.allow_pos_slots {
            let mut w_allow = 0.0f32;
            let mut w_total = 0.0f32;
            let mut all_pure_pos = true;
            for k in 0..4 {
                let w = mesh.weights[v][k];
                if w > 0.0 {
                    let slot = mesh.joints[v][k];
                    w_total += w;
                    if mask.get(usize::from(slot)).copied().unwrap_or(false) {
                        w_allow += w;
                    }
                    if !rules.on(slot, Side::Pos) || rules.on(slot, Side::Neg) {
                        all_pure_pos = false;
                    }
                }
            }
            let share = if w_total > 0.0 {
                w_allow / w_total
            } else {
                0.0
            };
            if d.abs() < PLANE_EPS {
                d = 0.0;
            }
            let mut scope = scope_of(share, d);
            if scope >= 0.0 && all_pure_pos {
                // Wholly severed distal child bone (e.g. bent forearm/hand or
                // shin/foot hanging off a cut parent): keep intact on `Side::Pos`.
                d = d.max(1.0e-4);
                scope = 1.0;
            }
            bounds.plane.push(d);
            bounds.scope.push(scope);
            bounds.share.push(share);
            if scope < 0.0 {
                // Out-of-scope body part (torso / robe skirt / non-target limb):
                // keep strictly on `Side::Neg`. `bounds` has its true distance.
                d = d.min(-1.0e-4);
            }
        } else if d.abs() < PLANE_EPS {
            d = 0.0;
        }
        if d < 0.0 {
            any_neg = true;
        } else if d > 0.0 {
            any_pos = true;
        }
        posed_pos.push(pw);
        dist.push(d);
    }

    if !any_neg || !any_pos {
        return whole(if any_pos && !any_neg {
            Side::Pos
        } else {
            Side::Neg
        });
    }

    // Precompute inverse skin matrices ONCE per cut instead of inverting per vertex.
    let inv_skin_matrices: Vec<Mat4> = args.skin_matrices.iter().map(inverse_of).collect();
    let inv_rigid_mat = inv_skin_matrices.first().copied().unwrap_or(Mat4::IDENTITY);
    let rigid_rot_t = rigid_rot.transpose();

    // The posed normals, each computed when it is first asked for.
    let posed_norms: RefCell<Vec<Option<Vec3>>> = RefCell::new(vec![None; n_verts]);
    let pose_norm_of = |v: usize| -> Vec3 {
        if !has_normals {
            return Vec3::Z;
        }
        *posed_norms.borrow_mut()[v].get_or_insert_with(|| {
            let n0 = Vec3::from_array(mesh.normals[v]);
            if skinned {
                blend_skin_norm(args.skin_matrices, mesh.joints[v], mesh.weights[v], n0)
            } else {
                (rigid_rot * n0).normalize_or_zero()
            }
        })
    };

    // Triangle clipping.
    #[derive(Clone, Copy)]
    enum VRef {
        Orig(u32),
        Cut(usize),
    }

    let mut cut_verts: Vec<CutVert> = Vec::new();
    let mut edge_cache: HashMap<(u32, u32), usize> = HashMap::default();
    let mut neg_tris: Vec<[VRef; 3]> = Vec::with_capacity(mesh.indices.len() / 3);
    let mut pos_tris: Vec<[VRef; 3]> = Vec::with_capacity(mesh.indices.len() / 3);
    let mut cut_segs: Vec<CutSeg> = Vec::new();
    // The source triangle of every entry of `neg_tris` and `pos_tris`.
    let mut neg_src: Vec<u32> = Vec::with_capacity(mesh.indices.len() / 3);
    let mut pos_src: Vec<u32> = Vec::with_capacity(mesh.indices.len() / 3);

    let mut get_cut_vert = |a: u32, b: u32| -> usize {
        let key = if a < b { (a, b) } else { (b, a) };
        if let Some(&idx) = edge_cache.get(&key) {
            return idx;
        }
        let (ia, ib) = (a as usize, b as usize);
        let da = dist[ia];
        let db = dist[ib];
        let denom = da - db;
        let t = if scoped && da >= 0.0 {
            bounds.exit(ia, ib)
        } else if scoped {
            1.0 - bounds.exit(ib, ia)
        } else if denom.abs() > 1.0e-9 {
            (da / denom).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let world_pos = posed_pos[ia].lerp(posed_pos[ib], t);
        let world_norm = pose_norm_of(ia)
            .lerp(pose_norm_of(ib), t)
            .normalize_or_zero();
        let uv = if has_uvs {
            lerp2(mesh.uvs[ia], mesh.uvs[ib], t)
        } else {
            [0.0, 0.0]
        };
        let uv1 = if has_uvs1 {
            lerp2(mesh.uvs1[ia], mesh.uvs1[ib], t)
        } else {
            [0.0, 0.0]
        };
        let color = if has_colors {
            lerp4(mesh.colors[ia], mesh.colors[ib], t)
        } else {
            [1.0, 1.0, 1.0, 1.0]
        };
        let (joints, weights) = if skinned {
            merge_interp_skin(
                mesh.joints[ia],
                mesh.weights[ia],
                mesh.joints[ib],
                mesh.weights[ib],
                t,
            )
        } else {
            ([0; 4], [1.0, 0.0, 0.0, 0.0])
        };
        let idx = cut_verts.len();
        cut_verts.push(CutVert {
            world_pos,
            world_norm,
            uv,
            uv1,
            color,
            joints,
            weights,
            near: if t < 0.5 { a } else { b },
        });
        edge_cache.insert(key, idx);
        idx
    };

    for (ti, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let src = ti as u32;
        let [i0, i1, i2] = *tri;
        if (i0 as usize) >= n_verts || (i1 as usize) >= n_verts || (i2 as usize) >= n_verts {
            continue;
        }
        let s0 = dist[i0 as usize] >= 0.0;
        let s1 = dist[i1 as usize] >= 0.0;
        let s2 = dist[i2 as usize] >= 0.0;
        if !s0 && !s1 && !s2 {
            neg_src.push(src);
            neg_tris.push([VRef::Orig(i0), VRef::Orig(i1), VRef::Orig(i2)]);
            continue;
        }
        if s0 && s1 && s2 {
            pos_src.push(src);
            pos_tris.push([VRef::Orig(i0), VRef::Orig(i1), VRef::Orig(i2)]);
            continue;
        }
        // Rotate so `a` is the lone vertex on its side (preserves winding!).
        let (a, b, c, lone_pos) = if s0 != s1 && s0 != s2 {
            (i0, i1, i2, s0)
        } else if s1 != s0 && s1 != s2 {
            (i1, i2, i0, s1)
        } else {
            (i2, i0, i1, s2)
        };
        let ab = get_cut_vert(a, b);
        let ac = get_cut_vert(a, c);
        let is_open_tri = args.open_verts.is_some_and(|ov| {
            ov.get(a as usize).copied().unwrap_or(false)
                && ov.get(b as usize).copied().unwrap_or(false)
                && ov.get(c as usize).copied().unwrap_or(false)
        });
        if lone_pos {
            // a is Pos; b, c are Neg.
            pos_src.push(src);
            pos_tris.push([VRef::Orig(a), VRef::Cut(ab), VRef::Cut(ac)]);
            neg_src.push(src);
            neg_tris.push([VRef::Cut(ab), VRef::Orig(b), VRef::Orig(c)]);
            neg_src.push(src);
            neg_tris.push([VRef::Cut(ab), VRef::Orig(c), VRef::Cut(ac)]);
            // Neg triangle runs `ac -> ab` along the cut edge; capping Neg (normal +N)
            // runs `ab -> ac` so the cap faces outward (+N).
            if !is_open_tri {
                cut_segs.push(CutSeg { a: ab, b: ac });
            }
        } else {
            // a is Neg; b, c are Pos.
            neg_src.push(src);
            neg_tris.push([VRef::Orig(a), VRef::Cut(ab), VRef::Cut(ac)]);
            pos_src.push(src);
            pos_tris.push([VRef::Cut(ab), VRef::Orig(b), VRef::Orig(c)]);
            pos_src.push(src);
            pos_tris.push([VRef::Cut(ab), VRef::Orig(c), VRef::Cut(ac)]);
            // Neg triangle runs `ab -> ac` along the cut edge; outward +N cap runs `ac -> ab`.
            if !is_open_tri {
                cut_segs.push(CutSeg { a: ac, b: ab });
            }
        }
    }

    // Precompute per-triangle dominant physics island on BOTH sides whenever a side
    // has multiple disconnected physics islands, so no body triangle, cut rim, cap,
    // or collar ever stretches like rubber across independently-moving islands!
    let compute_tri_islands = |tris: &[[VRef; 3]], side: Side| -> Option<Vec<u8>> {
        if !skinned || tris.is_empty() {
            return None;
        }
        let first_isl = rules.multi_island(side)?;
        let side_islands = rules.islands(side);
        let vref_pos = |r: VRef| -> Vec3 {
            match r {
                VRef::Orig(i) => posed_pos[i as usize],
                VRef::Cut(ci) => cut_verts[ci].world_pos,
            }
        };
        let vref_skin = |r: VRef| -> ([u16; 4], [f32; 4]) {
            match r {
                VRef::Orig(i) => (mesh.joints[i as usize], mesh.weights[i as usize]),
                VRef::Cut(ci) => (cut_verts[ci].joints, cut_verts[ci].weights),
            }
        };
        let mut pieces = Pieces::new(side_islands);
        // The point of the grid of each corner, found once.
        let mut own = vec![u32::MAX; n_verts];
        let mut cut = vec![u32::MAX; cut_verts.len()];
        let mut corners = Vec::with_capacity(tris.len());
        for tri in tris {
            let points = tri.map(|corner| {
                let known = match corner {
                    VRef::Orig(i) => &mut own[i as usize],
                    VRef::Cut(ci) => &mut cut[ci],
                };
                if *known == u32::MAX {
                    *known = pieces.point(vref_pos(corner));
                }
                *known
            });
            pieces.join(points);
            corners.push(points[0]);
        }
        for (tri, &point) in tris.iter().zip(&corners) {
            let piece = pieces.piece(point);
            for &corner in tri {
                pieces.middle[piece].0 += vref_pos(corner);
                pieces.middle[piece].1 += 1;
                let (joints, weights) = vref_skin(corner);
                for k in 0..4 {
                    if weights[k] <= 0.0 {
                        continue;
                    }
                    let island = side_islands.get(usize::from(joints[k]));
                    match island.filter(|_| rules.on(joints[k], side)) {
                        Some(&isl) => pieces.weigh(piece, isl, weights[k]),
                        None => pieces.miss(piece, joints[k], weights[k]),
                    }
                }
            }
        }
        let mut settled = pieces.settle(rules, side, first_isl);
        // The island of the skin at each corner, when it is known.
        let mut on_skin: HashMap<(u32, bool), Option<u8>> = HashMap::default();
        let mut skin_below = |corner: VRef| -> Option<u8> {
            let key = match corner {
                VRef::Orig(i) => (i, false),
                VRef::Cut(ci) => (ci as u32, true),
            };
            *on_skin.entry(key).or_insert_with(|| {
                let (joints, weights) = vref_skin(corner);
                let bone = main_bone(joints, weights);
                args.kin.skin_island(side, bone, vref_pos(corner))
            })
        };
        let below: Vec<Option<u8>> = (tris.iter())
            .map(|tri| {
                let [a, b, c] = tri.map(&mut skin_below);
                if b == c { b } else { a }
            })
            .collect();
        let area = |tri: &[VRef; 3]| {
            let [a, b, c] = tri.map(vref_pos);
            (b - a).cross(c - a).length() / 2.0
        };
        if below.iter().any(Option::is_some) {
            pieces.scores.fill(0.0);
            for ((tri, &point), island) in tris.iter().zip(&corners).zip(&below) {
                if let Some(island) = *island {
                    let piece = pieces.piece(point);
                    pieces.weigh(piece, island, area(tri));
                }
            }
            settled = pieces.settle(rules, side, first_isl);
        }
        let mut out: Vec<u8> = (corners.iter())
            .map(|&point| settled[pieces.piece(point)])
            .collect();
        if ends == Ends::Open {
            // One sheet can be a tunic and its sleeve. It tears between them when
            // much of it belongs to each.
            let own: Vec<u8> = (tris.iter().zip(&out).zip(&below))
                .map(|((tri, &settled), below)| {
                    if let Some(island) = *below {
                        return island;
                    }
                    let mut scores = [0.0f32; 256];
                    let mut other: Option<(u16, f32)> = None;
                    for &corner in tri {
                        let (joints, weights) = vref_skin(corner);
                        for (joint, weight) in joints.into_iter().zip(weights) {
                            if weight > 0.0 && rules.on(joint, side) {
                                scores[usize::from(side_islands[usize::from(joint)])] += weight;
                            } else if other.is_none_or(|(_, most)| weight > most) {
                                other = Some((joint, weight));
                            }
                        }
                    }
                    let most = (1..=u8::MAX)
                        .filter(|&island| scores[usize::from(island)] > 0.0)
                        .max_by(|&a, &b| scores[usize::from(a)].total_cmp(&scores[usize::from(b)]));
                    // The cloth beside the cut can hang on bones of the other
                    // side alone. It goes with the nearest bone of this side.
                    most.unwrap_or_else(|| {
                        let middle = tri.map(vref_pos).into_iter().sum::<Vec3>() / 3.0;
                        rules.nearest_island(side, other.map(|(bone, _)| bone), middle, settled)
                    })
                })
                .collect();
            let mut areas: HashMap<(usize, u8), f32> = HashMap::default();
            for ((tri, &point), &own) in tris.iter().zip(&corners).zip(&own) {
                *areas.entry((pieces.piece(point), own)).or_insert(0.0) += area(tri);
            }
            for ((island, &point), &own) in out.iter_mut().zip(&corners).zip(&own) {
                if areas[&(pieces.piece(point), own)] > TEAR_M2 {
                    *island = own;
                }
            }
        }
        Some(out)
    };

    let neg_tri_islands = compute_tri_islands(&neg_tris, Side::Neg);
    let pos_tri_islands = compute_tri_islands(&pos_tris, Side::Pos);
    let neg_fallbacks = SideFallbacks::new(rules, Side::Neg);
    let pos_fallbacks = SideFallbacks::new(rules, Side::Pos);

    let mut cut_vert_island_neg = vec![0u8; cut_verts.len()];
    if let Some(ref islands) = neg_tri_islands {
        for (ti, tri) in neg_tris.iter().enumerate() {
            let isl = islands[ti];
            for &vr in tri {
                if let VRef::Cut(ci) = vr
                    && cut_vert_island_neg[ci] == 0
                {
                    cut_vert_island_neg[ci] = isl;
                }
            }
        }
    }
    let mut cut_vert_island_pos = vec![0u8; cut_verts.len()];
    if let Some(ref islands) = pos_tri_islands {
        for (ti, tri) in pos_tris.iter().enumerate() {
            let isl = islands[ti];
            for &vr in tri {
                if let VRef::Cut(ci) = vr
                    && cut_vert_island_pos[ci] == 0
                {
                    cut_vert_island_pos[ci] = isl;
                }
            }
        }
    }

    // Extract closed loops and triangulate locally-skinned caps.
    let (u_axis, v_axis) = args.plane.basis();
    let project = |p: Vec3| -> Vec2 {
        let d = p - args.plane.point;
        Vec2::new(d.dot(u_axis), d.dot(v_axis))
    };

    let mut neg_cap = CapMesh::default();
    let mut pos_cap = CapMesh::default();

    if ends != Ends::Open && !args.open_sheet && !cut_segs.is_empty() {
        build_caps(
            rules,
            (&neg_fallbacks, &pos_fallbacks),
            &inv_skin_matrices,
            skinned,
            (u_axis, v_axis),
            &cut_verts,
            &cut_segs,
            &project,
            (&cut_vert_island_neg, &cut_vert_island_pos),
            (&mut neg_cap, &mut pos_cap),
            (ends == Ends::Covered).then_some(cut_segs.len()),
        );
    }

    let build_side = |tris: &[[VRef; 3]],
                      side: Side,
                      fallbacks: &SideFallbacks,
                      tri_islands: Option<&[u8]>|
     -> MeshData {
        let est_v = (tris.len() / 2 + cut_verts.len()).min(n_verts + cut_verts.len());
        let mut out = MeshData {
            positions: Vec::with_capacity(est_v),
            normals: if has_normals {
                Vec::with_capacity(est_v)
            } else {
                Vec::new()
            },
            uvs: if has_uvs {
                Vec::with_capacity(est_v)
            } else {
                Vec::new()
            },
            uvs1: if has_uvs1 {
                Vec::with_capacity(est_v)
            } else {
                Vec::new()
            },
            colors: if has_colors {
                Vec::with_capacity(est_v)
            } else {
                Vec::new()
            },
            joints: if skinned {
                Vec::with_capacity(est_v)
            } else {
                Vec::new()
            },
            weights: if skinned {
                Vec::with_capacity(est_v)
            } else {
                Vec::new()
            },
            indices: Vec::with_capacity(tris.len() * 3),
        };
        let multi_isl = tri_islands.is_some();
        let mut orig_flat: Vec<u32> = if multi_isl {
            Vec::new()
        } else {
            vec![u32::MAX; n_verts]
        };
        let mut cut_flat: Vec<u32> = if multi_isl {
            Vec::new()
        } else {
            vec![u32::MAX; cut_verts.len()]
        };
        let mut orig_map: HashMap<(u32, u8), u32> = if multi_isl {
            HashMap::with_capacity_and_hasher(est_v, BuildHasherDefault::default())
        } else {
            HashMap::default()
        };
        let mut cut_map: HashMap<(usize, u8), u32> = if multi_isl {
            HashMap::with_capacity_and_hasher(cut_verts.len(), BuildHasherDefault::default())
        } else {
            HashMap::default()
        };
        for (ti, tri) in tris.iter().enumerate() {
            let isl = tri_islands.map_or(0, |v| v[ti]);
            let valid = |slot: u16| rules.valid(slot, side, isl);
            let eff_fallback = fallbacks.of(isl);
            for &vref in tri {
                let out_idx = match vref {
                    VRef::Orig(orig) => {
                        let existing = if !multi_isl {
                            orig_flat[orig as usize]
                        } else {
                            orig_map.get(&(orig, isl)).copied().unwrap_or(u32::MAX)
                        };
                        if existing != u32::MAX {
                            existing
                        } else {
                            let i = orig as usize;
                            let (pos, norm, j, w) = if skinned {
                                let (fj, fw, changed) = filter_skin_for_side(
                                    mesh.joints[i],
                                    mesh.weights[i],
                                    posed_pos[i],
                                    &valid,
                                    args,
                                    eff_fallback,
                                );
                                if changed {
                                    let (rp, rn) = unskin_point_normal_cached(
                                        args.skin_matrices,
                                        &inv_skin_matrices,
                                        fj,
                                        fw,
                                        posed_pos[i],
                                        pose_norm_of(i),
                                    );
                                    (rp, rn, fj, fw)
                                } else {
                                    let rn = if has_normals {
                                        mesh.normals[i]
                                    } else {
                                        [0.0, 0.0, 1.0]
                                    };
                                    (mesh.positions[i], rn, fj, fw)
                                }
                            } else {
                                let rn = if has_normals {
                                    mesh.normals[i]
                                } else {
                                    [0.0, 0.0, 1.0]
                                };
                                (mesh.positions[i], rn, [0; 4], [1.0, 0.0, 0.0, 0.0])
                            };
                            let idx = out.positions.len() as u32;
                            out.positions.push(pos);
                            if has_normals {
                                out.normals.push(norm);
                            }
                            if has_uvs {
                                out.uvs.push(mesh.uvs[i]);
                            }
                            if has_uvs1 {
                                out.uvs1.push(mesh.uvs1[i]);
                            }
                            if has_colors {
                                out.colors.push(mesh.colors[i]);
                            }
                            if skinned {
                                out.joints.push(j);
                                out.weights.push(w);
                            }
                            if !multi_isl {
                                orig_flat[orig as usize] = idx;
                            } else {
                                orig_map.insert((orig, isl), idx);
                            }
                            idx
                        }
                    }
                    VRef::Cut(ci) => {
                        let existing = if !multi_isl {
                            cut_flat[ci]
                        } else {
                            cut_map.get(&(ci, isl)).copied().unwrap_or(u32::MAX)
                        };
                        if existing != u32::MAX {
                            existing
                        } else {
                            let cv = cut_verts[ci];
                            let (pos, norm, j, w) = if skinned {
                                // Keep exact local edge-interpolated bone weights along the cut rim
                                // (filtered to this side & physics island) so multi-bone vertical and
                                // diagonal cuts bend naturally with spine/hip/shoulder joints!
                                let (fj, fw, _) = filter_skin_for_side(
                                    cv.joints,
                                    cv.weights,
                                    cv.world_pos,
                                    &valid,
                                    args,
                                    eff_fallback,
                                );
                                let (rp, rn) = unskin_point_normal_cached(
                                    args.skin_matrices,
                                    &inv_skin_matrices,
                                    fj,
                                    fw,
                                    cv.world_pos,
                                    cv.world_norm,
                                );
                                (rp, rn, fj, fw)
                            } else {
                                let rp = inv_rigid_mat.transform_point3(cv.world_pos).to_array();
                                let rn =
                                    (rigid_rot_t * cv.world_norm).normalize_or_zero().to_array();
                                (rp, rn, [0; 4], [1.0, 0.0, 0.0, 0.0])
                            };
                            let idx = out.positions.len() as u32;
                            out.positions.push(pos);
                            if has_normals {
                                out.normals.push(norm);
                            }
                            if has_uvs {
                                out.uvs.push(cv.uv);
                            }
                            if has_uvs1 {
                                out.uvs1.push(cv.uv1);
                            }
                            if has_colors {
                                out.colors.push(cv.color);
                            }
                            if skinned {
                                out.joints.push(j);
                                out.weights.push(w);
                            }
                            if !multi_isl {
                                cut_flat[ci] = idx;
                            } else {
                                cut_map.insert((ci, isl), idx);
                            }
                            idx
                        }
                    }
                };
                out.indices.push(out_idx);
            }
        }
        out
    };

    let half = |tris: &[[VRef; 3]], side, fallbacks: &SideFallbacks, islands: Option<&[u8]>| {
        match wants_halves {
            true => build_side(tris, side, fallbacks, islands),
            false => MeshData::default(),
        }
    };
    let neg = half(
        &neg_tris,
        Side::Neg,
        &neg_fallbacks,
        neg_tri_islands.as_deref(),
    );
    let pos = half(
        &pos_tris,
        Side::Pos,
        &pos_fallbacks,
        pos_tri_islands.as_deref(),
    );

    let (neg_collar, pos_collar) = if args.collar_width > 1.0e-4 && !args.open_sheet {
        // The island each source triangle's halves took on a side, or `None`
        // when the source triangle put nothing on that side.
        let source_islands = |src: &[u32], tri_islands: Option<&[u8]>| -> Vec<Option<u8>> {
            let mut out = vec![None; mesh.indices.len() / 3];
            for (ti, &si) in src.iter().enumerate() {
                out[si as usize] = Some(tri_islands.map_or(0, |v| v[ti]));
            }
            out
        };
        let collar = |side: Side, fallbacks: &SideFallbacks, src_islands: &[Option<u8>]| {
            build_collar(
                mesh,
                &posed_pos,
                &pose_norm_of,
                (&dist, &bounds),
                rules,
                &inv_skin_matrices,
                skinned,
                (side, fallbacks, src_islands),
                (u_axis, v_axis),
            )
        };
        (
            collar(
                Side::Neg,
                &neg_fallbacks,
                &source_islands(&neg_src, neg_tri_islands.as_deref()),
            ),
            collar(
                Side::Pos,
                &pos_fallbacks,
                &source_islands(&pos_src, pos_tri_islands.as_deref()),
            ),
        )
    } else {
        (CollarMesh::default(), CollarMesh::default())
    };

    let out = SliceOutput {
        neg,
        pos,
        neg_cap,
        pos_cap,
        neg_collar,
        pos_collar,
        straddled: true,
        whole_side: None,
    };
    // A mesh with the bones of one loose piece needs no islands of its own, but
    // the other meshes of the outfit have to know which piece that is.
    let own_island = |side: Side, found: Vec<u8>| match rules.multi_island(side) {
        Some(_) => found,
        None => vec![rules.only_island(side); found.len()],
    };
    let rim = match args.open_sheet {
        false => Rim {
            verts: cut_verts,
            segs: cut_segs,
            islands: [
                own_island(Side::Neg, cut_vert_island_neg),
                own_island(Side::Pos, cut_vert_island_pos),
            ],
        },
        true => Rim::default(),
    };
    (out, rim)
}

/// Extracts welded 2D loops and builds locally-skinned inset rim rings +
/// ear-clipped interior fills for both `-` and `+` caps.
///
/// `clothes` has how many of `cut_segs` belong to clothes, whose ends have no
/// holes. The others belong to the skin inside them. It is None for a mesh that
/// is closed by itself.
#[allow(clippy::too_many_arguments)]
fn build_caps(
    rules: SlotRules<'_, '_>,
    (neg_fallbacks, pos_fallbacks): (&SideFallbacks, &SideFallbacks),
    inv_skin_matrices: &[Mat4],
    skinned: bool,
    (u_axis, v_axis): (Vec3, Vec3),
    cut_verts: &[CutVert],
    cut_segs: &[CutSeg],
    project: &dyn Fn(Vec3) -> Vec2,
    (cut_vert_island_neg, cut_vert_island_pos): (&[u8], &[u8]),
    (neg_cap, pos_cap): (&mut CapMesh, &mut CapMesh),
    clothes: Option<usize>,
) {
    let args = rules.args;
    // 1. Spatial weld on 0.5 mm 2D grid.
    let mut grid: HashMap<(i32, i32), usize> = HashMap::default();
    let mut welded_2d: Vec<Vec2> = Vec::new();
    let mut welded_sources: Vec<Vec<usize>> = Vec::new();
    let mut vert_to_weld = vec![0usize; cut_verts.len()];

    for (ci, cv) in cut_verts.iter().enumerate() {
        let p2 = project(cv.world_pos);
        let key = (
            (p2.x * WELD_SCALE).round() as i32,
            (p2.y * WELD_SCALE).round() as i32,
        );
        let wi = *grid.entry(key).or_insert_with(|| {
            let idx = welded_2d.len();
            welded_2d.push(p2);
            welded_sources.push(Vec::new());
            idx
        });
        vert_to_weld[ci] = wi;
        welded_sources[wi].push(ci);
    }
    // Refine welded 2D position to average of its source vertices.
    for (wi, sources) in welded_sources.iter().enumerate() {
        if sources.len() > 1 {
            let sum: Vec2 = sources
                .iter()
                .map(|&ci| project(cut_verts[ci].world_pos))
                .sum();
            welded_2d[wi] = sum / sources.len() as f32;
        }
    }

    // A cut of one limb alone leaves the plane where the limb ends before it.
    // `lifts` has how far each point of the rim lies past the plane, and is
    // empty when all of them lie on it.
    let mut lifts: Vec<f32> = Vec::new();
    if args.allow_pos_slots.is_some() {
        lifts = (welded_sources.iter())
            .map(|sources| {
                let past = |&ci: &usize| args.plane.signed_distance(cut_verts[ci].world_pos);
                sources.iter().map(past).sum::<f32>() / sources.len().max(1) as f32
            })
            .collect();
        if lifts.iter().all(|lift| lift.abs() < FLAT_M) {
            lifts.clear();
        }
    }

    // 2. Find the outlines of the area to close.
    let edges: Vec<[usize; 2]> = (cut_segs.iter())
        .map(|seg| [vert_to_weld[seg.a], vert_to_weld[seg.b]])
        .collect();
    let covers_holes = clothes.is_some();
    // Each loose piece that a cut through the whole body leaves gets ends of its
    // own.
    let limb_of = |vert: &CutVert| {
        let bone = main_bone(vert.joints, vert.weights);
        bone.map_or((Group::Core, Group::Core), |bone| {
            (args.kin.outer_limb(bone), args.kin.limb(bone))
        })
    };
    let mut own_ends: Vec<PieceEnd> = Vec::new();
    let by_piece = clothes.filter(|_| skinned && args.allow_pos_slots.is_none());
    if let Some(clothes) = by_piece {
        let limbs: Vec<(Group, Group)> = cut_verts.iter().map(limb_of).collect();
        let movers = [cut_vert_island_neg, cut_vert_island_pos].map(|islands| -> Vec<Mover> {
            (limbs.iter().enumerate())
                .map(|(vert, (outer, _))| (islands.get(vert).copied().unwrap_or(0), *outer))
                .collect()
        });
        let mut points = Points {
            at: std::mem::take(&mut welded_2d),
            limb: (welded_sources.iter())
                .map(|sources| limbs[sources[0]].1)
                .collect(),
            near: (0..welded_sources.len()).collect(),
        };
        own_ends = piece_ends(
            &mut points,
            &vert_to_weld,
            cut_segs.split_at(clothes),
            &movers,
        );
        for &near in &points.near[welded_sources.len()..] {
            welded_sources.push(welded_sources[near].clone());
        }
        welded_2d = points.at;
    }
    let (closed_loops, crossings) = if by_piece.is_some() {
        Default::default()
    } else if let Some(clothes) = clothes {
        let (clothes, skin) = edges.split_at(clothes);
        // The head has a mesh of its own, so the edge of the skin is open at the
        // neck. The end of the limb closes it with a straight line.
        let mut inside = skin.to_vec();
        for line in joined_loops(skin, &welded_2d) {
            let next = line.iter().cycle().skip(1);
            inside.extend(line.iter().zip(next).map(|(&a, &b)| [a, b]));
        }
        let outline = Outline::of(clothes, &inside, &welded_2d);
        (outline.loops, outline.added)
    } else {
        // The sheets of a mesh may cross themselves and each other. Then the
        // cap covers what all of them enclose together.
        let loops = joined_loops(&edges, &welded_2d);
        common_outlines(&loops, &welded_2d).unwrap_or((loops, Vec::new()))
    };
    for (at, near) in crossings {
        welded_2d.push(at);
        welded_sources.push(welded_sources[near].clone());
        if !lifts.is_empty() {
            lifts.push(lifts[near]);
        }
    }

    let least_area = if covers_holes {
        MIN_GARMENT_AREA
    } else {
        MIN_LOOP_AREA
    };

    // 3. Filter loops by area and classify outer (CCW, area > 0) vs holes (CW, area < 0).
    let mut outers: Vec<(Vec<usize>, f32)> = Vec::new();
    let mut holes: Vec<(Vec<usize>, f32)> = Vec::new();
    for mut lp in closed_loops {
        simplify_collinear(&mut lp, &welded_2d, &lifts);
        if lp.len() < 3 {
            continue;
        }
        let area = signed_area_2d(&lp, &welded_2d);
        if area.abs() < least_area {
            continue;
        }
        if area > 0.0 {
            outers.push((lp, area));
        } else {
            holes.push((lp, area));
        }
    }
    // The sides that each outline is on, and what moves its end there. `None` for
    // the outlines that both sides share.
    let mut moved_by: Vec<Option<[Option<Mover>; 2]>> = Vec::new();
    for PieceEnd { mut line, movers } in own_ends {
        simplify_collinear(&mut line, &welded_2d, &lifts);
        let area = signed_area_2d(&line, &welded_2d);
        if line.len() >= 3 && area >= least_area {
            outers.push((line, area));
            moved_by.push(Some(movers));
        }
    }
    // If all loops ended up CW (e.g. inverted source mesh winding), flip so they still cap!
    if outers.is_empty() && !holes.is_empty() {
        for (mut lp, area) in holes.drain(..) {
            lp.reverse();
            outers.push((lp, -area));
        }
    }
    if outers.is_empty() {
        return;
    }
    if covers_holes {
        holes.clear();
    }

    // Assign each hole to its smallest enclosing outer loop.
    let mut outer_holes: Vec<Vec<Vec<usize>>> = vec![Vec::new(); outers.len()];
    for (hole, _) in holes {
        let probe = welded_2d[hole[0]];
        let parent = outers
            .iter()
            .enumerate()
            .filter(|(_, (outer, _))| point_in_poly_2d(probe, outer, &welded_2d))
            .min_by(|a, b| a.1.1.total_cmp(&b.1.1))
            .map(|(i, _)| i);
        if let Some(pi) = parent {
            outer_holes[pi].push(hole);
        }
    }

    let mut with: Vec<With> = Vec::new();
    if skinned {
        let is_whole = args.allow_pos_slots.is_none();
        with = (welded_sources.iter())
            .map(|sources| {
                let verts = || sources.iter().map(|&source| (source, &cut_verts[source]));
                let island = |islands: &[u8]| {
                    let mut all = verts().filter_map(|(source, _)| islands.get(source).copied());
                    all.find(|&island| island > 0).unwrap_or(0)
                };
                let bone = verts().find_map(|(_, vert)| main_bone(vert.joints, vert.weights));
                let limb = match bone.filter(|_| is_whole) {
                    Some(bone) => args.kin.outer_limb(bone),
                    None => Group::Core,
                };
                (
                    [island(cut_vert_island_neg), island(cut_vert_island_pos)],
                    limb,
                )
            })
            .collect();
    }
    if skinned && by_piece.is_none() {
        let (whole, holes) = (
            std::mem::take(&mut outers),
            std::mem::take(&mut outer_holes),
        );
        for ((outline, area), holes) in whole.into_iter().zip(holes) {
            if !holes.is_empty() {
                outers.push((outline, area));
                outer_holes.push(holes);
                continue;
            }
            for part in cut_apart(outline, &with, &welded_2d) {
                let area = signed_area_2d(&part, &welded_2d);
                outers.push((part, area));
                outer_holes.push(Vec::new());
            }
        }
    }

    // The island that most of the length of an outline belongs to on one side,
    // or 0 when the side has one island. The number of points does not count,
    // because a sleeve has many more points than a trunk.
    let loop_island = |loops: &[&[usize]], cut_vert_islands: &[u8]| -> u8 {
        if !skinned {
            return 0;
        }
        let mut lengths: HashMap<u8, f32> = HashMap::default();
        for &lp in loops {
            for (at, &wi) in lp.iter().enumerate() {
                let next = lp[(at + 1) % lp.len()];
                let before = lp[(at + lp.len() - 1) % lp.len()];
                let here = welded_2d[wi];
                // A line that cuts two pieces apart is long and belongs to neither.
                let length = here.distance(welded_2d[next]).min(RUN_M)
                    + here.distance(welded_2d[before]).min(RUN_M);
                let mut islands: Vec<u8> = (welded_sources[wi].iter())
                    .filter_map(|&ci| cut_vert_islands.get(ci).copied())
                    .filter(|&island| island > 0)
                    .collect();
                islands.sort_unstable();
                islands.dedup();
                for island in islands {
                    *lengths.entry(island).or_insert(0.0) += length;
                }
            }
        }
        lengths
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
            .map_or(0, |(isl, _)| isl)
    };

    // Dominant bone finder for a set of welded loop vertices on a given side.
    let dominant_bone =
        |loops: &[&[usize]], side: Side, loop_isl: u8, fallbacks: &SideFallbacks| -> Option<u16> {
            if !skinned {
                return Some(0);
            }
            let mut scores: HashMap<u16, f32> = HashMap::default();
            for &lp in loops {
                for &wi in lp {
                    for &ci in &welded_sources[wi] {
                        let cv = cut_verts[ci];
                        for k in 0..4 {
                            if cv.weights[k] > 0.0 {
                                *scores.entry(cv.joints[k]).or_insert(0.0) += cv.weights[k];
                            }
                        }
                    }
                }
            }
            let most = |may: &dyn Fn(u16) -> bool| {
                (scores.iter().filter(|(slot, _)| may(**slot)))
                    .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)))
                    .map(|(slot, _)| *slot)
            };
            let posed = most(&|slot| rules.valid(slot, side, loop_isl));
            if posed.is_some() {
                return posed;
            }
            let mut c = Vec3::ZERO;
            let mut count = 0usize;
            for &lp in loops {
                for &wi in lp {
                    for &ci in &welded_sources[wi] {
                        c += cut_verts[ci].world_pos;
                        count += 1;
                    }
                }
            }
            let world_c = if count > 0 {
                c / count as f32
            } else {
                args.plane.point
            };
            nearest_valid_slot(
                most(&|_| true),
                world_c,
                &|s| rules.valid(s, side, loop_isl),
                args,
                fallbacks.of(loop_isl),
            )
        };

    let rigid_mat = args
        .skin_matrices
        .first()
        .copied()
        .unwrap_or(Mat4::IDENTITY);
    let to_world = |p2: Vec2| args.plane.point + u_axis * p2.x + v_axis * p2.y;

    let mut total_area = 0.0f32;
    let mut weighted_centroid = Vec3::ZERO;
    let mut best_chord_dist2 = 0.0f32;
    let mut best_chord: Option<[Vec3; 2]> = None;
    let mut largest_area = 0.0f32;

    moved_by.resize(outers.len(), None);
    for (((outer, area), hole_list), movers) in outers.iter().zip(&outer_holes).zip(&moved_by) {
        let mut all_slices: Vec<&[usize]> = Vec::with_capacity(1 + hole_list.len());
        all_slices.push(outer.as_slice());
        for h in hole_list {
            all_slices.push(h.as_slice());
        }

        let [neg_mover, pos_mover] = match movers {
            Some(movers) => movers.map(|mover| mover.map(|(island, limb)| (island, Some(limb)))),
            None => [cut_vert_island_neg, cut_vert_island_pos]
                .map(|islands| Some((loop_island(&all_slices, islands), None))),
        };
        let [neg_isl, pos_isl] = [neg_mover, pos_mover].map(|own| own.map_or(0, |own| own.0));
        let anchor_neg = dominant_bone(&all_slices, Side::Neg, neg_isl, neg_fallbacks);
        let anchor_pos = dominant_bone(&all_slices, Side::Pos, pos_isl, pos_fallbacks);

        // Accumulate centroid & chord across outer vertices; compute net area minus holes!
        let poly_pts: Vec<Vec2> = outer.iter().map(|&wi| welded_2d[wi]).collect();
        let holes_area: f32 = hole_list
            .iter()
            .map(|h| signed_area_2d(h, &welded_2d))
            .sum();
        let net_area = (*area + holes_area).max(0.0);
        if net_area < least_area {
            continue;
        }
        let c2: Vec2 = poly_pts.iter().copied().sum::<Vec2>() / poly_pts.len() as f32;
        weighted_centroid += to_world(c2) * net_area;
        total_area += net_area;
        if net_area > largest_area {
            largest_area = net_area;
            neg_cap.dominant_slot = neg_mover.map_or(neg_cap.dominant_slot, |_| anchor_neg);
            pos_cap.dominant_slot = pos_mover.map_or(pos_cap.dominant_slot, |_| anchor_pos);
        }
        // Approximate longest chord in 2D for spark/flash placement.
        for i in 0..poly_pts.len() {
            for j in (i + 1)..poly_pts.len() {
                let d2 = poly_pts[i].distance_squared(poly_pts[j]);
                if d2 > best_chord_dist2 {
                    best_chord_dist2 = d2;
                    best_chord = Some([to_world(poly_pts[i]), to_world(poly_pts[j])]);
                }
            }
        }

        // Triangulate with inset rim ring (rim_dist = 0 on boundary, 1 on inner ring & core).
        let hole_polys: Vec<Vec<Vec2>> = hole_list
            .iter()
            .map(|h| h.iter().map(|&wi| welded_2d[wi]).collect())
            .collect();
        let (cap_pts_2d, cap_rim_dist, cap_tris) = if hole_polys.is_empty() {
            triangulate_with_inset_ring(&poly_pts, *area)
        } else {
            triangulate_with_holes(&poly_pts, &hole_polys)
        };

        if cap_tris.is_empty() {
            continue;
        }

        // Precompute exact 2D distance from each cap vertex to the cut contour
        // (for the rounded 2-4 mm bevel lip + shallow 1-3 mm organic surface relief).
        let cap_edge_dist: Vec<f32> = cap_pts_2d
            .iter()
            .zip(&cap_rim_dist)
            .map(|(&p2, &rd)| {
                if rd < 0.05 {
                    0.0
                } else {
                    let mut d = min_dist_to_poly_edges(p2, &poly_pts);
                    for hp in &hole_polys {
                        d = d.min(min_dist_to_poly_edges(p2, hp));
                    }
                    d
                }
            })
            .collect();

        // Emit Neg cap (normal +N, CCW) and Pos cap (normal -N, CW) using local
        // per-vertex skinning: boundary vertices match the adjacent cut rim 1:1
        // and interior vertices blend smoothly from their 3 nearest boundary
        // vertices, eliminating all multi-bone stretching on vertical/diagonal cuts!
        let emit_cap = |cap: &mut CapMesh,
                        side: Side,
                        normal: Vec3,
                        mover: Option<(u8, Option<Group>)>,
                        fallbacks: &SideFallbacks,
                        flip: bool| {
            let Some((loop_isl, moving_limb)) = mover else {
                return;
            };
            let valid = |slot: u16| rules.valid(slot, side, loop_isl);
            let eff_fallback = fallbacks.of(loop_isl);

            // Collect per-boundary-vertex filtered local skin weights & edges.
            let mut b_pts: Vec<Vec2> = Vec::new();
            let mut b_skins: Vec<([u16; 4], [f32; 4])> = Vec::new();
            let mut b_edges: Vec<(usize, usize)> = Vec::new();
            if skinned {
                for &lp in &all_slices {
                    let start = b_pts.len();
                    let n_lp = lp.len();
                    for &wi in lp {
                        let p2 = welded_2d[wi];
                        let sources = &welded_sources[wi];
                        let (raw_j, raw_w) = if sources.len() == 1 {
                            let cv = cut_verts[sources[0]];
                            (cv.joints, cv.weights)
                        } else {
                            let mut acc: Vec<(u16, f32)> = Vec::new();
                            for &ci in sources {
                                let cv = cut_verts[ci];
                                for k in 0..4 {
                                    let w = cv.weights[k];
                                    if w > 0.0 {
                                        let j = cv.joints[k];
                                        if let Some(entry) = acc.iter_mut().find(|e| e.0 == j) {
                                            entry.1 += w;
                                        } else {
                                            acc.push((j, w));
                                        }
                                    }
                                }
                            }
                            top4_normalized(&mut acc, eff_fallback)
                        };
                        let (fj, fw, _) = filter_skin_for_side(
                            raw_j,
                            raw_w,
                            to_world(p2),
                            &valid,
                            args,
                            eff_fallback,
                        );
                        b_pts.push(p2);
                        b_skins.push((fj, fw));
                    }
                    for i in 0..n_lp {
                        b_edges.push((start + i, start + (i + 1) % n_lp));
                    }
                    // A line that `cut_apart` drew can end at a point that moves
                    // with the other limb. It takes over from its neighbour.
                    let limb = |at: usize| with[lp[at]].1;
                    let count = |of: Group| (0..n_lp).filter(|&at| limb(at) == of).count();
                    let own = moving_limb
                        .filter(|&of| count(of) > 0)
                        .or_else(|| (0..n_lp).map(limb).max_by_key(|&of| count(of)));
                    for at in (0..n_lp).filter(|&at| Some(limb(at)) != own) {
                        let here = b_pts[start + at];
                        let away = |other: &usize| b_pts[start + other].distance_squared(here);
                        let near = (0..n_lp)
                            .filter(|&other| Some(limb(other)) == own)
                            .min_by(|a, b| away(a).total_cmp(&away(b)));
                        if let Some(near) = near {
                            b_skins[start + at] = b_skins[start + near];
                        }
                    }
                }
            }

            // The rim off the plane, and the cap between its points.
            let rim: Vec<(Vec2, f32)> = (all_slices.iter())
                .filter(|_| !lifts.is_empty())
                .flat_map(|lp| lp.iter().map(|&wi| (welded_2d[wi], lifts[wi])))
                .collect();
            let rim_edges: Vec<(usize, usize)> = (all_slices.iter())
                .filter(|_| !lifts.is_empty())
                .scan(0, |start, lp| {
                    let first = *start;
                    *start += lp.len();
                    let count = lp.len();
                    Some((0..count).map(move |i| (first + i, first + (i + 1) % count)))
                })
                .flatten()
                .collect();

            // Displace interior vertices into a shallow rounded dome + organic slag relief
            // while keeping shared boundary vertices strictly locked to the cut plane (zero cracks).
            let mut posed_cap_pos: Vec<Vec3> = Vec::with_capacity(cap_pts_2d.len());
            for (&p2, (&rd, &d_edge)) in cap_pts_2d
                .iter()
                .zip(cap_rim_dist.iter().zip(&cap_edge_dist))
            {
                let relief = if rd < CAP_SEAM_RIM_DIST {
                    0.0
                } else {
                    let bevel_t = smoothstep_f32(0.0, 0.006, d_edge);
                    let interior_t = smoothstep_f32(0.003, 0.018, d_edge);
                    CAP_DOME_M * bevel_t
                        + CAP_RELIEF_M * interior_t * cap_organic_relief(p2, args.cut_seed)
                };
                let lift = lift_at(p2, rd, &rim, &rim_edges);
                posed_cap_pos.push(to_world(p2) + args.plane.normal * lift + normal * relief);
            }

            // Recompute smooth area-weighted vertex normals across the rounded lip & relief.
            let mut smooth_norms = vec![Vec3::ZERO; posed_cap_pos.len()];
            for &[a, b, c] in &cap_tris {
                let (i0, i1, i2) = if flip {
                    (a as usize, c as usize, b as usize)
                } else {
                    (a as usize, b as usize, c as usize)
                };
                let e1 = posed_cap_pos[i1] - posed_cap_pos[i0];
                let e2 = posed_cap_pos[i2] - posed_cap_pos[i0];
                let mut fn_area = e1.cross(e2);
                if fn_area.dot(normal) < 0.0 {
                    fn_area = -fn_area;
                }
                smooth_norms[i0] += fn_area;
                smooth_norms[i1] += fn_area;
                smooth_norms[i2] += fn_area;
            }
            for sn in &mut smooth_norms {
                *sn = if sn.length_squared() > 1.0e-12 {
                    sn.normalize()
                } else {
                    normal
                };
            }

            let inv_rigid_mat = inv_skin_matrices.first().copied().unwrap_or(Mat4::IDENTITY);
            let rigid_rot_t = Mat3::from_mat4(rigid_mat).transpose();
            let base = cap.positions.len() as u32;
            for (vi, (&p2, &rd)) in cap_pts_2d.iter().zip(&cap_rim_dist).enumerate() {
                let pw = posed_cap_pos[vi];
                let vn = smooth_norms[vi];
                let signed_z_m = (pw - args.plane.point).dot(args.plane.normal);
                if skinned {
                    let (fj, fw) =
                        sample_cap_local_skin(p2, rd, &b_pts, &b_skins, &b_edges, eff_fallback);
                    let (rp, rn) = unskin_point_normal_cached(
                        args.skin_matrices,
                        inv_skin_matrices,
                        fj,
                        fw,
                        pw,
                        vn,
                    );
                    cap.positions.push(rp);
                    cap.normals.push(rn);
                    cap.uvs.push([p2.x, p2.y]);
                    cap.colors.push([rd, args.cut_seed, signed_z_m, 1.0]);
                    cap.joints.push(fj);
                    cap.weights.push(fw);
                } else {
                    let rp = inv_rigid_mat.transform_point3(pw).to_array();
                    let rn = (rigid_rot_t * vn).normalize_or_zero().to_array();
                    cap.positions.push(rp);
                    cap.normals.push(rn);
                    cap.uvs.push([p2.x, p2.y]);
                    cap.colors.push([rd, args.cut_seed, signed_z_m, 1.0]);
                }
            }
            for &[a, b, c] in &cap_tris {
                if flip {
                    cap.indices.extend([base + a, base + c, base + b]);
                } else {
                    cap.indices.extend([base + a, base + b, base + c]);
                }
            }
        };

        emit_cap(
            neg_cap,
            Side::Neg,
            args.plane.normal,
            neg_mover,
            neg_fallbacks,
            false,
        );
        emit_cap(
            pos_cap,
            Side::Pos,
            -args.plane.normal,
            pos_mover,
            pos_fallbacks,
            true,
        );
    }

    if total_area > 0.0 {
        let centroid = weighted_centroid / total_area;
        neg_cap.centroid = centroid;
        neg_cap.area = total_area;
        neg_cap.chord = best_chord;
        pos_cap.centroid = centroid;
        pos_cap.area = total_area;
        pos_cap.chord = best_chord;
    }
}

/// What moves a closed end: a loose piece of the body, and its arm or leg.
type Mover = (u8, Group);

/// A closed end of the clothes in a cut through the whole body.
struct PieceEnd {
    /// The line around it, to the left.
    line: Vec<usize>,
    /// What moves it on the `-` and on the `+` side. None on a side without it.
    movers: [Option<Mover>; 2],
}

/// How wide a torn sheet may be that a straight line closes.
const TORN_WIDE_M: f32 = 0.42;

/// The straight lines that close the clothes where they tear between two loose
/// pieces. `torn` has the points at the tears, and what is on the other side of
/// each.
fn across_tears(mut torn: Vec<(Mover, usize)>, points: &[Vec2]) -> Vec<[usize; 2]> {
    torn.sort_unstable_by_key(|((island, limb), point)| (*island, *limb as u8, *point));
    torn.dedup();
    let mut lines = Vec::new();
    for tear in torn.chunk_by(|a, b| a.0 == b.0) {
        // One after the other, from one end of the tear.
        let away = |from: usize, to: usize| points[from].distance_squared(points[to]);
        let mut line: Vec<usize> = tear.iter().map(|(_, point)| *point).collect();
        let start = line[0];
        let Some(end) =
            (line.iter().copied()).max_by(|a, b| away(start, *a).total_cmp(&away(start, *b)))
        else {
            continue;
        };
        line.sort_by(|a, b| away(end, *a).total_cmp(&away(end, *b)));
        lines.extend(
            (line.windows(2).map(|pair| [pair[0], pair[1]]))
                .filter(|[a, b]| away(*a, *b) < TORN_WIDE_M * TORN_WIDE_M),
        );
    }
    lines
}

/// The closed ends of the clothes in a cut through the whole body.
///
/// A sleeve can hang in front of the trunk and belong to another loose piece.
/// Then no line divides what both enclose together, so each piece gets the ends
/// of its own clothes and its own skin. They may overlap.
///
/// `verts` has the point of each vertex of the edge, and `movers` what it moves
/// with on each side. The edges of the clothes come first, then those of the
/// skin.
fn piece_ends(
    points: &mut Points,
    verts: &[usize],
    (cloth, skin): (&[CutSeg], &[CutSeg]),
    movers: &[Vec<Mover>; 2],
) -> Vec<PieceEnd> {
    let welded = |seg: &CutSeg| [verts[seg.a], verts[seg.b]];
    let skin_edges: Vec<[usize; 2]> = skin.iter().map(welded).collect();
    // The head has a mesh of its own, so the edge of the skin is open at the neck,
    // and a straight line closes it.
    let skin_lines = joined_loops(&skin_edges, &points.at);
    let mut on_line = vec![false; points.at.len()];
    for &point in skin_lines.iter().flatten() {
        on_line[point] = true;
    }
    // Both sides have the same ends when the same vertices belong together.
    let mut pairs: Vec<(Mover, Mover)> = Vec::new();
    for pair in movers[0].iter().copied().zip(movers[1].iter().copied()) {
        if !pairs.contains(&pair) {
            pairs.push(pair);
        }
    }
    let is_shared = (pairs.iter().enumerate())
        .all(|(at, a)| pairs[at + 1..].iter().all(|b| a.0 != b.0 && a.1 != b.1));
    let mut ends = Vec::new();
    for side in 0..if is_shared { 1 } else { 2 } {
        let own = &movers[side];
        let mut all: Vec<Mover> = own.clone();
        all.sort_unstable_by_key(|(island, limb)| (*island, *limb as u8));
        all.dedup();
        // The parts of the skin, and what each of them moves with.
        let mut with: Vec<With> = vec![([0; 2], Group::Core); points.at.len()];
        for vert in skin.iter().flat_map(|seg| [seg.a, seg.b]) {
            let (island, limb) = own[vert];
            with[verts[vert]] = ([island, 0], limb);
        }
        let mut parts: Vec<(Mover, Vec<usize>)> = Vec::new();
        for line in &skin_lines {
            for part in cut_apart(line.clone(), &with, &points.at) {
                let most = (all.iter().copied()).max_by_key(|&(island, limb)| {
                    let is_own = |point: &&usize| with[**point] == ([island, 0], limb);
                    part.iter().filter(is_own).count()
                });
                parts.extend(most.map(|mover| (mover, part)));
            }
        }
        for mover in all {
            let edges: Vec<[usize; 2]> = (cloth.iter())
                .filter(|seg| own[seg.a] == mover || own[seg.b] == mover)
                .map(welded)
                .collect();
            if edges.is_empty() {
                continue;
            }
            let mut inside: Vec<[usize; 2]> = (skin.iter())
                .filter(|seg| own[seg.a] == mover && own[seg.b] == mover)
                .map(welded)
                .filter(|edge| edge.iter().all(|&point| !on_line[point]))
                .collect();
            for (_, part) in parts.iter().filter(|part| part.0 == mover) {
                let next = part.iter().cycle().skip(1);
                inside.extend(part.iter().zip(next).map(|(&a, &b)| [a, b]));
            }
            // Both pieces of a torn sheet close it with the same line.
            let torn: Vec<(Mover, usize)> = (cloth.iter())
                .flat_map(|seg| [(seg.a, seg.b), (seg.b, seg.a)])
                .filter(|&(from, to)| own[from] == mover && own[to] != mover)
                .map(|(_, to)| (own[to], verts[to]))
                .collect();
            inside.extend(across_tears(torn, &points.at));
            let movers = if is_shared {
                let pair = pairs.iter().find(|pair| pair.0 == mover);
                [Some(mover), pair.map(|pair| pair.1)]
            } else {
                [0, 1].map(|at| (at == side).then_some(mover))
            };
            let lines = points.enclosed(&edges, &inside).into_iter();
            ends.extend(lines.map(|line| PieceEnd { line, movers }));
        }
    }
    ends
}

/// How much of a sheet of cloth has to belong to a second loose piece of the body
/// before the sheet tears, in square metres.
const TEAR_M2: f32 = 0.001;

/// What a point of the edge of a cut moves with: its loose piece on each side of
/// the cut, and its arm or leg.
type With = ([u8; 2], Group);

/// How much of an outline has to move with something else before the closed end
/// is cut there, in metres. A buckle or a strap stays with what is around it.
const RUN_M: f32 = 0.04;

/// Cuts the area inside of `outline` with straight lines, so that each part of
/// it moves with one thing.
///
/// A hand that hangs beside the thigh reaches into it, and both then have one
/// outline. The lower half of an arm hangs on a half of the trunk by the shoulder
/// alone. One closed end for both would stretch between them when they fall
/// apart. The line goes from where the outline changes over to the one thing to
/// where it changes back.
fn cut_apart(outline: Vec<usize>, with: &[With], pts: &[Vec2]) -> Vec<Vec<usize>> {
    let count = outline.len();
    let of = |at: usize| with[outline[at % count]];
    let Some(first) = (0..count).find(|&at| of(at) != of(at + count - 1)) else {
        return vec![outline];
    };
    // The runs of points that move with the same thing: where each of them
    // begins, and with what.
    let mut runs: Vec<(usize, With)> = Vec::new();
    for at in first..first + count {
        if runs.last().is_none_or(|(_, last)| *last != of(at)) {
            runs.push((at, of(at)));
        }
    }
    let long = |from: usize, to: usize| -> f32 {
        (from..to)
            .map(|at| pts[outline[at % count]].distance(pts[outline[(at + 1) % count]]))
            .sum()
    };
    // The shortest run goes to the longer one of its neighbours until all of them
    // are long enough.
    loop {
        if runs.len() < 2 {
            return vec![outline];
        }
        let end = |run: usize| match runs.get(run + 1) {
            Some(next) => next.0,
            None => runs[0].0 + count,
        };
        let size: Vec<f32> = (0..runs.len())
            .map(|run| long(runs[run].0, end(run)))
            .collect();
        let Some(least) = (0..runs.len())
            .filter(|&run| size[run] < RUN_M)
            .min_by(|&a, &b| size[a].total_cmp(&size[b]))
        else {
            break;
        };
        let (before, after) = (
            (least + runs.len() - 1) % runs.len(),
            (least + 1) % runs.len(),
        );
        let to = if size[before] > size[after] {
            before
        } else {
            after
        };
        runs[least].1 = runs[to].1;
        // Runs of the same thing that now meet become one.
        if runs.iter().all(|run| run.1 == runs[0].1) {
            return vec![outline];
        }
        while runs[0].1 == runs[runs.len() - 1].1 {
            runs.remove(0);
        }
        runs.dedup_by(|next, run| next.1 == run.1);
    }
    let ends: Vec<[usize; 2]> = (0..runs.len())
        .map(|run| match runs.get(run + 1) {
            Some(next) => [runs[run].0, next.0],
            None => [runs[run].0, runs[0].0 + count],
        })
        .collect();
    let shape: Vec<Vec2> = outline.iter().map(|&point| pts[point]).collect();
    let is_inside = |[from, to]: [usize; 2]| {
        let (from, to) = (from % count, to % count);
        let (a, b) = (shape[from], shape[to]);
        point_in_pts_2d((a + b) / 2.0, &shape)
            && (0..count).all(|at| {
                let next = (at + 1) % count;
                [at, next].iter().any(|end| [from, to].contains(end))
                    || !segments_intersect_proper(a, b, shape[at], shape[next])
            })
    };
    let far = |[from, to]: [usize; 2]| shape[from % count].distance(shape[to % count]);
    // Two outlines cross in a notch, and only a line from notch to notch lies
    // inside. The notch can be a point or two beside the end of the run.
    let near = |at: usize| at + count - 2..=at + count + 1;
    let lines = (ends.into_iter())
        .flat_map(|[from, to]| near(from).flat_map(move |from| near(to).map(move |to| [from, to])));
    let Some([from, to]) = lines
        .filter(|&[from, to]| to >= from + 2 && to + 2 <= from + count)
        .filter(|&line| is_inside(line))
        .min_by(|&a, &b| far(a).total_cmp(&far(b)))
    else {
        return vec![outline];
    };
    let part = |from: usize, to: usize| -> Vec<usize> {
        (from..=to).map(|at| outline[at % count]).collect()
    };
    let mut parts = vec![part(from, to)];
    parts.extend(cut_apart(part(to, from + count), with, pts));
    parts
}

/// The closed lines that the directed `edges` between `welded_2d` form, with
/// small gaps bridged.
fn joined_loops(edges: &[[usize; 2]], welded_2d: &[Vec2]) -> Vec<Vec<usize>> {
    // Deduplicate / cancel opposite double-sided segments.
    let mut edge_counts: HashMap<(usize, usize), i32> = HashMap::default();
    for &[a, b] in edges {
        if a == b {
            continue;
        }
        if let Some(rev) = edge_counts.get_mut(&(b, a))
            && *rev > 0
        {
            *rev -= 1;
            continue;
        }
        *edge_counts.entry((a, b)).or_insert(0) += 1;
    }

    let mut adj: HashMap<usize, Vec<usize>> = HashMap::default();
    let mut total_edges = 0usize;
    for (&(a, b), &count) in &edge_counts {
        for _ in 0..count {
            adj.entry(a).or_default().push(b);
            total_edges += 1;
        }
    }
    if total_edges < 3 {
        return Vec::new();
    }

    // Walk directed half-edges into closed loops and open chains (non-manifold safe).
    let mut closed_loops: Vec<Vec<usize>> = Vec::new();
    let mut open_chains: Vec<Vec<usize>> = Vec::new();

    let take_next =
        |adj: &mut HashMap<usize, Vec<usize>>, at: usize, prev: Option<usize>| -> Option<usize> {
            let outs = adj.get_mut(&at)?;
            if outs.is_empty() {
                adj.remove(&at);
                return None;
            }
            let pick_idx = match prev {
                None => outs.len() - 1,
                Some(_) if outs.len() == 1 => 0,
                Some(prev_wi) => {
                    let p_prev = welded_2d[prev_wi];
                    let p_at = welded_2d[at];
                    let incoming = (p_at - p_prev).normalize_or_zero();
                    // Pick outgoing edge with tightest right-most turn for consistent CCW outer tracing.
                    let mut best_i = 0;
                    let mut best_angle = f32::MAX;
                    for (i, &cand) in outs.iter().enumerate() {
                        let dir = (welded_2d[cand] - p_at).normalize_or_zero();
                        let cross = incoming.x * dir.y - incoming.y * dir.x;
                        let dot = incoming.dot(dir);
                        let mut angle = cross.atan2(dot); // (-pi, pi]
                        if angle <= -std::f32::consts::PI + 1.0e-5 {
                            angle = std::f32::consts::PI;
                        }
                        if angle < best_angle {
                            best_angle = angle;
                            best_i = i;
                        }
                    }
                    best_i
                }
            };
            let to = outs.swap_remove(pick_idx);
            if outs.is_empty() {
                adj.remove(&at);
            }
            Some(to)
        };

    let max_steps = total_edges + 4;
    let mut steps = 0usize;
    while let Some(&start) = adj.keys().next() {
        if steps > max_steps {
            break;
        }
        let mut chain = vec![start];
        while let Some(to) = {
            let cur = *chain.last().unwrap();
            let prev = (chain.len() >= 2).then(|| chain[chain.len() - 2]);
            take_next(&mut adj, cur, prev)
        } {
            steps += 1;
            if steps > max_steps {
                break;
            }
            if let Some(back) = chain.iter().position(|&v| v == to) {
                let closed = chain.split_off(back);
                if closed.len() >= 3 {
                    closed_loops.push(closed);
                }
                if chain.is_empty() {
                    break;
                }
                // The walk goes on from the point where that loop closed.
                chain.push(to);
            } else {
                chain.push(to);
            }
        }
        if chain.len() >= 2 {
            open_chains.push(chain);
        }
    }

    // Greedily stitch tiny modeling gaps (<= MAX_BRIDGE_GAP) in open chains.
    // Open chains wider than MAX_BRIDGE_GAP (single-sided cloth flaps) are dropped.
    let mut changed = true;
    while changed && !open_chains.is_empty() {
        changed = false;
        // First try self-closing any chain whose start and end are close.
        let mut i = 0;
        while i < open_chains.len() {
            let chain = &open_chains[i];
            let d = welded_2d[*chain.first().unwrap()].distance(welded_2d[*chain.last().unwrap()]);
            if chain.len() >= 3 && d <= MAX_BRIDGE_GAP {
                closed_loops.push(open_chains.swap_remove(i));
                changed = true;
            } else {
                i += 1;
            }
        }
        // Try connecting tail of chain A to head of chain B within MAX_BRIDGE_GAP.
        let mut best: Option<(usize, usize, f32)> = None;
        for a in 0..open_chains.len() {
            let tail = welded_2d[*open_chains[a].last().unwrap()];
            for b in 0..open_chains.len() {
                if a == b {
                    continue;
                }
                let head = welded_2d[*open_chains[b].first().unwrap()];
                let d = tail.distance(head);
                if d <= MAX_BRIDGE_GAP && best.is_none_or(|(_, _, bd)| d < bd) {
                    best = Some((a, b, d));
                }
            }
        }
        if let Some((a, b, _)) = best {
            let mut chain_b = open_chains.remove(b);
            let target_a = if b < a { a - 1 } else { a };
            open_chains[target_a].append(&mut chain_b);
            changed = true;
        }
    }

    // Bridge wider armor/droid shell seams (<= 8 cm) between open chains, then
    // close substantial solid U-shaped open chains (e.g. vertical overhead cleave
    // slicing down a robed torso or low-poly droid arm/pelvis plate) so solid
    // cross-sections always receive molten wound caps instead of hollow shells.
    const SHELL_BRIDGE_GAP: f32 = 0.085;
    let mut bridged = true;
    while bridged && open_chains.len() >= 2 {
        bridged = false;
        let mut best: Option<(usize, usize, f32)> = None;
        for a in 0..open_chains.len() {
            let tail = welded_2d[*open_chains[a].last().unwrap()];
            for b in 0..open_chains.len() {
                if a == b {
                    continue;
                }
                let head = welded_2d[*open_chains[b].first().unwrap()];
                let d = tail.distance(head);
                if d <= SHELL_BRIDGE_GAP && best.is_none_or(|(_, _, bd)| d < bd) {
                    best = Some((a, b, d));
                }
            }
        }
        if let Some((a, b, _)) = best {
            let mut chain_b = open_chains.remove(b);
            let target_a = if b < a { a - 1 } else { a };
            open_chains[target_a].append(&mut chain_b);
            bridged = true;
        }
    }
    for chain in open_chains {
        if chain.len() < 3 {
            continue;
        }
        let first = welded_2d[*chain.first().unwrap()];
        let last = welded_2d[*chain.last().unwrap()];
        let gap = first.distance(last);
        if gap > 0.42 {
            continue;
        }
        let area = signed_area_2d(&chain, welded_2d).abs();
        if area < 4.0e-4 {
            continue;
        }
        closed_loops.push(chain);
    }
    closed_loops
}

/// How near a point lies to a line that counts as going through it.
const TOUCH_M: f32 = 1.0e-6;

/// How far apart two ends of an outline may be that rounding tore apart.
const TORN_M: f32 = 1.0e-3;

/// A point where two outlines cross, and the number of a point near it.
type Crossing = (Vec2, usize);

/// The outlines of the area that `loops` enclose together, with the points
/// where they cross. The numbers of these points follow those of `pts`. An
/// area counts when more of the loops run around it to the left than to the
/// right. None when no loop crosses itself or another one.
fn common_outlines(loops: &[Vec<usize>], pts: &[Vec2]) -> Option<(Vec<Vec<usize>>, Vec<Crossing>)> {
    let lines: Vec<[usize; 2]> = (loops.iter())
        .flat_map(|lp| (0..lp.len()).map(|i| [lp[i], lp[(i + 1) % lp.len()]]))
        .filter(|[from, to]| from != to)
        .collect();
    let mut crossings: Vec<Crossing> = Vec::new();
    // The points on each line, by how far along it they lie.
    let mut on: Vec<Vec<(f32, usize)>> = vec![Vec::new(); lines.len()];
    for (i, &[a, b]) in lines.iter().enumerate() {
        let (at, along) = (pts[a], pts[b] - pts[a]);
        for (j, &[c, d]) in lines.iter().enumerate().skip(i + 1) {
            // How far the ends of each line lie to the left of the other one.
            let side = |from: usize, to: usize, of: usize| {
                let [from, to, of] = [from, to, of].map(|at| pts[at].as_dvec2());
                (to - from).perp_dot(of - from)
            };
            let (c_side, d_side) = (side(a, b, c), side(a, b, d));
            let (a_side, b_side) = (side(c, d, a), side(c, d, b));
            if c_side * d_side >= 0.0 || a_side * b_side >= 0.0 {
                continue;
            }
            let share = (a_side / (a_side - b_side)) as f32;
            let share_there = (c_side / (c_side - d_side)) as f32;
            let point = at + along * share;
            // Lines that lie on each other cross a third one at one place.
            let is_there = |at: Vec2| at.distance(point) < TOUCH_M;
            let known = [a, b, c, d].into_iter().find(|&end| is_there(pts[end]));
            let known = known.or_else(|| {
                let number = crossings.iter().position(|&(at, _)| is_there(at))?;
                Some(pts.len() + number)
            });
            let number = known.unwrap_or_else(|| {
                crossings.push((point, if share < 0.5 { a } else { b }));
                pts.len() + crossings.len() - 1
            });
            on[i].push((share, number));
            on[j].push((share_there, number));
        }
    }
    if crossings.is_empty() {
        return None;
    }
    let place = |point: usize| match pts.get(point) {
        Some(&at) => at,
        None => crossings[point - pts.len()].0,
    };
    // A point that only touches a line splits it too.
    let mut corners: Vec<usize> = loops.iter().flatten().copied().collect();
    corners.sort_unstable();
    corners.dedup();
    for (&[a, b], on) in lines.iter().zip(&mut on) {
        let (at, along) = (pts[a], pts[b] - pts[a]);
        let long = along.length();
        if long < TOUCH_M {
            continue;
        }
        for &corner in corners.iter().filter(|&&corner| corner != a && corner != b) {
            let from = pts[corner] - at;
            let share = from.dot(along) / (long * long);
            let is_beside = share * long > TOUCH_M && (1.0 - share) * long > TOUCH_M;
            if is_beside && (from.perp_dot(along) / long).abs() < TOUCH_M {
                on.push((share, corner));
            }
        }
    }
    // Between two such points the area on each side of a line is the same all
    // along. `net` has how many lines run from the first point to the second
    // one, less those that run back.
    let mut net: HashMap<(usize, usize), i32> = HashMap::default();
    for (&[a, b], on) in lines.iter().zip(&mut on) {
        on.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut from = a;
        for to in on.iter().map(|&(_, point)| point).chain([b]) {
            if from != to {
                let (key, way) = if from < to {
                    ((from, to), 1)
                } else {
                    ((to, from), -1)
                };
                *net.entry(key).or_insert(0) += way;
            }
            from = to;
        }
    }
    let mut pieces: Vec<([usize; 2], i32)> = (net.into_iter())
        .filter(|&(_, count)| count != 0)
        .map(|((from, to), count)| ([from, to], count))
        .collect();
    pieces.sort_unstable();
    // How often the loops run around the area on the left of each piece. A
    // straight line from the middle of the piece outward crosses all lines
    // that count.
    let around: Vec<i32> = (pieces.iter().enumerate())
        .map(|(own, &([a, b], _))| {
            let (from, to) = (place(a), place(b));
            let flat = (to.x - from.x).abs() > (to.y - from.y).abs();
            // The line goes to the side with the smaller x, or for a flat
            // piece to the side with the smaller y.
            let turned = |at: Vec2| if flat { Vec2::new(at.y, -at.x) } else { at };
            let (from, to) = (turned(from), turned(to));
            let middle = (from + to) * 0.5;
            let beyond: i32 = (pieces.iter().enumerate())
                .filter(|&(other, _)| other != own)
                .map(|(_, &([c, d], count))| {
                    let (c, d) = (turned(place(c)), turned(place(d)));
                    if (c.y > middle.y) == (d.y > middle.y) {
                        return 0;
                    }
                    let x = c.x + (d.x - c.x) * (middle.y - c.y) / (d.y - c.y);
                    match (x < middle.x, d.y > c.y) {
                        (false, _) => 0,
                        (true, true) => -count,
                        (true, false) => count,
                    }
                })
                .sum();
            // `beyond` is the area on the side of the smaller x. That side is
            // on the left of a piece that runs up.
            match to.y > from.y {
                true => beyond,
                false => beyond + pieces[own].1,
            }
        })
        .collect();
    let mut next: HashMap<usize, Vec<usize>> = HashMap::default();
    let mut starts: Vec<usize> = Vec::new();
    for (&([a, b], count), left) in pieces.iter().zip(around) {
        let (from, to) = match (left > 0, left - count > 0) {
            (true, false) => (a, b),
            (false, true) => (b, a),
            _ => continue,
        };
        next.entry(from).or_default().push(to);
        starts.push(from);
    }
    let mut outlines = Vec::new();
    for &start in &starts {
        let mut walk = vec![start];
        loop {
            // The sharpest turn to the left keeps areas apart that only touch.
            let own = walk[walk.len() - 1];
            let at = place(own);
            let came = (walk.len() > 1).then(|| at - place(walk[walk.len() - 2]));
            let turn = |to: usize| came.map_or(0.0, |came| came.angle_to(place(to) - at));
            let ways = next.entry(own).or_default();
            let way = (0..ways.len()).max_by(|&a, &b| turn(ways[a]).total_cmp(&turn(ways[b])));
            let to = match way {
                Some(way) => ways.swap_remove(way),
                None if walk.len() < 2 => break,
                // Rounding tore the outline here. It goes on at the nearest
                // point that is left, or at a point of its own.
                None => {
                    let far = |&point: &usize| place(point).distance(at);
                    let left =
                        |point: &&usize| next.get(*point).is_some_and(|ways| !ways.is_empty());
                    let other = starts.iter().filter(left).copied();
                    let nearest = (other.chain(walk[..walk.len() - 1].iter().copied()))
                        .min_by(|a, b| far(a).total_cmp(&far(b)));
                    match nearest.filter(|point| far(point) < TORN_M) {
                        Some(point) => point,
                        None => break,
                    }
                }
            };
            if let Some(back) = walk.iter().position(|&point| point == to) {
                let closed = walk.split_off(back);
                if closed.len() >= 3 {
                    outlines.push(closed);
                }
                if walk.is_empty() {
                    break;
                }
            }
            walk.push(to);
        }
    }
    Some((outlines, crossings))
}

/// Normalizes a list of `(joint, weight)` pairs down to the top-4 weights.
/// With no weight left, it binds wholly to `fallback`, or keeps no weight when
/// there is none.
fn top4_normalized(acc: &mut [(u16, f32)], fallback: Option<u16>) -> ([u16; 4], [f32; 4]) {
    acc.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut j = [0u16; 4];
    let mut w = [0.0f32; 4];
    let mut sum = 0.0f32;
    for (k, &(slot, weight)) in acc.iter().take(4).enumerate() {
        j[k] = slot;
        w[k] = weight;
        sum += weight;
    }
    if sum > 1.0e-5 {
        let inv = 1.0 / sum;
        for wk in &mut w {
            *wk *= inv;
        }
        (j, w)
    } else {
        bound_to(fallback)
    }
}

/// A skin bound wholly to `slot`, or one with no weight when there is no slot.
fn bound_to(slot: Option<u16>) -> ([u16; 4], [f32; 4]) {
    match slot {
        Some(s) => ([s, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
        None => ([0; 4], [0.0; 4]),
    }
}

/// Samples exact local skin weights for a 2D wound-cap vertex:
/// - Boundary vertices take their exact 1:1 welded rim vertex's skin weights.
/// - Subdivided boundary-edge midpoints linearly interpolate along their edge.
/// - Interior vertices blend smoothly via inverse-distance-squared weighting
///   from their 3 nearest boundary vertices (all already filtered to this side & island).
fn sample_cap_local_skin(
    p2: Vec2,
    rd: f32,
    b_pts: &[Vec2],
    b_skins: &[([u16; 4], [f32; 4])],
    b_edges: &[(usize, usize)],
    fallback: Option<u16>,
) -> ([u16; 4], [f32; 4]) {
    if b_pts.is_empty() {
        return bound_to(fallback);
    }
    let mut nearest = [(f32::MAX, 0usize); 3];
    for (i, &bp) in b_pts.iter().enumerate() {
        let d2 = p2.distance_squared(bp);
        if d2 < nearest[0].0 {
            nearest[2] = nearest[1];
            nearest[1] = nearest[0];
            nearest[0] = (d2, i);
        } else if d2 < nearest[1].0 {
            nearest[2] = nearest[1];
            nearest[1] = (d2, i);
        } else if d2 < nearest[2].0 {
            nearest[2] = (d2, i);
        }
    }
    // Exact boundary vertex match (within 0.1 mm): 1:1 lock with body cut rim!
    if nearest[0].0 <= 1.0e-8 {
        return b_skins[nearest[0].1];
    }
    // Subdivided boundary midpoint (`rd == 0`): interpolate along closest boundary edge.
    if rd <= 1.0e-4 && !b_edges.is_empty() {
        let mut best_d2 = f32::MAX;
        let mut best_edge = (0usize, 0usize, 0.5f32);
        for &(a, b) in b_edges {
            let pa = b_pts[a];
            let pb = b_pts[b];
            let ab = pb - pa;
            let len2 = ab.length_squared();
            let t = if len2 > 1.0e-10 {
                ((p2 - pa).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let q = pa + ab * t;
            let d2 = p2.distance_squared(q);
            if d2 < best_d2 {
                best_d2 = d2;
                best_edge = (a, b, t);
            }
        }
        let (a, b, t) = best_edge;
        return merge_interp_skin(b_skins[a].0, b_skins[a].1, b_skins[b].0, b_skins[b].1, t);
    }
    // Interior cap vertex: inverse-distance-squared blend of up to 3 nearest boundary vertices
    // (stack-allocated accumulator — zero heap allocations per vertex).
    let mut acc = [(0u16, 0.0f32); 12];
    let mut acc_len = 0usize;
    for &(d2, idx) in &nearest {
        if d2 == f32::MAX {
            continue;
        }
        let inv_w = 1.0 / (d2 + 1.0e-4);
        let (js, ws) = b_skins[idx];
        for k in 0..4 {
            if ws[k] > 0.0 {
                let contrib = ws[k] * inv_w;
                if let Some(entry) = acc[..acc_len].iter_mut().find(|e| e.0 == js[k]) {
                    entry.1 += contrib;
                } else if acc_len < acc.len() {
                    acc[acc_len] = (js[k], contrib);
                    acc_len += 1;
                }
            }
        }
    }
    top4_normalized(&mut acc[..acc_len], fallback)
}

/// A rim point that is nearer to the plane than this lies on it, in metres.
const FLAT_M: f32 = 1.0e-4;

/// How far the cap lies past the plane at `p2`, where the points `rim` of its
/// contour lie as far past it as their second number says. `edges` joins them.
/// A point of the contour takes the value of its edge. A point inside takes a
/// mean of the whole contour, in which near points count most.
fn lift_at(p2: Vec2, rim_dist: f32, rim: &[(Vec2, f32)], edges: &[(usize, usize)]) -> f32 {
    if rim.is_empty() {
        return 0.0;
    }
    if rim_dist <= 1.0e-4 {
        let nearest = (edges.iter())
            .map(|&(a, b)| {
                let ((pa, la), (pb, lb)) = (rim[a], rim[b]);
                let along = pb - pa;
                let t =
                    ((p2 - pa).dot(along) / along.length_squared().max(1.0e-10)).clamp(0.0, 1.0);
                (p2.distance_squared(pa + along * t), la + (lb - la) * t)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        return nearest.map_or(0.0, |(_, lift)| lift);
    }
    let (sum, total) = (rim.iter()).fold((0.0, 0.0), |(sum, total), (at, lift)| {
        let weight = 1.0 / (p2.distance_squared(*at) + 1.0e-6);
        (sum + lift * weight, total + weight)
    });
    sum / total
}

/// Removes consecutive duplicate or nearly collinear vertices from a loop.
/// A vertex that `lifts` puts off the line between its neighbours stays.
fn simplify_collinear(lp: &mut Vec<usize>, pts: &[Vec2], lifts: &[f32]) {
    let mut i = 0;
    while lp.len() >= 3 && i < lp.len() {
        let corners = [
            lp[(i + lp.len() - 1) % lp.len()],
            lp[i],
            lp[(i + 1) % lp.len()],
        ];
        let [prev, cur, next] = corners.map(|at| pts[at]);
        let e1 = cur - prev;
        let e2 = next - cur;
        let l1 = e1.length();
        let l2 = e2.length();
        let off_line = !lifts.is_empty() && {
            let [before, own, after] = corners.map(|at| lifts[at]);
            let between = before + (after - before) * l1 / (l1 + l2).max(1.0e-9);
            (own - between).abs() > FLAT_M
        };
        let same = l1 < 1.0e-5 || l2 < 1.0e-5;
        if same || (!off_line && (e1.x * e2.y - e1.y * e2.x).abs() < 1.0e-5 * l1 * l2) {
            lp.remove(i);
        } else {
            i += 1;
        }
    }
}

fn signed_area_2d(lp: &[usize], pts: &[Vec2]) -> f32 {
    let mut sum = 0.0f32;
    for i in 0..lp.len() {
        let a = pts[lp[i]];
        let b = pts[lp[(i + 1) % lp.len()]];
        sum += a.x * b.y - b.x * a.y;
    }
    sum * 0.5
}

fn signed_area_pts(pts: &[Vec2]) -> f32 {
    let mut sum = 0.0f32;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += a.x * b.y - b.x * a.y;
    }
    sum * 0.5
}

fn point_in_poly_2d(p: Vec2, lp: &[usize], pts: &[Vec2]) -> bool {
    let mut inside = false;
    let n = lp.len();
    for i in 0..n {
        let a = pts[lp[i]];
        let b = pts[lp[(i + 1) % n]];
        if (a.y > p.y) != (b.y > p.y) {
            let x_cross = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x_cross {
                inside = !inside;
            }
        }
    }
    inside
}

fn point_in_pts_2d(p: Vec2, pts: &[Vec2]) -> bool {
    let mut inside = false;
    let n = pts.len();
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        if (a.y > p.y) != (b.y > p.y) {
            let x_cross = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x_cross {
                inside = !inside;
            }
        }
    }
    inside
}

#[inline]
fn segments_intersect_proper(a1: Vec2, a2: Vec2, b1: Vec2, b2: Vec2) -> bool {
    // Fast AABB reject eliminates ~95% of non-intersecting segment pairs before cross products.
    if a1.x.max(a2.x) < b1.x.min(b2.x)
        || b1.x.max(b2.x) < a1.x.min(a2.x)
        || a1.y.max(a2.y) < b1.y.min(b2.y)
        || b1.y.max(b2.y) < a1.y.min(a2.y)
    {
        return false;
    }
    let cross = |o: Vec2, u: Vec2, v: Vec2| (u.x - o.x) * (v.y - o.y) - (u.y - o.y) * (v.x - o.x);
    let d1 = cross(a1, a2, b1);
    let d2 = cross(a1, a2, b2);
    if !((d1 > 1.0e-7 && d2 < -1.0e-7) || (d1 < -1.0e-7 && d2 > 1.0e-7)) {
        return false;
    }
    let d3 = cross(b1, b2, a1);
    let d4 = cross(b1, b2, a2);
    (d3 > 1.0e-7 && d4 < -1.0e-7) || (d3 < -1.0e-7 && d4 > 1.0e-7)
}

fn poly_is_valid_inset(inner: &[Vec2], outer: &[Vec2]) -> bool {
    let n = inner.len();
    if n < 3 || signed_area_pts(inner) <= 1.0e-6 {
        return false;
    }
    // Every inner vertex must lie inside outer.
    for &p in inner {
        if !point_in_pts_2d(p, outer) {
            return false;
        }
    }
    // No inner edge may self-intersect or cross outer.
    for i in 0..n {
        let a1 = inner[i];
        let a2 = inner[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if segments_intersect_proper(a1, a2, inner[j], inner[(j + 1) % n]) {
                return false;
            }
        }
        for j in 0..outer.len() {
            if segments_intersect_proper(a1, a2, outer[j], outer[(j + 1) % outer.len()]) {
                return false;
            }
        }
    }
    true
}

/// Computes a clean mitered inward inset polygon for CCW `outer` by distance `d`.
fn compute_inset(outer: &[Vec2], d: f32) -> Vec<Vec2> {
    let n = outer.len();
    let mut inner = Vec::with_capacity(n);
    for i in 0..n {
        let prev = outer[(i + n - 1) % n];
        let cur = outer[i];
        let next = outer[(i + 1) % n];
        let e1 = (cur - prev).normalize_or_zero();
        let e2 = (next - cur).normalize_or_zero();
        // Left-hand inward normals for CCW polygon.
        let n1 = Vec2::new(-e1.y, e1.x);
        let n2 = Vec2::new(-e2.y, e2.x);
        let bis = n1 + n2;
        let len2 = bis.length_squared();
        let offset = if len2 > 1.0e-4 {
            let dir = bis / len2.sqrt();
            let cos_half = dir.dot(n1).max(0.45);
            dir * (d / cos_half).min(d * 1.6)
        } else {
            n1 * d
        };
        inner.push(cur + offset);
    }
    inner
}

/// Conformal 1-to-4 midpoint edge subdivision on ear-clipped cap triangles.
/// Keeps `rim = 0.0` strictly on true boundary edges (`boundary_polys`) while
/// assigning every interior edge midpoint its true normalized distance to the
/// nearest boundary edge — completely eliminating glowing interior chords/spokes!
fn subdivide_interior_rim(
    init_pts: &[Vec2],
    base_tris: &[[u32; 3]],
    boundary_polys: &[&[Vec2]],
    eff_rim: f32,
) -> (Vec<Vec2>, Vec<f32>, Vec<[u32; 3]>) {
    let mut pts = init_pts.to_vec();
    let mut rim = vec![0.0f32; pts.len()];

    let edge_key = |a: u32, b: u32| -> (u32, u32) { if a < b { (a, b) } else { (b, a) } };
    let dist_to_boundaries = |p: Vec2| -> f32 {
        boundary_polys
            .iter()
            .map(|poly| min_dist_to_poly_edges(p, poly))
            .fold(f32::MAX, f32::min)
    };
    let is_on_boundary = |a: Vec2, b: Vec2| -> bool {
        let mid = (a + b) * 0.5;
        dist_to_boundaries(mid) <= 2.5e-4
    };

    let mut base_counts: HashMap<(u32, u32), usize> = HashMap::default();
    for &[a, b, c] in base_tris {
        for (u, v) in [(a, b), (b, c), (c, a)] {
            *base_counts.entry(edge_key(u, v)).or_insert(0) += 1;
        }
    }
    let mut boundary_edges: HashSet<(u32, u32)> = HashSet::new();
    for (&k, &count) in &base_counts {
        if count == 1 && is_on_boundary(pts[k.0 as usize], pts[k.1 as usize]) {
            boundary_edges.insert(k);
        }
    }

    let passes = if base_tris.len() <= 64 { 2 } else { 1 };
    let mut cur_tris = base_tris.to_vec();
    for _ in 0..passes {
        let mut mid_cache: HashMap<(u32, u32), u32> = HashMap::default();
        let mut next_boundary: HashSet<(u32, u32)> = HashSet::new();
        let mut next_tris = Vec::with_capacity(cur_tris.len() * 4);
        let mut get_mid = |pts: &mut Vec<Vec2>, rim: &mut Vec<f32>, u: u32, v: u32| -> u32 {
            let key = edge_key(u, v);
            if let Some(&m) = mid_cache.get(&key) {
                return m;
            }
            let p = (pts[u as usize] + pts[v as usize]) * 0.5;
            let on_b = boundary_edges.contains(&key);
            let r = if on_b {
                0.0
            } else {
                (dist_to_boundaries(p) / eff_rim).clamp(0.05, 1.0)
            };
            let idx = pts.len() as u32;
            pts.push(p);
            rim.push(r);
            mid_cache.insert(key, idx);
            if on_b {
                next_boundary.insert(edge_key(u, idx));
                next_boundary.insert(edge_key(idx, v));
            }
            idx
        };
        for &[a, b, c] in &cur_tris {
            let mab = get_mid(&mut pts, &mut rim, a, b);
            let mbc = get_mid(&mut pts, &mut rim, b, c);
            let mca = get_mid(&mut pts, &mut rim, c, a);
            let b_ab = boundary_edges.contains(&edge_key(a, b));
            let b_bc = boundary_edges.contains(&edge_key(b, c));
            let b_ca = boundary_edges.contains(&edge_key(c, a));
            if (b_ab && b_ca) || (b_ab && b_bc) || (b_bc && b_ca) {
                // Avoid creating a shared interior chord between two boundary midpoints
                // (`rim = 0`) by routing the inner fan through the triangle centroid.
                let ctr = (pts[a as usize] + pts[b as usize] + pts[c as usize]) / 3.0;
                let c_idx = pts.len() as u32;
                pts.push(ctr);
                rim.push((dist_to_boundaries(ctr) / eff_rim).clamp(0.05, 1.0));
                next_tris.push([a, mab, c_idx]);
                next_tris.push([mab, b, c_idx]);
                next_tris.push([b, mbc, c_idx]);
                next_tris.push([mbc, c, c_idx]);
                next_tris.push([c, mca, c_idx]);
                next_tris.push([mca, a, c_idx]);
            } else {
                next_tris.push([a, mab, mca]);
                next_tris.push([mab, b, mbc]);
                next_tris.push([mbc, c, mca]);
                next_tris.push([mab, mbc, mca]);
            }
        }
        cur_tris = next_tris;
        boundary_edges = next_boundary;
    }

    let max_rim = rim.iter().copied().fold(0.0f32, f32::max);
    if max_rim > 1.0e-4 && max_rim < 1.0 {
        let scale = 1.0 / max_rim;
        for r in &mut rim {
            *r = (*r * scale).clamp(0.0, 1.0);
        }
    }

    (pts, rim, cur_tris)
}

#[inline]
fn smoothstep_f32(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1.0e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Deterministic low-frequency organic surface relief in `[-1, 1]` for subtle
/// ±1.4 mm molten slag undulation across the cap interior.
#[inline]
fn cap_organic_relief(p: Vec2, seed: f32) -> f32 {
    let phase = seed * std::f32::consts::TAU;
    let w1 = (p.x * 46.0 + p.y * 31.0 + phase).sin();
    let w2 = (p.x * -37.0 + p.y * 54.0 + phase * 1.73 + 1.1).cos();
    let w3 = ((p.x + p.y) * 78.0 - phase * 0.85).sin();
    (0.48 * w1 + 0.34 * w2 + 0.18 * w3).clamp(-1.0, 1.0)
}

/// Subdivides long outer boundary edges (`> max_len`) collinearly so the contour
/// stays strictly locked to the sliced exterior mesh while giving the bevel ring
/// ~6-8 mm angular resolution.
fn subdivide_boundary_edges(outer: &[Vec2], max_len: f32) -> Vec<Vec2> {
    let n = outer.len();
    let mut out = Vec::with_capacity(n + (n / 2));
    for i in 0..n {
        let a = outer[i];
        let b = outer[(i + 1) % n];
        out.push(a);
        let len2 = a.distance_squared(b);
        if len2 > max_len * max_len {
            let steps = (len2.sqrt() / max_len).ceil().clamp(2.0, 3.0) as usize;
            let inv = 1.0 / steps as f32;
            for s in 1..steps {
                out.push(a.lerp(b, s as f32 * inv));
            }
        }
    }
    out
}

/// Builds a 1-ring bevel inset quad strip (`rim_dist = 0 -> 1`) around a CCW outer
/// polygon and fills the inner polygon (`rim_dist = 1`) via 2D ear-clipping (with
/// interior midpoint refinement on wide caps for smooth shallow slag relief).
/// Falls back cleanly to a pole-shrunk inset ring or conformal midpoint-subdivided
/// fill so no interior triangle edge ever stays at `rim_dist = 0` (zero spokes).
fn triangulate_with_inset_ring(outer: &[Vec2], area: f32) -> (Vec<Vec2>, Vec<f32>, Vec<[u32; 3]>) {
    let sub_outer = subdivide_boundary_edges(outer, 0.014);
    let outer = sub_outer.as_slice();
    let n = outer.len();
    let r_eff = (area / std::f32::consts::PI).sqrt();
    // Intermediate bevel ring 3.5-6.5 mm inside the contour for a rounded lip.
    let base_rim = (r_eff * 0.14).clamp(0.0035, 0.0065);

    // 1. Try progressively smaller mitered insets so narrow limbs still get a clean ring.
    let mut chosen_inner: Option<Vec<Vec2>> = None;
    for scale in [1.0f32, 0.65, 0.4, 0.22] {
        let cand = compute_inset(outer, base_rim * scale);
        if poly_is_valid_inset(&cand, outer) {
            chosen_inner = Some(cand);
            break;
        }
    }

    // 2. If dense seam vertices tripped the uniform miter, try shrinking toward
    // the deepest interior pole (guaranteed valid for any star-shaped torso/waist!).
    let base_tris = if chosen_inner.is_none() {
        let tris = ear_clip_2d(outer);
        let centroid: Vec2 = outer.iter().copied().sum::<Vec2>() / n as f32;
        let mut best_pole: Option<(Vec2, f32)> = None;
        if point_in_pts_2d(centroid, outer) {
            best_pole = Some((centroid, min_dist_to_poly_edges(centroid, outer)));
        }
        for &[a, b, c] in &tris {
            let mid = (outer[a as usize] + outer[b as usize] + outer[c as usize]) / 3.0;
            if point_in_pts_2d(mid, outer) {
                let d = min_dist_to_poly_edges(mid, outer);
                if best_pole.is_none_or(|(_, bd)| d > bd) {
                    best_pole = Some((mid, d));
                }
            }
        }
        if let Some((pole, pole_d)) = best_pole
            && pole_d > 1.0e-4
        {
            let avg_r =
                (outer.iter().map(|p| p.distance(pole)).sum::<f32>() / n as f32).max(1.0e-4);
            let target_frac = (base_rim / avg_r).clamp(0.06, 0.35);
            for mult in [1.0f32, 0.70, 0.45, 0.25] {
                let f = (target_frac * mult).clamp(0.04, 0.45);
                let cand: Vec<Vec2> = outer.iter().map(|&p| p.lerp(pole, f)).collect();
                if poly_is_valid_inset(&cand, outer) {
                    chosen_inner = Some(cand);
                    break;
                }
            }
        }
        Some(tris)
    } else {
        None
    };

    if let Some(inner) = chosen_inner {
        let mut pts = Vec::with_capacity(n * 3);
        let mut rim = Vec::with_capacity(n * 3);
        pts.extend_from_slice(outer);
        rim.resize(n, 0.0);
        pts.extend_from_slice(&inner);
        rim.resize(n * 2, 1.0);

        let mut tris = Vec::with_capacity(n * 4);
        // Stitch outer (0..n) to inner (n..2n) as CCW quads.
        for i in 0..n {
            let j = (i + 1) % n;
            let o0 = i as u32;
            let o1 = j as u32;
            let i0 = (n + i) as u32;
            let i1 = (n + j) as u32;
            tris.push([o0, o1, i1]);
            tris.push([o0, i1, i0]);
        }
        // Fill inner polygon with 2D ear-clipping and refine wide interior spans
        // so shallow organic relief has smooth interior vertices (no T-junctions).
        let inner_tris: Vec<[u32; 3]> = ear_clip_2d(&inner)
            .into_iter()
            .map(|[a, b, c]| [n as u32 + a, n as u32 + b, n as u32 + c])
            .collect();
        if r_eff > 0.025 {
            // Insert a single centroid fan inside any large inner triangle (keeps inner-ring
            // edges shared with the bevel strip 100% untouched so zero T-junctions!).
            for [a, b, c] in inner_tris {
                let pa = pts[a as usize];
                let pb = pts[b as usize];
                let pc = pts[c as usize];
                let max_e = pa.distance(pb).max(pb.distance(pc)).max(pc.distance(pa));
                if max_e > 0.022 {
                    let ctr = (pa + pb + pc) / 3.0;
                    let ci = pts.len() as u32;
                    pts.push(ctr);
                    rim.push(1.0);
                    tris.push([a, b, ci]);
                    tris.push([b, c, ci]);
                    tris.push([c, a, ci]);
                } else {
                    tris.push([a, b, c]);
                }
            }
        } else {
            tris.extend(inner_tris);
        }
        return (pts, rim, tris);
    }

    // 3. General non-star-shaped concave fallback: conformal 1-to-4 subdivision
    // with exact boundary-distance `rim` so interior diagonals never glow!
    let base_tris = base_tris.unwrap_or_else(|| ear_clip_2d(outer));
    let max_d = base_tris
        .iter()
        .map(|&[a, b, c]| {
            let mid = (outer[a as usize] + outer[b as usize] + outer[c as usize]) / 3.0;
            min_dist_to_poly_edges(mid, outer)
        })
        .fold(0.0f32, f32::max);
    let eff_rim = base_rim.min(max_d.max(1.0e-5));
    subdivide_interior_rim(outer, &base_tris, &[outer], eff_rim)
}

/// Bridges CW holes into a CCW outer polygon and triangulates with 2D ear-clipping.
fn triangulate_with_holes(
    outer: &[Vec2],
    holes: &[Vec<Vec2>],
) -> (Vec<Vec2>, Vec<f32>, Vec<[u32; 3]>) {
    let mut combined = outer.to_vec();
    // Sort holes by rightmost X descending (standard Earcut hole-bridging order).
    let mut order: Vec<(usize, usize, f32)> = holes
        .iter()
        .enumerate()
        .filter_map(|(hi, h)| {
            let (vi, p) = h
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.x.total_cmp(&b.1.x))?;
            Some((hi, vi, p.x))
        })
        .collect();
    order.sort_by(|a, b| b.2.total_cmp(&a.2));

    for (hi, max_vi, _) in order {
        let hole = &holes[hi];
        let m = hole[max_vi];
        // Find visible vertex on `combined` to the right of `m` (or nearest visible vertex).
        let mut best_vi = 0usize;
        let mut best_d2 = f32::MAX;
        for (vi, &v) in combined.iter().enumerate() {
            let d2 = v.distance_squared(m);
            if d2 < best_d2 && (v.x >= m.x - 1.0e-4 || best_d2 == f32::MAX) {
                let clear = (0..combined.len()).all(|k| {
                    let k2 = (k + 1) % combined.len();
                    k == vi
                        || k2 == vi
                        || !segments_intersect_proper(m, v, combined[k], combined[k2])
                });
                if clear {
                    best_d2 = d2;
                    best_vi = vi;
                }
            }
        }
        // Splice hole into combined polygon at `best_vi`.
        let mut spliced = Vec::with_capacity(combined.len() + hole.len() + 2);
        spliced.extend_from_slice(&combined[..=best_vi]);
        for k in 0..hole.len() {
            spliced.push(hole[(max_vi + k) % hole.len()]);
        }
        spliced.push(hole[max_vi]);
        spliced.push(combined[best_vi]);
        spliced.extend_from_slice(&combined[(best_vi + 1)..]);
        combined = spliced;
    }

    let base_tris = ear_clip_2d(&combined);
    let mut polys: Vec<&[Vec2]> = Vec::with_capacity(1 + holes.len());
    polys.push(outer);
    for h in holes {
        polys.push(h.as_slice());
    }
    let max_d = base_tris
        .iter()
        .map(|&[a, b, c]| {
            let mid = (combined[a as usize] + combined[b as usize] + combined[c as usize]) / 3.0;
            polys
                .iter()
                .map(|p| min_dist_to_poly_edges(mid, p))
                .fold(f32::MAX, f32::min)
        })
        .fold(0.0f32, f32::max);
    let eff_rim = 0.028f32.min(max_d.max(1.0e-5));
    subdivide_interior_rim(&combined, &base_tris, &polys, eff_rim)
}

fn min_dist_to_poly_edges(p: Vec2, poly: &[Vec2]) -> f32 {
    let n = poly.len();
    let mut best2 = f32::MAX;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_squared().max(1.0e-12)).clamp(0.0, 1.0);
        best2 = best2.min(p.distance_squared(a + ab * t));
    }
    best2.sqrt()
}

/// Robust 2D ear-clipping triangulator for a simple CCW polygon.
pub fn ear_clip_2d(pts: &[Vec2]) -> Vec<[u32; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[0, 1, 2]];
    }
    let mut idx: Vec<u32> = (0..n as u32).collect();
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = n * n;

    while idx.len() > 3 && guard > 0 {
        guard -= 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let ia = idx[(i + m - 1) % m];
            let ib = idx[i];
            let ic = idx[(i + 1) % m];
            let a = pts[ia as usize];
            let b = pts[ib as usize];
            let c = pts[ic as usize];
            // Must be a strictly convex (CCW) ear.
            if (b - a).perp_dot(c - a) <= 1.0e-8 {
                continue;
            }
            // No other polygon vertex may lie strictly inside or on the ear triangle.
            let contains_other = idx.iter().any(|&id| {
                if id == ia || id == ib || id == ic {
                    return false;
                }
                let p = pts[id as usize];
                if p.distance_squared(a) < 1.0e-10
                    || p.distance_squared(b) < 1.0e-10
                    || p.distance_squared(c) < 1.0e-10
                {
                    return false;
                }
                point_in_tri_2d(p, a, b, c)
            });
            if !contains_other {
                out.push([ia, ib, ic]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            // The line touches itself, so no corner is free. The flattest corner
            // goes. A large one could lie across the open air between two parts of
            // the area.
            let corner = |i: usize| [(i + m - 1) % m, i, (i + 1) % m].map(|at| idx[at]);
            let area = |i: usize| {
                let [a, b, c] = corner(i).map(|at| pts[at as usize]);
                (b - a).perp_dot(c - a)
            };
            let best = (0..m)
                .min_by(|&a, &b| area(a).abs().total_cmp(&area(b).abs()))
                .unwrap_or(0);
            if area(best) > 1.0e-10 {
                out.push(corner(best));
            }
            idx.remove(best);
        }
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

#[inline]
fn point_in_tri_2d(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let c1 = (b - a).perp_dot(p - a);
    let c2 = (c - b).perp_dot(p - b);
    let c3 = (a - c).perp_dot(p - c);
    c1 >= -1.0e-7 && c2 >= -1.0e-7 && c3 >= -1.0e-7
}

/// Clips the `0..collar_width` exterior band on `side` of `args.plane`,
/// pushing vertices `COLLAR_PUSH_M` outward along their surface normals and
/// assigning UVs aligned to `body_marks`'s saber burn/glow textures.
///
/// `src_islands` holds, for each source triangle, the island its halves took
/// on `side`, or `None` when it put no triangle there. A source triangle with
/// `None` adds nothing to the collar, and the others take their halves' island.
///
/// In a cut of one limb alone, `bounds` has a second bound beside the plane.
/// The collar then lies along both of them, and leaves out what has no weight on
/// the limb.
#[allow(clippy::too_many_arguments)]
fn build_collar(
    mesh: &MeshData,
    posed_pos: &[Vec3],
    pose_norm_of: &dyn Fn(usize) -> Vec3,
    (dist, bounds): (&[f32], &Bounds),
    rules: SlotRules<'_, '_>,
    inv_skin_matrices: &[Mat4],
    skinned: bool,
    (side, fallbacks, src_islands): (Side, &SideFallbacks, &[Option<u8>]),
    (u_axis, v_axis): (Vec3, Vec3),
) -> CollarMesh {
    let args = rules.args;
    let mut collar = CollarMesh::default();
    let band = args.collar_width;
    let sign = match side {
        Side::Neg => -1.0f32,
        Side::Pos => 1.0f32,
    };
    let rigid_mat = args
        .skin_matrices
        .first()
        .copied()
        .unwrap_or(Mat4::IDENTITY);
    let inv_rigid_mat = inv_skin_matrices.first().copied().unwrap_or(Mat4::IDENTITY);
    let rigid_rot_t = Mat3::from_mat4(rigid_mat).transpose();

    #[derive(Clone, Copy, Default)]
    struct PolyVert {
        pos: Vec3,
        norm: Vec3,
        band_d: f32, // >= 0 inside band [0, band]
        scope: f32,  // `Bounds::scope` in metres, or 0
        joints: [u16; 4],
        weights: [f32; 4],
        /// The vertex of the mesh, or `None` for a point that a clip made.
        source: Option<u32>,
    }

    // A triangle clipped by 3 planes has 6 corners at most.
    #[derive(Clone, Copy, Default)]
    struct Poly {
        corners: [PolyVert; 8],
        len: usize,
    }

    // Clips `poly` to the part where `keep` is 0 or more. Most triangles lie
    // wholly inside, and stay as they are.
    let clip_poly = |poly: &mut Poly, keep: &dyn Fn(&PolyVert) -> f32| {
        let inside: [f32; 8] = std::array::from_fn(|i| match i < poly.len {
            true => keep(&poly.corners[i]),
            false => 0.0,
        });
        if inside.iter().all(|&at| at >= 0.0) {
            return;
        }
        let from = *poly;
        poly.len = 0;
        for i in 0..from.len {
            let next = (i + 1) % from.len;
            let (a, b) = (&from.corners[i], &from.corners[next]);
            let (fa, fb) = (inside[i], inside[next]);
            if fa >= 0.0 && poly.len < 8 {
                poly.corners[poly.len] = *a;
                poly.len += 1;
            }
            if (fa >= 0.0) != (fb >= 0.0) && poly.len < 8 {
                let t = (fa / (fa - fb)).clamp(0.0, 1.0);
                let (joints, weights) = if skinned {
                    merge_interp_skin(a.joints, a.weights, b.joints, b.weights, t)
                } else {
                    ([0; 4], [1.0, 0.0, 0.0, 0.0])
                };
                poly.corners[poly.len] = PolyVert {
                    pos: a.pos.lerp(b.pos, t),
                    norm: a.norm.lerp(b.norm, t).normalize_or_zero(),
                    band_d: a.band_d + (b.band_d - a.band_d) * t,
                    scope: a.scope + (b.scope - a.scope) * t,
                    joints,
                    weights,
                    source: None,
                };
                poly.len += 1;
            }
        }
    };

    // Where the collar already has a vertex of the mesh, for each island. Every
    // triangle has points of its own, but a vertex is turned back only once.
    let mut known: HashMap<(u32, u8), usize> = HashMap::default();
    let n_verts = posed_pos.len();
    for (ti, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let [i0, i1, i2] = *tri;
        if (i0 as usize) >= n_verts || (i1 as usize) >= n_verts || (i2 as usize) >= n_verts {
            continue;
        }
        let Some(tri_island) = src_islands.get(ti).copied().flatten() else {
            continue;
        };
        let corners = [i0 as usize, i1 as usize, i2 as usize];
        let scoped = !bounds.scope.is_empty();
        if scoped && corners.iter().all(|&at| bounds.share[at] < 1.0e-3) {
            continue;
        }
        let past = if scoped { &bounds.plane[..] } else { dist };
        let [d0, d1, d2] = corners.map(|at| past[at] * sign);
        // Quick reject if all three vertices are outside [0, band] on the same side.
        let before = d0 < 0.0 && d1 < 0.0 && d2 < 0.0 && (!scoped || side == Side::Pos);
        if before || (d0 > band && d1 > band && d2 > band) {
            continue;
        }
        let mk = |idx: u32, bd: f32| PolyVert {
            pos: posed_pos[idx as usize],
            norm: pose_norm_of(idx as usize),
            band_d: bd,
            scope: (bounds.scope.get(idx as usize)).map_or(0.0, |scope| scope * SCOPE_METRES),
            joints: if skinned {
                mesh.joints[idx as usize]
            } else {
                [0; 4]
            },
            weights: if skinned {
                mesh.weights[idx as usize]
            } else {
                [1.0, 0.0, 0.0, 0.0]
            },
            source: Some(idx),
        };
        let mut tri_poly = Poly {
            len: 3,
            ..Poly::default()
        };
        for (corner, (at, d)) in (tri_poly.corners.iter_mut()).zip([(i0, d0), (i1, d1), (i2, d2)]) {
            *corner = mk(at, d);
        }
        let valid = |slot: u16| rules.valid(slot, side, tri_island);
        let collar_fb = fallbacks.of(tri_island);
        // Clip to band_d >= 0 and band_d <= band without heap allocations. The
        // skin that stays has two parts in a cut of one limb alone. One lies
        // before the plane, and the other lies past it and outside of the limb.
        let parts = if scoped && side == Side::Neg { 2 } else { 1 };
        for part in 0..parts {
            let past_plane = part == 1;
            let mut poly = tri_poly;
            let near: &dyn Fn(&PolyVert) -> f32 = match past_plane {
                true => &|at| -at.band_d,
                false => &|at| at.band_d,
            };
            clip_poly(&mut poly, near);
            let far: &dyn Fn(&PolyVert) -> f32 = match past_plane {
                true => &|at| band + at.scope,
                false => &|at| band - at.band_d,
            };
            if poly.len >= 3 {
                clip_poly(&mut poly, far);
            }
            if poly.len >= 3 && scoped {
                match side {
                    Side::Pos => clip_poly(&mut poly, &|at| at.scope),
                    Side::Neg if past_plane => clip_poly(&mut poly, &|at| -at.scope),
                    Side::Neg => {}
                }
            }
            if poly.len < 3 {
                continue;
            }
            let poly = &poly.corners[..poly.len];
            let base = collar.positions.len() as u32;
            for pv in poly {
                let pushed = pv.pos + pv.norm * COLLAR_PUSH_M;
                let rel = pv.pos - args.plane.point;
                let u_m = rel.dot(u_axis);
                let v_m = rel.dot(v_axis);
                let signed_z_m = pv.band_d * sign;
                let key = pv.source.map(|source| (source, tri_island));
                let same = key.and_then(|key| known.get(&key)).copied();
                if let Some(key) = key.filter(|_| same.is_none()) {
                    known.insert(key, collar.positions.len());
                }
                let (rp, rn, fj, fw) = if let Some(at) = same.filter(|_| skinned) {
                    (
                        collar.positions[at],
                        collar.normals[at],
                        collar.joints[at],
                        collar.weights[at],
                    )
                } else if skinned {
                    let (fj, fw, _) = filter_skin_for_side(
                        pv.joints, pv.weights, pv.pos, &valid, args, collar_fb,
                    );
                    let (rp, rn) = unskin_point_normal_cached(
                        args.skin_matrices,
                        inv_skin_matrices,
                        fj,
                        fw,
                        pushed,
                        pv.norm,
                    );
                    (rp, rn, fj, fw)
                } else {
                    let rp = inv_rigid_mat.transform_point3(pushed).to_array();
                    let rn = (rigid_rot_t * pv.norm).normalize_or_zero().to_array();
                    (rp, rn, [0; 4], [1.0, 0.0, 0.0, 0.0])
                };
                collar.positions.push(rp);
                collar.normals.push(rn);
                collar.uvs.push([u_m, v_m]);
                collar
                    .colors
                    .push([pv.band_d, args.cut_seed, signed_z_m, 1.0]);
                if skinned {
                    collar.joints.push(fj);
                    collar.weights.push(fw);
                }
            }
            for k in 1..(poly.len() - 1) {
                collar
                    .indices
                    .extend([base, base + k as u32, base + (k + 1) as u32]);
            }
        }
    }
    collar
}
