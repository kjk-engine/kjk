//! A cut through a limb of a dressed body, made as `game_effects::severing`
//! makes it but without a scene, and what can be seen in its closed ends.

use asset_odyssey::model::{MeshIr, ModelIr};
use bevy::prelude::*;
use character_gen::helper_joints::HelperJoint;
use ragdoll::slice::{
    CapMesh, LimbBone, LimbEdge, MeshData, NodeDriver, Rim, SkinSlots, SliceArgs, SliceOutput,
    SlotNode, close_garments, limb_edges, node_drivers, plane_through_limb, skin_slots, slice_ends,
    slice_mesh, slice_open_garment,
};
use ragdoll::{Frame, Group, Side, SlicePlane, World};
use std::sync::Arc;

use crate::ragdolls::{
    Doll, blade_part_frame, blade_severable_parts, classify_scoped_nodes, humanoid_doll,
    part_subtree_mask, parts_at,
};
use crate::remade::{Remade, is_garment};
use crate::scene::to_mat4;
use crate::stow_sweep::loose_points;

/// The side of a cell of the grid that a closed end is looked at in, in
/// metres.
const CELL: f32 = 0.001;

/// How far the edge of a cut may leave its plane and still count as flat.
const FLAT: f32 = 0.001;

/// How far from the edge of a cut its closed end is looked for, in cells.
const NEAR: i32 = 3;

/// Where a limb is cut: the name of the part of the ragdoll, the place on its
/// bone (0 at the joint and 1 at the far end), and how far the plane leans
/// against a right angle to the bone, in radians and around the bone.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stroke {
    pub(crate) part: &'static str,
    pub(crate) place: f32,
    pub(crate) lean: f32,
    pub(crate) around: f32,
}

/// The edge that a cut leaves on one mesh.
#[derive(Clone, Debug)]
pub(crate) struct End {
    pub(crate) name: String,
    /// The length of the edge, in metres. Loose cloth does not count.
    pub(crate) rim: f32,
    /// How much of the edge is more than `FLAT` away from the plane.
    pub(crate) bent: f32,
    /// How far the edge leaves the plane at the most, in metres.
    pub(crate) off: f32,
    /// How much of the edge has no closed end beside it.
    pub(crate) bare: f32,
}

/// A cut through a limb.
pub(crate) struct Cut {
    /// How far the plane was moved along the bone to find a flat end, in
    /// metres, and how far it was turned, in degrees.
    pub(crate) moved: f32,
    pub(crate) turned: f32,
    pub(crate) ends: Vec<End>,
    /// The area of all closed ends together, and the area inside the edge that
    /// none of them covers, in square metres. The worse one of the two halves.
    pub(crate) area: f32,
    pub(crate) hole: f32,
}

/// A mesh and the tables for its slice.
struct Layer {
    name: String,
    garment: bool,
    data: MeshData,
    /// The node of each bone slot.
    joints: Vec<usize>,
    matrices: Vec<Mat4>,
    positions: Vec<Vec3>,
    slots: SkinSlots,
    limb: Vec<bool>,
    open: Option<Vec<bool>>,
}

/// A dressed body in one pose.
pub(crate) struct Subject<'a> {
    body: &'a Remade,
    doll: Arc<Doll>,
    pose: Vec<Frame>,
}

/// A mark that only the point number `at` has. A point that a cut makes
/// between two others has the marks of neither.
fn mark(at: usize) -> [f32; 2] {
    let mixed = (at as u32).wrapping_mul(0x9E37_79B1) >> 12;
    [at as f32, mixed as f32 / (1u32 << 20) as f32]
}

fn is_marked(mark_of: [f32; 2]) -> bool {
    mark_of[0].fract() == 0.0 && mark(mark_of[0] as usize) == mark_of
}

