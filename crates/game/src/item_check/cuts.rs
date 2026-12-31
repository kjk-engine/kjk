//! A cut through a limb of a dressed body, made as `game_effects::severing`
//! makes it but without a scene, and what can be seen in its closed ends.

use asset_odyssey::model::{MeshIr, ModelIr};
use bevy::math::Affine3A;
use bevy::prelude::*;
use ragdoll::slice::{
    CapMesh, Kin, LimbBone, LimbEdge, MeshData, NodeDriver, Rim, SkinPieces, SkinSlots, SliceArgs,
    SliceOutput, SlotNode, close_garments, limb_edges, main_bone, node_drivers, plane_through_limb,
    skin_pieces, skin_slots, slice_ends, slice_mesh, slice_open_garment,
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

/// How far from the edge of a cut the points of its closed end are looked for,
/// in metres.
const END_NEAR: f32 = 0.01;

/// How far a closed end may be from the edge of a cut after the pieces of the
/// body fell and bent, in metres.
const END_APART: f32 = 0.05;

/// How far a point may be from its own loose piece after the pieces fell apart,
/// in metres.
const ADRIFT: f32 = 0.01;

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
    /// A lightsaber cuts everything that the plane crosses. Another blade cuts
    /// only the part.
    pub(crate) whole: bool,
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
    /// How much of the edge leaves the closed end beside it when the pieces of the
    /// body fall and bend, on the worse one of the two halves.
    pub(crate) parted: f32,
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
    /// The area of the closed ends that reaches from one loose piece of the body
    /// to another one, or from an arm or a leg to another part of it, in square
    /// metres. It is pulled out into a sheet when the ragdoll moves.
    pub(crate) stretched: f32,
    /// The area of the clothes that does not move with its own loose piece of the
    /// body when the pieces fall apart, in square metres.
    pub(crate) adrift: f32,
}

/// What moves the nodes of the body after the cut, the nodes of the limb when
/// the cut takes only that, and the pieces of the skin.
type Rules<'a> = (
    &'a [NodeDriver],
    Option<&'a [bool]>,
    Option<&'a Arc<SkinPieces>>,
);

/// A mesh and the tables for its slice.
struct Layer {
    name: String,
    garment: bool,
    data: MeshData,
    /// The node of each bone slot.
    joints: Vec<usize>,
    matrices: Vec<Mat4>,
    positions: Vec<Vec3>,
    kin: Kin,
    slots: SkinSlots,
    /// The bones of the limb that is cut off, when the cut takes only that.
    limb: Option<Vec<bool>>,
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

    fn parents(&self) -> Vec<Option<usize>> {
        self.doll.rest.iter().map(|rest| rest.0).collect()
    }