impl<'a> Subject<'a> {
    /// The body `body` with its nodes at `worlds`, in the space of the model.
    pub(crate) fn new(body: &'a Remade, worlds: &[Mat4]) -> Result<Self, String> {
        let ir = &body.levels[0].ir;
        let rest = crate::cast::rest_of(ir);
        let doll = humanoid_doll(ir, &rest).ok_or("the body has no ragdoll")?;
        let pose = (worlds.iter())
            .map(|world| {
                let (_, turn, at) = world.to_scale_rotation_translation();
                Frame::new(at, turn)
            })
            .collect();
        Ok(Self { body, doll, pose })
    }

    fn layer(
        &self,
        name: &str,
        (data, joints, binds): (MeshData, &[usize], Vec<Mat4>),
        (drivers, scope): (&[NodeDriver], &[bool]),
    ) -> Layer {
        let (matrices, positions) = (joints.iter().zip(&binds))
            .map(|(&node, bind)| {
                let at = self.pose[node];
                let place = Mat4::from_rotation_translation(at.rotation, at.translation);
                (place * *bind, at.translation)
            })
            .unzip();
        let nodes: Vec<SlotNode> = joints.iter().copied().map(SlotNode::Body).collect();
        Layer {
            name: name.to_string(),
            garment: false,
            data,
            joints: joints.to_vec(),
            matrices,
            positions,
            slots: skin_slots(drivers, &nodes, None),
            limb: joints.iter().map(|&node| scope[node]).collect(),
            open: None,
        }
    }

    /// The mesh `mesh` of the body, with marks on its points.
    fn mesh(&self, ir: &ModelIr, mesh: &MeshIr, rules: (&[NodeDriver], &[bool])) -> Option<Layer> {
        let skin = mesh.skin.as_ref()?;
        let count = mesh.positions.len();
        if skin.vertex_joints.len() != count || skin.vertex_weights.len() != count {
            return None;
        }
        let name = &ir.nodes[mesh.node].name;
        let open = loose_points(self.body.cloth(), mesh.node, count);
        let is_open = |at: usize| open.as_ref().is_some_and(|open| open[at]);
        let data = MeshData {
            positions: mesh.positions.clone(),
            normals: mesh.normals.clone(),
            uvs: (0..count).map(mark).collect(),
            uvs1: (0..count)
                .map(|at| [f32::from(u8::from(is_open(at))), 0.0])
                .collect(),
            colors: Vec::new(),
            joints: skin.vertex_joints.clone(),
            weights: skin.vertex_weights.clone(),
            indices: mesh.indices.clone(),
        };
        let binds = skin.inverse_binds.iter().map(to_mat4).collect();
        let mut layer = self.layer(name, (data, &skin.joints, binds), rules);
        layer.garment = is_garment(name);
        layer.open = open;
        Some(layer)
    }

    /// Cuts the limb as `stroke` says. None when nothing comes off.
    pub(crate) fn cut(&self, stroke: Stroke) -> Result<Option<Cut>, String> {
        let template = &self.doll.template;
        let part = (template.parts.iter())
            .position(|part| part.name == stroke.part)
            .ok_or(format!("the ragdoll has no part {}", stroke.part))?;
        let places = parts_at(template, Frame::IDENTITY, &self.pose);
        let (joint, along, length, _) = blade_part_frame(&template.parts[part], places[part])
            .ok_or(format!("the part {} is too short", stroke.part))?;
        let side = Quat::from_axis_angle(along, stroke.around) * along.any_orthonormal_vector();
        let asked = SlicePlane::new(
            joint + along * (stroke.place * length),
            along * stroke.lean.cos() + side * stroke.lean.sin(),
        );
        let mask = part_subtree_mask(template, part, &blade_severable_parts(template));
        let mut world = World::new();
        let id = world.spawn(template.clone(), &places, Vec3::ZERO, true);
        let blade = asked.basis().0;
        let Some(parted) = world.slice_parts(id, asked, blade, Vec3::ZERO, 0.0, Some(&mask)) else {
            return Ok(None);
        };
        let parents: Vec<Option<usize>> = self.doll.rest.iter().map(|rest| rest.0).collect();
        let drivers = node_drivers(template, &parents, &parted);
        let scope = classify_scoped_nodes(&self.doll, &mask);
        let rules = (drivers.as_slice(), scope.as_slice());

        let ir = &self.body.levels[0].ir;
        let mut layers: Vec<Layer> = (ir.meshes.iter())
            .filter_map(|mesh| self.mesh(ir, mesh, rules))
            .collect();
        let core = self.body.core().ok_or("the body has no whole skin")?;
        layers.push(self.layer(
            "limb",
            (core.mesh.clone(), &core.joints, core.binds.clone()),
            rules,
        ));
        let plane = match template.parts[part].group {
            Group::Core | Group::Head => asked,
            _ => {
                let edges: Vec<Vec<LimbEdge>> = (layers.iter())
                    .map(|layer| {
                        let open = layer.open.as_deref();
                        limb_edges(&layer.data, &layer.matrices, &layer.limb, open)
                    })
                    .collect();
                let bone = LimbBone {
                    joint,
                    along,
                    length,
                };
                plane_through_limb(asked, bone, &edges)
            }
        };

        let limb = layers.last().expect("the limb is a layer");
        let mut slices: Vec<(&Layer, SliceOutput)> = Vec::new();
        let mut rims = Vec::new();
        for layer in &layers {
            let (slice, mut rim) = layer.slice(plane);
            if slice.straddled {
                rim.rebind(&|slot| {
                    let node = *layer.joints.get(usize::from(slot))?;
                    // The limb has no helper joints of the outfit.
                    let helpers = &self.body.levels[0].joints;
                    let helper = helpers.iter().find(|helper| helper.node == node);
                    let node = helper.map_or(node, HelperJoint::main);
                    let own = limb.joints.iter().position(|joint| *joint == node)?;
                    Some(own as u16)
                });
                rims.push(rim);
                slices.push((layer, slice));
            }
        }
        if slices.is_empty() {
            return Ok(None);
        }
        // The ends that the game draws, moved by the bones of the limb.
        let mut ends = close_garments(rims, &limb.args(plane, &|slot| limb.side(slot))).to_vec();
        if let Some((_, slice)) = slices.last().filter(|(layer, _)| layer.name == limb.name) {
            ends.extend([slice.neg_cap.clone(), slice.pos_cap.clone()]);
        }
        let [stays, goes] = [Side::Neg, Side::Pos].map(|side| {
            let own = usize::from(side == Side::Pos);
            let caps = (ends.iter().skip(own).step_by(2)).flat_map(|cap| limb.cap(cap));
            Face::of(&slices, caps.collect(), plane, side)
        });
        let ends = (slices.iter().zip(&stays.edges))
            .map(|((layer, _), rim)| {
                let long = |keep: &dyn Fn(&[Vec3; 2]) -> bool| -> f32 {
                    (rim.iter().filter(|edge| keep(edge)))
                        .map(|[a, b]| a.distance(*b))
                        .sum()
                };
                let off = |at: Vec3| plane.signed_distance(at).abs();
                End {
                    name: layer.name.clone(),
                    rim: long(&|_| true),
                    bent: long(&|edge| edge.iter().any(|at| off(*at) > FLAT)),
                    off: rim.iter().flatten().map(|at| off(*at)).fold(0.0, f32::max),
                    bare: long(&|[a, b]| !stays.is_covered_near((*a + *b) / 2.0)),
                }
            })
            .collect();
        let (area, hole) = [stays.sizes(), goes.sizes()]
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0.0, 0.0));
        Ok(Some(Cut {
            moved: (plane.point - asked.point).dot(along),
            turned: plane.normal.angle_between(asked.normal).to_degrees(),
            ends,
            area,
            hole,
        }))
    }
}

impl Layer {
    fn side(&self, slot: u16) -> Option<Side> {
        (self.slots.sides.get(usize::from(slot)).copied()).flatten()
    }