    fn layer(
        &self,
        name: &str,
        (data, joints, binds): (MeshData, &[usize], Vec<Mat4>),
        (drivers, scope, pieces): Rules<'_>,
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
            kin: Kin::of(&nodes, &self.parents(), &self.doll.template).with_skin(pieces),
            slots: skin_slots(drivers, &nodes, None),
            limb: scope.map(|scope| joints.iter().map(|&node| scope[node]).collect()),
            open: None,
        }
    }

    /// The mesh `mesh` of the body, with marks on its points.
    fn mesh(&self, ir: &ModelIr, mesh: &MeshIr, rules: Rules<'_>) -> Option<Layer> {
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
        let mask = (!stroke.whole).then_some(mask);
        let Some(parted) = world.slice_parts(id, asked, blade, Vec3::ZERO, 0.0, mask.as_deref())
        else {
            return Ok(None);
        };
        let mut drivers = node_drivers(template, &self.parents(), &parted);
        let joints = &self.body.levels[0].joints;
        let parents = self.parents();
        let fall = |bends: bool| {
            [Side::Neg, Side::Pos].map(|side| {
                let tree = (template.as_ref(), drivers.as_slice(), parents.as_slice());
                super::apart::nodes(&self.pose, tree, joints, (side, bends))
            })
        };
        let (fallen, bent) = (fall(false), fall(true));
        let core = self.body.core().ok_or("the body has no whole skin")?;
        let whole = |rules: Rules<'_>| {
            let skin = (core.mesh.clone(), &core.joints[..], core.binds.clone());
            self.layer("limb", skin, rules)
        };
        let mut pieces = None;
        if stroke.whole {
            let limb = whole((&drivers, None, None));
            let bones = (&limb.matrices[..], &limb.positions[..], &limb.kin);
            let (kept, held) = skin_pieces(&core.mesh, bones, asked, &core.joints, &drivers);
            drivers = kept;
            pieces = Some(Arc::new(held));
        }
        let scope = mask.map(|mask| classify_scoped_nodes(&self.doll, &mask));
        let rules = (drivers.as_slice(), scope.as_deref(), pieces.as_ref());

        let ir = &self.body.levels[0].ir;
        let mut layers: Vec<Layer> = (ir.meshes.iter())
            .filter_map(|mesh| self.mesh(ir, mesh, rules))
            .collect();
        layers.push(whole(rules));
        let plane = match template.parts[part].group {
            _ if stroke.whole => asked,
            Group::Core | Group::Head => asked,
            _ => {
                let edges: Vec<Vec<LimbEdge>> = (layers.iter())
                    .map(|layer| {
                        let open = layer.open.as_deref();
                        let limb = layer.limb.as_deref().unwrap_or_default();
                        limb_edges(&layer.data, &layer.matrices, limb, open)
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
        let mut skin = None;
        for layer in &layers {
            let (slice, mut rim) = layer.slice(plane);
            if slice.straddled && layer.name == limb.name {
                skin = Some(rim);
                slices.push((layer, slice));
            } else if slice.straddled {
                rim.rebind(&|slot| {
                    let Some(&node) = layer.joints.get(usize::from(slot)) else {
                        return Vec::new();
                    };
                    // The limb has no helper joints of the outfit.
                    let helpers = &self.body.levels[0].joints;
                    let bones = match helpers.iter().find(|helper| helper.node == node) {
                        Some(helper) => (helper.bones.iter())
                            .map(|bone| (bone.node, bone.share))
                            .collect(),
                        None => vec![(node, 1.0)],
                    };
                    let slot = |(node, share)| {
                        let own = limb.joints.iter().position(|joint| *joint == node)?;
                        Some((own as u16, share))
                    };
                    bones.into_iter().filter_map(slot).collect()
                });
                rims.push(rim);
                slices.push((layer, slice));
            }
        }
        if slices.is_empty() {
            return Ok(None);
        }
        // The ends that the game draws, moved by the bones of the limb.
        let side = |slot| limb.side(slot);
        let mut ends = close_garments(rims, skin, &limb.args(plane, &side)).to_vec();
        if let Some((_, slice)) = slices.last().filter(|(layer, _)| layer.name == limb.name) {
            ends.extend([slice.neg_cap.clone(), slice.pos_cap.clone()]);
        }
        let stretched = Self::stretched(limb, &ends);
        let adrift = (slices.iter())
            .map(|(layer, slice)| {
                let halves = [&slice.neg, &slice.pos].into_iter().zip(&fallen);
                let sides = [Side::Neg, Side::Pos].into_iter().zip(halves);
                sides
                    .map(|(side, (half, nodes))| layer.adrift(side, half, (&self.pose, nodes)))
                    .sum::<f32>()
            })
            .sum();
        let [stays, goes] = [Side::Neg, Side::Pos].map(|side| {
            let own = usize::from(side == Side::Pos);
            let caps = (ends.iter().skip(own).step_by(2)).flat_map(|cap| limb.cap(cap));
            Face::of(&slices, caps.collect(), plane, side)
        });
        let caps = ends;
        let ends = (slices.iter().zip(&stays.edges))
            .map(|((layer, slice), rim)| {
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
                    parted: f32::max(
                        layer.parted((Side::Neg, &slice.neg), (limb, &caps), &self.pose, &bent[0]),
                        layer.parted((Side::Pos, &slice.pos), (limb, &caps), &self.pose, &bent[1]),
                    ),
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
            stretched,
            adrift,
        }))
    }
}

impl Subject<'_> {
    /// `Cut::stretched` of the closed ends `ends`, which the bones of `limb`
    /// move. They come in turn for the side that stays and the side that goes.
    fn stretched(limb: &Layer, ends: &[CapMesh]) -> f32 {
        let mut area = 0.0;
        for (number, cap) in ends.iter().enumerate() {
            let side = [Side::Neg, Side::Pos][number % 2];
            for corners in cap.indices.as_chunks::<3>().0 {
                let [a, b, c] = corners.map(|at| {
                    let at = at as usize;
                    let (joints, weights) = (cap.joints[at], cap.weights[at]);
                    let place = limb.posed(cap.positions[at], joints, weights);
                    let bone = main_bone(joints, weights).unwrap_or(0);
                    (place, bone, limb.piece(side, joints, weights))
                });
                let is_whole = |[from, to]: [(Vec3, u16, u8); 2]| {
                    from.2 == to.2 && limb.kin.is_beside(from.1, to.1)
                };
                if ![[a, b], [b, c], [c, a]].into_iter().all(is_whole) {
                    area += (b.0 - a.0).cross(c.0 - a.0).length() / 2.0;
                }
            }
        }
        area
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
            kin: &self.kin,
            slot_neg_island: &self.slots.neg_island,
            slot_pos_island: &self.slots.pos_island,
            fallback_slot: self.slots.fallback,
            open_sheet: false,
            open_verts: self.open.as_deref(),
            allow_pos_slots: self.limb.as_deref(),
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
            (_, true) => slice_ends(&self.data, &args),
            _ => (slice_mesh(&self.data, &args), Rim::default()),
        }
    }

    /// Where a point of a slice of this mesh is in the pose.
    fn posed(&self, at: [f32; 3], joints: [u16; 4], weights: [f32; 4]) -> Vec3 {
        posed_by(&self.matrices, at, joints, weights)
    }

    /// The edges that the cut made on `half`, without those of loose cloth.
    fn edges(&self, half: &MeshData) -> Vec<[Vec3; 2]> {
        let edges = self.edge_points(half).into_iter();
        edges
            .map(|edge| edge.map(|at| self.place(half, at)))
            .collect()
    }

    fn place(&self, half: &MeshData, at: u32) -> Vec3 {
        let at = at as usize;
        self.posed(half.positions[at], half.joints[at], half.weights[at])
    }

    fn edge_points(&self, half: &MeshData) -> Vec<[u32; 2]> {
        let made = |at: u32| {
            half.uvs
                .get(at as usize)
                .is_some_and(|own| !is_marked(*own))
        };
        let loose = |at: u32| half.uvs1.get(at as usize).is_some_and(|own| own[0] > 0.999);
        let mut edges: Vec<[u32; 2]> = Vec::new();
        for &[a, b, c] in half.indices.as_chunks::<3>().0 {
            for (from, to) in [(a, b), (b, c), (c, a)] {
                if made(from) && made(to) && !(loose(from) && loose(to)) {
                    edges.push([from.min(to), from.max(to)]);
                }
            }
        }
        edges.sort_unstable();
        // An edge inside of the half belongs to two triangles.
        (edges.chunk_by(|a, b| a == b))
            .filter(|same| same.len() == 1)
            .map(|same| same[0])
            .collect()
    }

    /// The loose piece of the body that a point on `side` moves with.
    fn piece(&self, side: Side, joints: [u16; 4], weights: [f32; 4]) -> u8 {
        let pieces = match side {
            Side::Neg => &self.slots.neg_island,
            Side::Pos => &self.slots.pos_island,
        };
        let bone = main_bone(joints, weights);
        bone.map_or(0, |bone| pieces[usize::from(bone)])
    }

    /// The matrices of the bone slots after the nodes went from `pose` to `fallen`.
    fn matrices_at(&self, pose: &[Frame], fallen: &[Affine3A]) -> Vec<Mat4> {
        (self.joints.iter().zip(&self.matrices))
            .map(|(&node, matrix)| {
                let at = pose[node].inverse();
                let back = Mat4::from_rotation_translation(at.rotation, at.translation);
                Mat4::from(fallen[node]) * back * *matrix
            })
            .collect()
    }

    /// `End::parted` of the half `half` on `side`. The bones of `limb` move the
    /// closed ends `caps`, which come in turn for the two sides. `pose` has the
    /// places of the nodes of the body, and `fallen` where they are after each
    /// piece fell and bent.
    fn parted(
        &self,
        (side, half): (Side, &MeshData),
        (limb, caps): (&Self, &[CapMesh]),
        pose: &[Frame],
        fallen: &[Affine3A],
    ) -> f32 {
        let own = usize::from(side == Side::Pos);
        let ends = limb.matrices_at(pose, fallen);
        let ends: Vec<(Vec3, Vec3)> = (caps.iter().skip(own).step_by(2))
            .flat_map(|cap| {
                let ends = &ends;
                // Where an arm overlaps the trunk, edges lie inside the end, which
                // covers them in every pose. Only its outline has to stay on an
                // edge.
                let outline = (0..cap.positions.len())
                    .filter(|&at| cap.colors[at][0] < ragdoll::slice::CAP_SEAM_RIM_DIST);
                outline.map(move |at| {
                    let (at, joints, weights) =
                        (cap.positions[at], cap.joints[at], cap.weights[at]);
                    let before = limb.posed(at, joints, weights);
                    (before, posed_by(ends, at, joints, weights))
                })
            })
            .collect();
        let matrices = self.matrices_at(pose, fallen);
        (self.edge_points(half).into_iter())
            .filter(|edge| {
                edge.iter().all(|&at| {
                    let before = self.place(half, at);
                    let at = at as usize;
                    let (joints, weights) = (half.joints[at], half.weights[at]);
                    let after = posed_by(&matrices, half.positions[at], joints, weights);
                    let mut near = (ends.iter())
                        .filter(|(end, _)| end.distance(before) < END_NEAR)
                        .peekable();
                    near.peek().is_some() && near.all(|(_, end)| end.distance(after) > END_APART)
                })
            })
            .map(|[a, b]| self.place(half, a).distance(self.place(half, b)))
            .sum()
    }

    /// `Cut::adrift` of the half `half` on `side`. `pose` has the places of the
    /// nodes of the body, and `fallen` where they are after each piece fell.
    fn adrift(&self, side: Side, half: &MeshData, bones: (&[Frame], &[Affine3A])) -> f32 {
        let (pose, fallen) = bones;
        let matrices = self.matrices_at(pose, fallen);
        let points: Vec<(Vec3, bool)> = (0..half.positions.len())
            .map(|at| {
                let (joints, weights) = (half.joints[at], half.weights[at]);
                let place = self.posed(half.positions[at], joints, weights);
                let piece = self.piece(side, joints, weights);
                let wanted = super::apart::fall(side, piece).transform_point3(place);
                let own = posed_by(&matrices, half.positions[at], joints, weights);
                (place, own.distance(wanted) > ADRIFT)
            })
            .collect();
        let loose = |at: u32| half.uvs1.get(at as usize).is_some_and(|own| own[0] > 0.0);
        (half.indices.as_chunks::<3>().0.iter())
            .filter(|corners| corners.iter().all(|&at| !loose(at)))
            .map(|corners| corners.map(|at| points[at as usize]))
            .filter(|corners| corners.iter().any(|(_, is_adrift)| *is_adrift))
            .map(|[a, b, c]| (b.0 - a.0).cross(c.0 - a.0).length() / 2.0)
            .sum()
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

/// Where the point `at` of a skin is that the matrices `matrices` move.
fn posed_by(matrices: &[Mat4], at: [f32; 3], joints: [u16; 4], weights: [f32; 4]) -> Vec3 {
    let mut place = Mat4::ZERO;
    let mut all = 0.0;
    for (joint, weight) in joints.into_iter().zip(weights).filter(|(_, w)| *w > 0.0) {
        place += matrices[usize::from(joint)] * weight;
        all += weight;
    }
    (place * (1.0 / f32::max(all, 1e-6))).transform_point3(at.into())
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