    fn args<'a>(
        &'a self,
        plane: SlicePlane,
        slot_side: &'a dyn Fn(u16) -> Option<Side>,
    ) -> SliceArgs<'a> {
        SliceArgs {
            plane,
            skin_matrices: &self.matrices,
            slot_side,
            slot_positions: &self.positions,
            slot_neg_island: &self.slots.neg_island,
            slot_pos_island: &self.slots.pos_island,
            fallback_slot: self.slots.fallback,
            open_sheet: false,
            open_verts: self.open.as_deref(),
            allow_pos_slots: Some(&self.limb),
            cut_seed: 0.4,
            collar_width: 0.0,
        }
    }

    /// The slice of this mesh, and its open edge when it belongs to a garment.
    fn slice(&self, plane: SlicePlane) -> (SliceOutput, Rim) {
        let side = |slot: u16| self.side(slot);
        let args = self.args(plane, &side);
        match (self.garment, self.name == "limb") {
            (true, _) => slice_open_garment(&self.data, &args),
            (_, true) => (slice_ends(&self.data, &args), Rim::default()),
            _ => (slice_mesh(&self.data, &args), Rim::default()),
        }
    }

    /// Where a point of a slice of this mesh is in the pose.
    fn posed(&self, at: [f32; 3], joints: [u16; 4], weights: [f32; 4]) -> Vec3 {
        let mut place = Mat4::ZERO;
        let mut all = 0.0;
        for (joint, weight) in joints.into_iter().zip(weights).filter(|(_, w)| *w > 0.0) {
            place += self.matrices[usize::from(joint)] * weight;
            all += weight;
        }
        (place * (1.0 / f32::max(all, 1e-6))).transform_point3(at.into())
    }

    /// The edges that the cut made on `half`, without those of loose cloth.
    fn edges(&self, half: &MeshData) -> Vec<[Vec3; 2]> {
        let made = |at: u32| {
            half.uvs
                .get(at as usize)
                .is_some_and(|own| !is_marked(*own))
        };
        let loose = |at: u32| half.uvs1.get(at as usize).is_some_and(|own| own[0] > 0.999);
        let mut edges: Vec<(u32, u32)> = Vec::new();
        for &[a, b, c] in half.indices.as_chunks::<3>().0 {
            for (from, to) in [(a, b), (b, c), (c, a)] {
                if made(from) && made(to) && !(loose(from) && loose(to)) {
                    edges.push((from.min(to), from.max(to)));
                }
            }
        }
        edges.sort_unstable();
        let place = |at: u32| {
            let at = at as usize;
            self.posed(half.positions[at], half.joints[at], half.weights[at])
        };
        // An edge inside of the half belongs to two triangles.
        (edges.chunk_by(|a, b| a == b))
            .filter(|same| same.len() == 1)
            .map(|same| [place(same[0].0), place(same[0].1)])
            .collect()
    }

    fn cap(&self, cap: &CapMesh) -> Vec<[Vec3; 3]> {
        (cap.indices.as_chunks::<3>().0.iter())
            .map(|corners| {
                corners.map(|at| {
                    let at = at as usize;
                    self.posed(cap.positions[at], cap.joints[at], cap.weights[at])
                })
            })
            .collect()
    }
}

/// One half of the cut, seen straight from the front in a grid.
struct Face {
    plane: SlicePlane,
    axes: (Vec3, Vec3),
    low: Vec2,
    size: [i32; 2],
    /// The cells that a closed end covers, and those that an edge crosses.
    covered: Vec<bool>,
    crossed: Vec<bool>,
    /// The edges of each slice.
    edges: Vec<Vec<[Vec3; 2]>>,
}

impl Face {
    /// The half on `side` with the triangles `caps` of its closed ends.
    fn of(
        slices: &[(&Layer, SliceOutput)],
        caps: Vec<[Vec3; 3]>,
        plane: SlicePlane,
        side: Side,
    ) -> Self {
        let edges: Vec<Vec<[Vec3; 2]>> = (slices.iter())
            .map(|(layer, slice)| match side {
                Side::Neg => layer.edges(&slice.neg),
                Side::Pos => layer.edges(&slice.pos),
            })
            .collect();
        let mut face = Self {
            plane,
            axes: plane.basis(),
            low: Vec2::ZERO,
            size: [1, 1],
            covered: Vec::new(),
            crossed: Vec::new(),
            edges,
        };
        let points = (face.edges.iter().flatten().flatten()).chain(caps.iter().flatten());
        let start = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        let (low, high) = points.fold(start, |(low, high), at| {
            let at = face.flat(*at);
            (low.min(at), high.max(at))
        });
        if low.x > high.x {
            return face;
        }
        face.low = low - Vec2::splat(4.0 * CELL);
        face.size = ((high - low) / CELL).to_array().map(|side| side as i32 + 9);
        let count = (face.size[0] * face.size[1]) as usize;
        (face.covered, face.crossed) = (vec![false; count], vec![false; count]);
        for corners in &caps {
            face.cover(*corners);
        }
        for [a, b] in face.edges.iter().flatten() {
            let [a, b] = [a, b].map(|at| face.flat(*at));
            let steps = (a.distance(b) / (CELL * 0.4)).ceil().max(1.0) as usize;
            for step in 0..=steps {
                let at = face.cell(a.lerp(b, step as f32 / steps as f32));
                if let Some(at) = face.number(at) {
                    face.crossed[at] = true;
                }
            }
        }
        face
    }

    fn flat(&self, at: Vec3) -> Vec2 {
        let from = at - self.plane.point;
        Vec2::new(from.dot(self.axes.0), from.dot(self.axes.1))
    }

    fn cell(&self, at: Vec2) -> IVec2 {
        ((at - self.low) / CELL).floor().as_ivec2()
    }

    fn number(&self, at: IVec2) -> Option<usize> {
        let [wide, high] = self.size;
        let inside = (0..wide).contains(&at.x) && (0..high).contains(&at.y);
        (inside && !self.covered.is_empty()).then(|| (at.y * wide + at.x) as usize)
    }

    fn cover(&mut self, corners: [Vec3; 3]) {
        let [a, b, c] = corners.map(|at| self.flat(at));
        let around = (b - a).perp_dot(c - a);
        if around.abs() < 1e-12 {
            return;
        }
        let low = self.cell(a.min(b).min(c));
        let high = self.cell(a.max(b).max(c));
        for y in low.y..=high.y {
            for x in low.x..=high.x {
                let at = self.low + (Vec2::new(x as f32, y as f32) + 0.5) * CELL;
                let within = [(a, b), (b, c), (c, a)]
                    .into_iter()
                    .all(|(from, to)| (to - from).perp_dot(at - from) * around.signum() >= -1e-9);
                if within && let Some(at) = self.number(IVec2::new(x, y)) {
                    self.covered[at] = true;
                }
            }
        }
    }

    /// Whether a closed end lies beside the point `at` of an edge.
    fn is_covered_near(&self, at: Vec3) -> bool {
        let middle = self.cell(self.flat(at));
        (-NEAR..=NEAR).any(|y| {
            (-NEAR..=NEAR).any(|x| {
                (self.number(middle + IVec2::new(x, y))).is_some_and(|at| self.covered[at])
            })
        })
    }

    /// The covered area, and the area inside the edges that is not covered.
    fn sizes(&self) -> (f32, f32) {
        let mut outside = vec![false; self.covered.len()];
        let mut next = vec![IVec2::ZERO];
        while let Some(at) = next.pop() {
            let Some(number) = self.number(at) else {
                continue;
            };
            if outside[number] || self.covered[number] || self.crossed[number] {
                continue;
            }
            outside[number] = true;
            next.extend([IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y].map(|way| at + way));
        }
        let area = |count: usize| count as f32 * CELL * CELL;
        let covered = self.covered.iter().filter(|covered| **covered).count();
        let holes = (0..outside.len())
            .filter(|at| !outside[*at] && !self.covered[*at] && !self.crossed[*at])
            .count();
        (area(covered), area(holes))
    }
}
