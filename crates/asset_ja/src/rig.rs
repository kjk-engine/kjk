//! Jedi Academy's humanoid skeleton against KOTOR's: JA clips moved onto a
//! KOTOR skeleton (`retarget`), a JA hilt held in a KOTOR hand
//! (`hilt_in_hand`), and KOTOR meshes skinned to JA's skeleton (`rebind`).
//! These are the pieces behind the three skeleton probes of I10.
//!
//! Spaces. JA model space faces −Y with the model's left at +X (the
//! `_humanoid` base pose: the face bones sit at −Y, `lhumerus` at +X);
//! KOTOR's faces +Y with its right at +X (Carth's eyes at +Y, `rhand` at
//! +X). Both keep Z up, so JA to KOTOR is a half turn about Z (`TURN`).
//!
//! A JA bone's final matrix (see the crate docs) is the model-space change
//! from the base pose: its frame at any moment is final × base pose. So the
//! final's rotation `D` is how far the bone has turned, in model space,
//! since the base pose.
//!
//! A mapped KOTOR node takes the same model-space turn from a rest that is
//! first lined up with its JA bone:
//!
//! `global(t) = TURN · D(t) · TURN⁻¹ · align · rest_global`
//!
//! where `align` is the shortest rotation taking the KOTOR bone's direction
//! (towards the nodes named as its aim) onto the JA bone's base-pose
//! direction, vertical onto the lateral splay of JA's base-pose shin for the
//! feet (JA's base pose splays the legs and soles 15° outward while KOTOR's
//! feet rest flat), and identity for the spine, neck and head. KOTOR's two spine
//! nodes above the pelvis take their turn from JA's spine by height instead
//! (`spans`, `Curve::turn`): its joints sit a joint lower than JA's bones
//! named alike. Unmapped nodes keep
//! their rest rotation under their parent. A node's key is
//! `parent_global⁻¹ · global`. Only the root travels: JA's pelvis movement,
//! scaled by the ratio of pelvis heights.

use std::collections::BTreeMap;

use asset_odyssey::anim::{AnimationIr, NodeTrack};
use asset_odyssey::model::{IDENTITY, Matrix, MeshIr, ModelIr, SkinIr};
use fmt_ja::ghoul2::Gla;
use glam::{Mat3, Quat, Vec3};

use crate::{Bolt, UNIT};

/// JA to KOTOR model space: a half turn about Z.
const TURN: Quat = Quat::from_xyzw(0.0, 0.0, 1.0, 0.0);

/// A JA bone and the KOTOR node that follows it, with the points each
/// bone aims at (averaged) to line the two up.
struct Pair {
    ja: &'static str,
    kotor: &'static str,
    aim: Option<(&'static [&'static str], &'static [&'static str])>,
}

const fn pair(ja: &'static str, kotor: &'static str) -> Pair {
    Pair {
        ja,
        kotor,
        aim: None,
    }
}

const fn aimed(
    ja: &'static str,
    kotor: &'static str,
    ja_aim: &'static [&'static str],
    kotor_aim: &'static [&'static str],
) -> Pair {
    Pair {
        ja,
        kotor,
        aim: Some((ja_aim, kotor_aim)),
    }
}

/// `_humanoid` bones to the KOTOR humanoid skeleton (`p_carthbb` and the
/// player bodies share it). JA's twist helpers (`*X`), fingers, face and
/// tails have no KOTOR node: JA's hands are fists in the base pose and its
/// finger bones barely move, so KOTOR's fingers take a KOTOR hand pose
/// instead (`Options::hold`), and the weapon hand turns to hold the hilt
/// (`Grip`). KOTOR's `rbicepl_g` and `hturn_g` have no JA bone and ride on
/// their parents. The neck maps to `neck_g`, not
/// `necklwr_g`: the head model animates from `neck_g` down, so a turn on
/// `necklwr_g` would move the body's copy but not the head's.
const HUMANOID: &[Pair] = &[
    pair("pelvis", "pelvis_g"),
    pair("upper_lumbar", "torso_g"),
    pair("thoracic", "torsoupr_g"),
    pair("cervical", "neck_g"),
    pair("cranium", "head_g"),
    aimed("rclavical", "rcollar_g", &["rhumerus"], &["rbicep_g"]),
    aimed("rhumerus", "rbicep_g", &["rradius"], &["rforearm_g"]),
    aimed("rradius", "rforearm_g", &["rhand"], &["rhand_g"]),
    aimed(
        "rhand",
        "rhand_g",
        &["r_d2_j1", "r_d4_j1"],
        &["rafngrb_g", "rdfngrb_g"],
    ),
    aimed("lclavical", "lcollar_g", &["lhumerus"], &["lbicep_g"]),
    aimed("lhumerus", "lbicep_g", &["lradius"], &["lforearm_g"]),
    aimed("lradius", "lforearm_g", &["lhand"], &["lhand_g"]),
    aimed(
        "lhand",
        "lhand_g",
        &["l_d2_j1", "l_d4_j1"],
        &["lafngrb_g", "ldfngrb_g"],
    ),
    aimed("rfemurYZ", "rthigh_g", &["rtibia"], &["rshin_g"]),
    aimed("rtibia", "rshin_g", &["rtalus"], &["rfoot_g"]),
    pair("rtalus", "rfoot_g"),
    aimed("lfemurYZ", "lthigh_g", &["ltibia"], &["lshin_g"]),
    aimed("ltibia", "lshin_g", &["ltalus"], &["lfoot_g"]),
    pair("ltalus", "lfoot_g"),
];

#[derive(Debug, Clone, Copy)]
struct Frame {
    rotation: Quat,
    position: Vec3,
}

impl Frame {
    const IDENTITY: Frame = Frame {
        rotation: Quat::IDENTITY,
        position: Vec3::ZERO,
    };

    fn then(self, local: Frame) -> Frame {
        Frame {
            rotation: (self.rotation * local.rotation).normalize(),
            position: self.position + self.rotation * local.position,
        }
    }

    fn inverse(self) -> Frame {
        let rotation = self.rotation.inverse();
        Frame {
            rotation,
            position: -(rotation * self.position),
        }
    }

    fn point(self, p: Vec3) -> Vec3 {
        self.position + self.rotation * p
    }

    fn of(m: &Matrix) -> Frame {
        let column = |c: usize| Vec3::new(m[0][c], m[1][c], m[2][c]).normalize_or_zero();
        Frame {
            rotation: Quat::from_mat3(&Mat3::from_cols(column(0), column(1), column(2)))
                .normalize(),
            position: Vec3::new(m[0][3], m[1][3], m[2][3]),
        }
    }

    fn matrix(self) -> Matrix {
        let r = Mat3::from_quat(self.rotation);
        let mut m = IDENTITY;
        for (row, cells) in m.iter_mut().take(3).enumerate() {
            for (column, cell) in cells.iter_mut().take(3).enumerate() {
                *cell = r.col(column)[row];
            }
            cells[3] = self.position[row];
        }
        m
    }
}

/// JA's skeleton: base-pose positions (metres) and an order with parents
/// first (a GLA can list a bone before its parent).
struct Ja<'a> {
    gla: &'a Gla,
    order: Vec<usize>,
}

impl<'a> Ja<'a> {
    fn new(gla: &'a Gla) -> Ja<'a> {
        let mut order = Vec::with_capacity(gla.bones.len());
        let mut placed = vec![false; gla.bones.len()];
        while order.len() < gla.bones.len() {
            let before = order.len();
            for (bone, info) in gla.bones.iter().enumerate() {
                let ready = usize::try_from(info.parent)
                    .map_or(true, |parent| parent >= placed.len() || placed[parent]);
                if !placed[bone] && ready {
                    placed[bone] = true;
                    order.push(bone);
                }
            }
            if order.len() == before {
                // A cycle: take the rest as listed.
                order.extend((0..placed.len()).filter(|&bone| !placed[bone]));
                break;
            }
        }
        Ja { gla, order }
    }

    fn bone(&self, name: &str) -> Option<usize> {
        self.gla
            .bones
            .iter()
            .position(|bone| bone.name.eq_ignore_ascii_case(name))
    }

    fn base(&self, bone: usize) -> Vec3 {
        let m = &self.gla.bones[bone].base_pose;
        Vec3::new(m[0][3], m[1][3], m[2][3]) * UNIT
    }

    fn base_mean(&self, names: &[&str]) -> Option<Vec3> {
        let points: Option<Vec<Vec3>> = names
            .iter()
            .map(|name| self.bone(name).map(|b| self.base(b)))
            .collect();
        let points = points?;
        Some(points.iter().sum::<Vec3>() / points.len().max(1) as f32)
    }

    /// Every bone's final for bone locals (rotation, position), one per
    /// bone in bone order.
    fn finals_of(&self, locals: &[(Quat, Vec3)]) -> Vec<Frame> {
        let mut finals = vec![Frame::IDENTITY; self.gla.bones.len()];
        for &bone in &self.order {
            let local = locals
                .get(bone)
                .map_or(Frame::IDENTITY, |&(rotation, position)| Frame {
                    rotation: rotation.normalize(),
                    position,
                });
            let parent = usize::try_from(self.gla.bones[bone].parent)
                .ok()
                .filter(|&parent| parent < finals.len());
            finals[bone] = match parent {
                Some(parent) => finals[parent].then(local),
                None => local,
            };
        }
        finals
    }

    /// Every bone's final at key `key` of a clip made by `crate::combo`
    /// (one track per bone, in bone order).
    fn finals(&self, clip: &AnimationIr, key: usize) -> Vec<Frame> {
        let mut finals = vec![Frame::IDENTITY; self.gla.bones.len()];
        for &bone in &self.order {
            let local = clip.tracks.get(bone).map_or(Frame::IDENTITY, |track| {
                let [x, y, z, w] = track
                    .orientations
                    .get(key)
                    .map_or([0.0, 0.0, 0.0, 1.0], |k| k.1);
                Frame {
                    rotation: Quat::from_xyzw(x, y, z, w).normalize(),
                    position: Vec3::from_array(track.positions.get(key).map_or([0.0; 3], |k| k.1)),
                }
            });
            let parent = usize::try_from(self.gla.bones[bone].parent)
                .ok()
                .filter(|&parent| parent < finals.len());
            finals[bone] = match parent {
                Some(parent) => finals[parent].then(local),
                None => local,
            };
        }
        finals
    }
}

/// KOTOR nodes that point at their JA bone's aim instead of turning with
/// it, and the JA bone whose turn gives their roll: the thighs aim at JA's
/// knee and roll with the knee's hinge (the shin). JA's `*femurYZ` bones
/// carry twist about their own axis that the knee and foot do not show
/// (the medium style's attack and transition end poses differ by 160° of
/// thigh twist but 40° at the foot); turning with them would wring the
/// KOTOR thigh mid-blend.
/// JA's feet and KOTOR's, for keeping the supporting foot on the floor.
const FEET: &[(&str, &str)] = &[("ltalus", "lfoot_g"), ("rtalus", "rfoot_g")];

const HINGED: &[(&str, &str)] = &[("rthigh_g", "rtibia"), ("lthigh_g", "ltibia")];

/// JA's spine from the hips up: each joint (the hips' middle, then the
/// lumbar and thoracic joints to the neck) and the bone carrying the stretch
/// above it. KOTOR's spine follows it by height (`Span`).
const JA_SPINE: &[(&[&str], &str)] = &[
    (&["rfemurYZ", "lfemurYZ"], "pelvis"),
    (&["lower_lumbar"], "lower_lumbar"),
    (&["upper_lumbar"], "upper_lumbar"),
    (&["thoracic"], "thoracic"),
    (&["cervical"], "cervical"),
];

/// KOTOR's spine nodes above the pelvis, bottom up, and the node that ends
/// the last one.
const KOTOR_SPINE: (&[&str], &str) = (&["torso_g", "torsoupr_g"], "neck_g");

/// JA's spine as the KOTOR spine follows it: per joint its bones (averaged)
/// and its height along the spine in the base pose (0 at the hips, 1 at the
/// neck), and per stretch between two joints the bone that carries it.
struct Curve {
    joints: Vec<(Vec<usize>, f32)>,
    bones: Vec<usize>,
}

impl Curve {
    fn new(ja: &Ja) -> Option<Curve> {
        let mut joints = Vec::with_capacity(JA_SPINE.len());
        let mut bones = Vec::with_capacity(JA_SPINE.len());
        for &(names, bone) in JA_SPINE {
            let at: Option<Vec<usize>> = names.iter().map(|name| ja.bone(name)).collect();
            let at = at?;
            let z = ja.base_mean(names)?.z;
            joints.push((at, z));
            bones.push(ja.bone(bone)?);
        }
        let (low, high) = (joints.first()?.1, joints.last()?.1);
        if high - low < 0.1 {
            return None;
        }
        for joint in &mut joints {
            joint.1 = (joint.1 - low) / (high - low);
        }
        bones.pop();
        Some(Curve { joints, bones })
    }

    /// Each joint's place (KOTOR model space) in a pose.
    fn points(&self, ja: &Ja, finals: &[Frame]) -> Vec<Vec3> {
        self.joints
            .iter()
            .map(|(bones, _)| {
                bones
                    .iter()
                    .map(|&b| TURN * finals[b].point(ja.base(b)))
                    .sum::<Vec3>()
                    / bones.len() as f32
            })
            .collect()
    }

    /// The place `t` of the way up the spine, between the joints around it.
    fn at(&self, points: &[Vec3], t: f32) -> Vec3 {
        let last = self.joints.len() - 1;
        let i = (1..last)
            .take_while(|&i| self.joints[i].1 <= t)
            .last()
            .unwrap_or(0);
        let (a, b) = (self.joints[i].1, self.joints[i + 1].1);
        let share = ((t - a) / (b - a).max(f32::EPSILON)).clamp(0.0, 1.0);
        points[i].lerp(points[i + 1], share)
    }

    /// How a stretch of the spine has turned from the base pose: the turns
    /// of the JA bones it overlaps, weighed by the overlap, then swung so
    /// the stretch points where JA's curve does over the same heights.
    fn turn(&self, ja: &Ja, finals: &[Frame], span: &Span) -> Quat {
        let mut mixed = Mix::default();
        for (i, &bone) in self.bones.iter().enumerate() {
            let (a, b) = (self.joints[i].1, self.joints[i + 1].1);
            let overlap = span.to.min(b) - span.from.max(a);
            if overlap > 0.0 {
                mixed.add(TURN * finals[bone].rotation * TURN.inverse(), overlap);
            }
        }
        let twist = mixed.quat();
        let points = self.points(ja, finals);
        match (self.at(&points, span.to) - self.at(&points, span.from)).try_normalize() {
            Some(pose) => Quat::from_rotation_arc(twist * span.base, pose) * twist,
            None => twist,
        }
    }
}

/// A weighted mean of turns (each kept on the first one's side).
#[derive(Default)]
struct Mix(Option<Quat>, glam::Vec4);

impl Mix {
    fn add(&mut self, q: Quat, weight: f32) {
        let first = *self.0.get_or_insert(q);
        let q = if first.dot(q) < 0.0 { -q } else { q };
        self.1 += glam::Vec4::from(q) * weight;
    }

    fn quat(&self) -> Quat {
        match self.1.length() > f32::EPSILON {
            true => Quat::from_vec4(self.1.normalize()),
            false => Quat::IDENTITY,
        }
    }
}

/// The heights (0 at the hips, 1 at the neck) a KOTOR spine node spans, and
/// JA's curve's direction over them in the base pose.
#[derive(Clone, Copy)]
struct Span {
    from: f32,
    to: f32,
    base: Vec3,
}

/// How a hinged node is posed: the JA bones it aims at, the JA bone that
/// carries its hinge, and its aim and hinge in JA's base pose (KOTOR space).
#[derive(Clone)]
struct Hinge {
    aim: Vec<usize>,
    hinge: usize,
    bind: Quat,
    bind_hinge: Vec3,
}

/// The rotation whose columns are the aim, the hinge made perpendicular to
/// it, and their cross product.
fn aim_frame(aim: Vec3, hinge: Vec3) -> Quat {
    let hinge = (hinge - aim * hinge.dot(aim)).normalize_or(Vec3::X);
    Quat::from_mat3(&Mat3::from_cols(aim, hinge, aim.cross(hinge))).normalize()
}

/// A KOTOR skeleton's rest pose and how each mapped node lines up with JA.
struct Kotor<'a> {
    ir: &'a ModelIr,
    rest: Vec<Frame>,
    /// Effective world-space bind rotation per node (derived from skinned mesh
    /// `inverse_binds` when weighted on vertices and axial-safe for mapped
    /// children, otherwise `rest[node].rotation`).
    bind_rot: Vec<Quat>,
    local: Vec<Frame>,
    /// Node → (JA bone, align).
    mapped: BTreeMap<usize, (usize, Quat)>,
    /// `mapped` by node, to look a node up without a search.
    mapped_at: Vec<Option<(usize, Quat)>>,
    /// Each hinged node's hinge, by node.
    hinged: Vec<Option<Hinge>>,
    /// JA's spine curve, and by node the span of each KOTOR spine node that
    /// follows it by height.
    spine: Option<(Curve, Vec<Option<Span>>)>,
    /// JA's lengths to KOTOR's (`pelvis_scale`).
    scale: f32,
    /// Its fingers follow a hilt that turns in the hand (`Grip::in_hand`).
    fingers: bool,
}

impl<'a> Kotor<'a> {
    fn new(ir: &'a ModelIr, ja: &Ja) -> Kotor<'a> {
        let rest: Vec<Frame> = ir.nodes.iter().map(|node| Frame::of(&node.world)).collect();
        let local = ir
            .nodes
            .iter()
            .map(|node| {
                let [x, y, z, w] = node.rotation;
                Frame {
                    rotation: Quat::from_xyzw(x, y, z, w).normalize(),
                    position: Vec3::from_array(node.translation),
                }
            })
            .collect();
        let node = |name: &str| {
            ir.nodes
                .iter()
                .position(|node| node.name.eq_ignore_ascii_case(name))
        };
        // The old bodies keep their arms and collars as they always were.
        let new = is_mhr(ir);
        let mut mapped = BTreeMap::new();
        let mut aims: BTreeMap<usize, Vec3> = BTreeMap::new();
        for pair in HUMANOID {
            let (Some(k), Some(b)) = (node(pair.kotor), ja.bone(pair.ja)) else {
                continue;
            };
            let align = pair
                .aim
                .and_then(|(ja_aim, kotor_aim)| {
                    let kotor_points: Option<Vec<Vec3>> = kotor_aim
                        .iter()
                        .map(|name| node(name).map(|n| rest[n].position))
                        .collect();
                    let kotor_points = kotor_points?;
                    let target = kotor_points.iter().sum::<Vec3>() / kotor_points.len() as f32;
                    let from = (target - rest[k].position).try_normalize()?;
                    if new {
                        aims.insert(k, from);
                    }
                    let to = (TURN * (ja.base_mean(ja_aim)? - ja.base(b))).try_normalize()?;
                    Some(Quat::from_rotation_arc(from, to))
                })
                .filter(|q| {
                    !(pair.kotor.ends_with("collar_g")
                        && (off_spine(rest[k].position)
                            || (new && q.angle_between(Quat::IDENTITY) > COLLAR_ALIGN_MAX_RAD)))
                })
                .or_else(|| foot_splay_align(pair.kotor, b, ja))
                .unwrap_or(Quat::IDENTITY);
            mapped.insert(k, (b, align));
        }
        let count = ir.nodes.len();
        let mut hinged = vec![None; count];
        for &(kotor, hinge) in HINGED {
            let found = HUMANOID
                .iter()
                .find(|p| p.kotor.eq_ignore_ascii_case(kotor));
            let (Some(pair), Some(k), Some(hinge)) = (found, node(kotor), ja.bone(hinge)) else {
                continue;
            };
            let (Some((ja_aim, _)), Some(b)) = (pair.aim, ja.bone(pair.ja)) else {
                continue;
            };
            let aim: Option<Vec<usize>> = ja_aim.iter().map(|name| ja.bone(name)).collect();
            let (Some(aim), Some(target)) = (aim, ja.base_mean(ja_aim)) else {
                continue;
            };
            let Some(direction) = (TURN * (target - ja.base(b))).try_normalize() else {
                continue;
            };
            // The knee's hinge in the base pose: sideways (JA's +X, KOTOR's
            // −X after the half turn), square to the thigh.
            let bind_hinge = TURN * Vec3::X;
            hinged[k] = Some(Hinge {
                aim,
                hinge,
                bind: aim_frame(direction, bind_hinge),
                bind_hinge,
            });
        }
        let spine = Curve::new(ja).and_then(|curve| {
            let mut by_node = vec![None; count];
            for (node, span) in spans(&rest, &node, ja, &curve)? {
                by_node[node] = Some(span);
            }
            Some((curve, by_node))
        });
        let mut bind_rot: Vec<Quat> = rest.iter().map(|frame| frame.rotation).collect();
        let mut skinned_rot: Vec<Mix> = (0..ir.nodes.len()).map(|_| Mix::default()).collect();
        for mesh in &ir.meshes {
            let Some(skin) = &mesh.skin else { continue };
            let mut slot_weight = vec![0.0_f32; skin.joints.len()];
            for (joints, weights) in skin.vertex_joints.iter().zip(&skin.vertex_weights) {
                for (&slot, &weight) in joints.iter().zip(weights) {
                    if let Some(total) = slot_weight.get_mut(usize::from(slot)) {
                        *total += weight;
                    }
                }
            }
            let mesh_world = &ir.nodes[mesh.node].world;
            for ((&joint, bind), &weight) in skin
                .joints
                .iter()
                .zip(&skin.inverse_binds)
                .zip(&slot_weight)
            {
                if weight > 1e-4 && joint < skinned_rot.len() {
                    let inv = asset_odyssey::model::invert_rigid(bind);
                    let bind_world = asset_odyssey::model::multiply(mesh_world, &inv);
                    skinned_rot[joint].add(Frame::of(&bind_world).rotation, weight);
                }
            }
        }
        let mut mapped_children: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &child in mapped.keys() {
            if let Some(parent) = ir.nodes[child].parent {
                mapped_children.entry(parent).or_default().push(child);
            }
        }
        for &node in mapped.keys() {
            if skinned_rot[node].0.is_none() {
                continue;
            }
            let q = skinned_rot[node].quat();
            let delta = (q * rest[node].rotation.inverse()).normalize();
            let ok = match aims.get(&node) {
                // `align` lines up the rest pose's direction, so a mesh bound
                // along another one keeps the rest rotation: its bind matrix
                // already turns it onto the rest pose (MHR's arms and hands).
                Some(&dir) => (delta * dir).dot(dir) > BIND_AIM_COS,
                None => mapped_children
                    .get(&node)
                    .into_iter()
                    .flatten()
                    .all(|&child| {
                        match (rest[child].position - rest[node].position).try_normalize() {
                            Some(dir) => (delta * dir).dot(dir) > 0.98,
                            None => true,
                        }
                    }),
            };
            if ok {
                bind_rot[node] = q;
            }
        }
        let mut mapped_at = vec![None; count];
        for (&node, &found) in &mapped {
            mapped_at[node] = Some(found);
        }
        let mut kotor = Kotor {
            ir,
            rest,
            bind_rot,
            local,
            mapped,
            mapped_at,
            hinged,
            spine,
            scale: 1.0,
            fingers: new,
        };
        kotor.scale = pelvis_scale(ja, &kotor);
        kotor
    }

    fn node(&self, name: &str) -> Option<usize> {
        self.ir
            .nodes
            .iter()
            .position(|node| node.name.eq_ignore_ascii_case(name))
    }

    /// What a pose's globals take from JA's bones, by node: the same for
    /// every root travel and every turn laid over the pose, so one pose
    /// works it out once (`regrow`). `hold` is the rotations held on nodes
    /// JA does not move, by node.
    fn plan(
        &self,
        ja: &Ja,
        finals: &[Frame],
        (grips, in_fist): (&[&Grip], f32),
        hold: &[Option<Quat>],
    ) -> Vec<Planned> {
        (0..self.ir.nodes.len())
            .map(|index| {
                let mut local = self.local[index];
                if let Some(rotation) = hold[index] {
                    local.rotation = rotation;
                }
                // A hilt JA's tag bone carries away from its hand (a toss, the
                // protect's orbit, a taunt's flourish) goes with it, scaled.
                let carried = grips
                    .iter()
                    .find(|g| g.weapon == index)
                    .map(|grip| (grip.departure(finals) * self.scale, grip.held(finals)));
                let mapped = self.mapped_at[index].map(|(bone, align)| {
                    let turn = match &self.hinged[index] {
                        // Aimed at the JA aim point, rolled with the hinge bone.
                        Some(hinge) => {
                            let from = finals[bone].point(ja.base(bone));
                            let to = hinge
                                .aim
                                .iter()
                                .map(|&a| finals[a].point(ja.base(a)))
                                .sum::<Vec3>()
                                / hinge.aim.len().max(1) as f32;
                            let hinge_turn = TURN * finals[hinge.hinge].rotation * TURN.inverse();
                            match (TURN * (to - from)).try_normalize() {
                                Some(direction) => {
                                    aim_frame(direction, hinge_turn * hinge.bind_hinge)
                                        * hinge.bind.inverse()
                                }
                                None => TURN * finals[bone].rotation * TURN.inverse(),
                            }
                        }
                        None => match self
                            .spine
                            .as_ref()
                            .and_then(|(curve, spans)| Some((curve, spans[index].as_ref()?)))
                        {
                            Some((curve, span)) => curve.turn(ja, finals, span),
                            None => TURN * finals[bone].rotation * TURN.inverse(),
                        },
                    };
                    (turn * align * self.bind_rot[index]).normalize()
                });
                // Turned so the hilt in its weapon node points as JA's does;
                // as the hilt leaves the hand, the hand goes back to JA's arm.
                // A hilt that is turned round in JA's hand turns in the fist
                // instead (`Grip::fist`). The hand then keeps to JA's arm, and
                // the weapon node takes the rest of the turn under the hand.
                let hand = grips.iter().find(|g| g.hand == index).map(|grip| {
                    let fist = if self.fingers {
                        grip.in_hand(finals)
                    } else {
                        grip.fist(finals, in_fist)
                    };
                    let node = fist.unwrap_or_else(|| grip.held(finals));
                    Gripping {
                        held: (node * self.local[grip.weapon].rotation.inverse()).normalize(),
                        gone: grip.gone(finals),
                        fist: fist.map(|_| (grip.weapon, grip.held(finals))),
                    }
                });
                Planned {
                    local,
                    carried,
                    mapped,
                    hand,
                }
            })
            .collect()
    }

    /// Globals for a pose, worked out in `globals`: mapped nodes turned as
    /// their JA bone's final (`plan`), the rest under their parents, each
    /// node in `turned` turned so, and the root moved by `travel`. Only the
    /// nodes `marked` marks, and the nodes under them, are worked out again.
    /// The others keep what `globals` has, which must be this same pose but
    /// for the marked nodes' turns. Nodes are listed parents first, so the
    /// marks pass down to the children in one pass. The marks are cleared
    /// after.
    fn regrow(
        &self,
        plan: &[Planned],
        (root, travel): (Option<usize>, Vec3),
        turned: &[Option<Quat>],
        marked: &mut [bool],
        globals: &mut [Frame],
    ) {
        // Each weapon node whose hilt has turned in its fist, with the
        // node's turn under its hand.
        let mut fists: Vec<(usize, Quat)> = Vec::new();
        for (index, (node, planned)) in self.ir.nodes.iter().zip(plan).enumerate() {
            marked[index] |= node.parent.is_some_and(|parent| marked[parent]);
            let fist = planned.hand.as_ref().and_then(|hand| hand.fist);
            // A hand left as it was is still worked out as far as its fist,
            // for the weapon node under it.
            if !marked[index] && fist.is_none() {
                continue;
            }
            let parent = node.parent.map_or(Frame::IDENTITY, |p| globals[p]);
            let mut local = planned.local;
            if let Some((away, _)) = planned.carried {
                local.position += parent.rotation.inverse() * away;
            }
            let mut global = parent.then(local);
            if let Some(rotation) = planned.mapped {
                global.rotation = rotation;
            }
            if let Some(hand) = &planned.hand {
                global.rotation = hand.held.slerp(global.rotation, hand.gone).normalize();
                if let Some((weapon, held)) = hand.fist {
                    fists.push((weapon, global.rotation.inverse() * held));
                }
            }
            if !marked[index] {
                continue;
            }
            if let Some(&(_, turn)) = fists.iter().find(|(weapon, _)| *weapon == index) {
                global.rotation = (parent.rotation * turn).normalize();
            }
            if let Some((away, held)) = planned.carried
                && away.length() > 0.0
            {
                global.rotation = held;
            }
            if let Some(rotation) = turned[index] {
                global.rotation = rotation;
            }
            if Some(index) == root {
                global.position += travel;
            }
            globals[index] = global;
        }
        marked.fill(false);
    }

    /// The node that carries root travel: the parent of the node that
    /// follows JA's pelvis.
    fn root(&self, ja: &Ja) -> Option<usize> {
        let pelvis = ja.bone("pelvis")?;
        let (&node, _) = self.mapped.iter().find(|(_, (bone, _))| *bone == pelvis)?;
        self.ir.nodes[node].parent
    }
}

/// One node of a pose before root travel and the turns laid over it
/// (`Kotor::plan`).
struct Planned {
    /// Under its parent: at rest, or as the rig holds it.
    local: Frame,
    /// A weapon node's hilt as JA's tag bone carries it away from its
    /// hand: how far, and its turn then.
    carried: Option<(Vec3, Quat)>,
    /// A mapped node's turn, from its JA bone.
    mapped: Option<Quat>,
    hand: Option<Gripping>,
}

/// A hand that grips a hilt (`Kotor::plan`).
struct Gripping {
    /// The hand's turn with the hilt in it.
    held: Quat,
    /// How far the hilt has left the hand, 0 to 1.
    gone: f32,
    /// The weapon node and the hilt's turn, when the hilt turns in the fist.
    fist: Option<(usize, Quat)>,
}

/// A pose as `Retargeter::frame` works it out: the root's travel, the turns
/// laid over the plan so far (by node), and the globals they make. A turn
/// marks its node, and `update` works out again only the marked nodes and
/// the nodes under them (`Kotor::regrow`).
#[derive(Clone)]
struct Posing {
    travel: Vec3,
    turned: Vec<Option<Quat>>,
    marked: Vec<bool>,
    globals: Vec<Frame>,
}

impl Posing {
    /// The pose `plan` makes with the root moved by `travel` and no turns.
    fn new(k: &Kotor, plan: &[Planned], root: Option<usize>, travel: Vec3) -> Posing {
        let count = plan.len();
        let mut posing = Posing {
            travel,
            turned: vec![None; count],
            marked: vec![true; count],
            globals: vec![Frame::IDENTITY; count],
        };
        posing.update(k, plan, root);
        posing
    }

    fn turn(&mut self, (node, rotation): (usize, Quat)) {
        self.turned[node] = Some(rotation);
        self.marked[node] = true;
    }

    /// The globals worked out again for the turns made since the last
    /// update.
    fn update(&mut self, k: &Kotor, plan: &[Planned], root: Option<usize>) {
        if self.marked.contains(&true) {
            let at = (root, self.travel);
            k.regrow(plan, at, &self.turned, &mut self.marked, &mut self.globals);
        }
    }

    /// The root moved to `travel`. Every node under it (`under`) moves as
    /// far, because the root's travel moves nothing but positions.
    fn move_root(&mut self, travel: Vec3, under: &[bool]) {
        let by = travel - self.travel;
        self.travel = travel;
        for (global, _) in (self.globals.iter_mut().zip(under)).filter(|(_, under)| **under) {
            global.position += by;
        }
    }

    /// Made the same as `other`, keeping its own room.
    fn copy_from(&mut self, other: &Posing) {
        self.travel = other.travel;
        self.turned.copy_from_slice(&other.turned);
        self.marked.copy_from_slice(&other.marked);
        self.globals.copy_from_slice(&other.globals);
    }
}

/// Where each KOTOR spine node sits along its spine (0 at the hips' middle,
/// 1 at the neck), so it follows JA's spine over the same heights: K1's
/// `torso_g` starts where JA's `lower_lumbar` does and `torsoupr_g` where
/// `upper_lumbar` does, so taking the turns of the bones named alike
/// (`upper_lumbar`, `thoracic`) bent each a joint too high and hunched the
/// body. None without the thighs, every spine node or the neck.
fn spans(
    rest: &[Frame],
    node: &dyn Fn(&str) -> Option<usize>,
    ja: &Ja,
    curve: &Curve,
) -> Option<BTreeMap<usize, Span>> {
    let (nodes, end) = KOTOR_SPINE;
    let hips = (rest[node("rthigh_g")?].position.z + rest[node("lthigh_g")?].position.z) / 2.0;
    let neck = rest[node(end)?].position.z;
    if neck - hips < 0.1 {
        return None;
    }
    let height = |z: f32| ((z - hips) / (neck - hips)).clamp(0.0, 1.0);
    let base = curve.points(ja, &vec![Frame::IDENTITY; ja.gla.bones.len()]);
    let mut spans = BTreeMap::new();
    for (i, name) in nodes.iter().enumerate() {
        let n = node(name)?;
        let next = match nodes.get(i + 1) {
            Some(next) => rest[node(next)?].position.z,
            None => neck,
        };
        let (from, to) = (height(rest[n].position.z), height(next));
        let base = (curve.at(&base, to) - curve.at(&base, from)).try_normalize()?;
        spans.insert(n, Span { from, to, base });
    }
    Some(spans)
}

/// The cosine (2.6°) within which a mesh's bind rotation points a bone the way
/// its rest pose does, so that JA's turns may start from the bind rotation. For
/// a new body.
const BIND_AIM_COS: f32 = 0.999;

/// How far from the body's middle (metres, across) a collar may start and
/// still be lined up with JA's clavicle.
const OFF_SPINE: f32 = 0.03;

/// Maximum rest-direction angle (radians) from JA's clavicle before a new
/// body's collar keeps its own rest orientation instead of snapping onto JA's
/// level clavicle (MHR's clavicle runs 33° to the rear). K1's female collar is
/// known by `off_spine`.
const COLLAR_ALIGN_MAX_RAD: f32 = 12.0 * std::f32::consts::PI / 180.0;

/// Whether a collar starts off the spine: K1's female skeleton's (every
/// woman's body, Bastila's too) starts 7.7 cm out and slopes 35° down to
/// the shoulder; JA's clavicle and K1's male collar start on the spine,
/// level. Lined up with JA's, such a collar turns level and lifts the
/// shoulder 3 to 7 cm into the neck, so it keeps its own rest under JA's
/// base pose and takes JA's turns from there.
fn off_spine(rest: Vec3) -> bool {
    rest.x.abs() > OFF_SPINE
}

/// Aligns a flat KOTOR foot (`lfoot_g` / `rfoot_g`) onto JA's base-pose
/// foot tilt before applying JA's pose rotation: JA's base pose splays each
/// leg and boot sole sideways along its shin (15° in `_humanoid.gla`), so
/// every JA standing animation rolls the ankle back ~15° to plant the sole
/// flat. Without matching that lateral base splay, the un-splaying roll
/// tilts KOTOR's already-flat feet onto their outer edges.
fn foot_splay_align(kotor_name: &str, ja_foot: usize, ja: &Ja) -> Option<Quat> {
    if !FEET
        .iter()
        .any(|&(_, foot)| foot.eq_ignore_ascii_case(kotor_name))
    {
        return None;
    }
    let parent = usize::try_from(ja.gla.bones.get(ja_foot)?.parent)
        .ok()
        .filter(|&p| p < ja.gla.bones.len())?;
    let shin_up = ja.base(parent) - ja.base(ja_foot);
    let splayed = Vec3::new(shin_up.x, 0.0, shin_up.z).try_normalize()?;
    if splayed.z <= 0.0 {
        return None;
    }
    Some(Quat::from_rotation_arc(Vec3::Z, TURN * splayed))
}

/// JA's pelvis height over KOTOR's: root travel and grip offsets scale by it.
fn pelvis_scale(ja: &Ja, kotor: &Kotor) -> f32 {
    let ja_pelvis = ja.bone("pelvis").map(|b| ja.base(b).z);
    let kotor_pelvis = kotor.node("pelvis_g").map(|n| kotor.rest[n].position.z);
    match (ja_pelvis, kotor_pelvis) {
        (Some(ja), Some(kotor)) if ja > 0.0 && kotor > 0.0 => kotor / ja,
        _ => 1.0,
    }
}

/// Whether a KOTOR skeleton has every node the humanoid mapping moves
/// below the neck (a body whose head is a model of its own has no neck or
/// head): the bodies JA's animations can drive whole, the player bodies and
/// the full-body humanoids (the Sith soldiers) alike.
pub fn is_humanoid(kotor: &ModelIr) -> bool {
    humanoid_names(kotor.nodes.iter().map(|node| node.name.as_str()))
}

/// `is_humanoid` from a model's node names alone (its MDL's name table,
/// `fmt_odyssey::mdl::Model::node_names`), for what reads no whole model.
pub fn humanoid_names<'a>(names: impl Iterator<Item = &'a str> + Clone) -> bool {
    HUMANOID
        .iter()
        .filter(|pair| !matches!(pair.kotor, "neck_g" | "head_g"))
        .all(|pair| {
            names
                .clone()
                .any(|name| name.eq_ignore_ascii_case(pair.kotor))
        })
}

/// Whether the KOTOR node `name` follows a JA bone of the humanoid map.
/// Every other node rides on its parent.
pub fn mapped_kotor(name: &str) -> bool {
    HUMANOID
        .iter()
        .any(|pair| pair.kotor.eq_ignore_ascii_case(name))
}

/// Which KOTOR nodes follow which JA bones, with each node's alignment in
/// degrees (for the journal).
pub fn mapping(kotor: &ModelIr, gla: &Gla) -> Vec<(String, String, f32)> {
    let ja = Ja::new(gla);
    let k = Kotor::new(kotor, &ja);
    k.mapped
        .iter()
        .map(|(&node, &(bone, align))| {
            (
                gla.bones[bone].name.clone(),
                kotor.nodes[node].name.clone(),
                align.angle_between(Quat::IDENTITY).to_degrees(),
            )
        })
        .collect()
}

/// A JA clip (`crate::combo`, one track per bone) as a clip of the KOTOR
/// model: an orientation track for each mapped node and a position track on
/// the root node, at the JA clip's key times. The root moves by the JA
/// pelvis's travel from its base pose (the clip's floor put at the base
/// pose's, `crate::ORIGIN_HEIGHT`), scaled, then up or down so the foot JA
/// holds lower sits at KOTOR's ankle height plus JA's lift of it (both feet
/// weighed by how low they are, so the correction is smooth).
pub fn retarget(kotor: &ModelIr, gla: &Gla, clip: &AnimationIr) -> AnimationIr {
    retarget_with(kotor, gla, clip, &Options::default())
}

/// Movement style selection for hip-cocking and narrow-stance overlay.
///
/// [`MoveStyle::Auto`] preserves the retail KOTOR `off_spine` skeleton heuristic
/// (bit-identical on retail models); [`MoveStyle::Man`] and [`MoveStyle::Woman`]
/// allow MHR / custom skeletons with shared collar geometry to pick explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MoveStyle {
    #[default]
    Auto,
    Man,
    Woman,
}

/// Per-skeleton collar shrug limits for aim-hold (`hold_collars`) and reach
/// (`reach_collar`), plus an optional vertical shoulder-rise cap (`most_rise_m`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollarLimits {
    /// Maximum collar turn (radians) when shrugging toward an aimed gun hold.
    pub hold_most_rad: f32,
    /// Maximum collar turn (radians) when shrugging toward an out-of-reach target.
    pub reach_most_rad: f32,
    /// Optional cap on upward shoulder-pivot rise (metres, `+Z` in KOTOR space).
    pub most_rise_m: Option<f32>,
}

impl Default for CollarLimits {
    fn default() -> Self {
        Self {
            hold_most_rad: HOLD_COLLAR_MOST,
            reach_most_rad: COLLAR_MOST,
            most_rise_m: None,
        }
    }
}

impl CollarLimits {
    /// Limits tuned for MHR's 17.7 cm clavicle (28.6° anatomical limit -> 25° turn,
    /// 4 cm vertical shoulder rise cap).
    pub const MHR: Self = Self {
        hold_most_rad: 25.0 * std::f32::consts::PI / 180.0,
        reach_most_rad: 25.0 * std::f32::consts::PI / 180.0,
        most_rise_m: Some(0.04),
    };
}

/// The movement style and collar limits a body's own meshes ask for. The MHR
/// bodies are packed under a retail body's name (`p_bastilaba`, `p_carthba`),
/// so they are known by their mesh nodes, and the woman from the man by the
/// underwear's texture. Every other body gets the defaults.
pub fn body_traits(body: &ModelIr) -> (MoveStyle, CollarLimits) {
    if !is_mhr(body) {
        return (MoveStyle::default(), CollarLimits::default());
    }
    let wears = |prefix: &str| {
        body.meshes
            .iter()
            .filter_map(|mesh| mesh.texture.as_deref())
            .any(|texture| starts(texture, prefix))
    };
    let style = if wears("mpfbf_") {
        MoveStyle::Woman
    } else if wears("mpfbm_") {
        MoveStyle::Man
    } else {
        MoveStyle::Auto
    };
    (style, CollarLimits::MHR)
}

/// What the skin meshes of an MHR body are called, up to their variant.
const MHR_BODY_NODE: &str = "mhr_body_";

fn starts(text: &str, with: &str) -> bool {
    text.get(..with.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(with))
}

/// Whether `body` is one of the MHR bodies.
fn is_mhr(body: &ModelIr) -> bool {
    (body.nodes.iter()).any(|node| starts(&node.name, MHR_BODY_NODE))
}

/// A part of the body that may lie or lean on the floor, on JA's body and on
/// KOTOR's: a ball about a point that a bone carries.
#[derive(Debug, Clone, Copy)]
struct Bearer {
    /// JA's bone, the ball's middle in the base pose, and its size (metres).
    ja: (usize, Vec3, f32),
    /// The same of a KOTOR node, in the rest pose.
    kotor: (usize, Vec3, f32),
}

impl Bearer {
    /// The parts of one of the new bodies, but for the feet. Every other body
    /// keeps the height that its feet give it.
    fn all(k: &Kotor, ja: &Ja) -> Vec<Bearer> {
        if !k.fingers {
            return Vec::new();
        }
        let bone = |names: &[&str]| -> Option<Vec3> { ja.base_mean(names) };
        let node = |names: &[&str]| -> Option<Vec3> {
            let places: Option<Vec<Vec3>> = (names.iter())
                .map(|name| k.node(name).map(|n| k.rest[n].position))
                .collect();
            let places = places?;
            Some(places.iter().sum::<Vec3>() / places.len().max(1) as f32)
        };
        // JA's bone, where its ball is and its size, then KOTOR's.
        type Ball<'a> = (&'a str, &'a [&'a str], f32, f32);
        let balls: [(Ball, Ball); 13] = [
            (
                ("cranium", &["cranium"], 0.10, 0.11),
                ("headhook", &["headhook"], 0.10, 0.12),
            ),
            (
                ("thoracic", &["thoracic"], 0.0, 0.11),
                ("torsoupr_g", &["torsoupr_g"], 0.0, 0.11),
            ),
            (
                ("pelvis", &["lfemurYZ", "rfemurYZ"], 0.0, 0.12),
                ("pelvis_g", &["lthigh_g", "rthigh_g"], 0.0, 0.12),
            ),
            (
                ("lhumerus", &["lhumerus"], 0.0, 0.065),
                ("lbicep_g", &["lbicep_g"], 0.0, 0.06),
            ),
            (
                ("rhumerus", &["rhumerus"], 0.0, 0.065),
                ("rbicep_g", &["rbicep_g"], 0.0, 0.06),
            ),
            (
                ("lradius", &["lradius"], 0.0, 0.045),
                ("lforearm_g", &["lforearm_g"], 0.0, 0.045),
            ),
            (
                ("rradius", &["rradius"], 0.0, 0.045),
                ("rforearm_g", &["rforearm_g"], 0.0, 0.045),
            ),
            (
                ("lhand", &["l_d2_j1", "l_d4_j1"], 0.0, 0.025),
                ("lhand_g", &["lafngrb_g", "ldfngrb_g"], 0.0, 0.04),
            ),
            (
                ("rhand", &["r_d2_j1", "r_d4_j1"], 0.0, 0.025),
                ("rhand_g", &["rafngrb_g", "rdfngrb_g"], 0.0, 0.04),
            ),
            (
                ("lhand", &["lhand"], 0.0, 0.03),
                ("lhand_g", &["lhand_g"], 0.0, 0.03),
            ),
            (
                ("rhand", &["rhand"], 0.0, 0.03),
                ("rhand_g", &["rhand_g"], 0.0, 0.03),
            ),
            (
                ("ltibia", &["ltibia"], 0.0, 0.055),
                ("lshin_g", &["lshin_g"], 0.0, 0.055),
            ),
            (
                ("rtibia", &["rtibia"], 0.0, 0.055),
                ("rshin_g", &["rshin_g"], 0.0, 0.055),
            ),
        ];
        (balls.into_iter())
            .filter_map(|((b, from, up, size), (n, to, over, wide))| {
                Some(Bearer {
                    ja: (ja.bone(b)?, bone(from)? + Vec3::Z * up, size),
                    kotor: (k.node(n)?, node(to)? + Vec3::Z * over, wide),
                })
            })
            .collect()
    }

    /// How high JA's part is over the floor, and how far KOTOR's must rise to
    /// be as high.
    fn lift(&self, k: &Kotor, (finals, globals): (&[Frame], &[Frame]), scale: f32) -> (f32, f32) {
        let ((bone, at, size), (node, place, wide)) = (self.ja, self.kotor);
        let lift = (finals[bone].point(at).z + crate::ORIGIN_HEIGHT - size) * scale;
        let now = globals[node].then(k.rest[node].inverse()).point(place).z - wide;
        (lift, lift - now)
    }
}

/// What else a retargeted clip carries.
#[derive(Default)]
pub struct Options<'a> {
    /// Travel over the ground by the clip's seconds, in KOTOR model space
    /// (metres), for clips played on the move.
    pub ground: Option<&'a dyn Fn(f32) -> Vec3>,
    /// Hands holding JA hilts (one per hand).
    pub grips: Vec<&'a Grip>,
    /// The JA body's left hand bolt (`*l_hand`), where JA's left fist
    /// closes: whether a Movie Duels stance has that fist on the right
    /// hand's hilt (`Retargeter::ja_hold`).
    pub off_bolt: Option<Bolt>,
    /// Local rotations held on nodes (x, y, z, w): a KOTOR hand pose for the
    /// fingers.
    pub hold: Vec<(String, [f32; 4])>,
    /// How high the JA body's soles are in the base pose (metres; Kyle's
    /// stand 3.1 units up), so a foot's lift is measured from standing.
    /// KOTOR bodies stand on their origin.
    pub ja_sole: f32,
    /// Movement style override (`Auto` takes the body's own, `body_traits`,
    /// which for a retail body is the `off_spine` detection).
    pub style: MoveStyle,
    /// Per-skeleton collar shrug & vertical rise limits (`Default` takes the
    /// body's own, `body_traits`: retail 40°/45°).
    pub collar_limits: CollarLimits,
    /// Whether a new body's head hook stays at rest, as in play, where the
    /// head look turns the head. Do not drop the hook's track instead: the
    /// neck below it is keyed against the turned hook, and a body that lies
    /// on its head has the height that the turned head gives it (`Bearer`).
    pub still_head: bool,
}

/// `retarget` with `Options`.
pub fn retarget_with(
    kotor: &ModelIr,
    gla: &Gla,
    clip: &AnimationIr,
    options: &Options,
) -> AnimationIr {
    let mut retargeter = Retargeter::new(kotor, gla, options);
    if !options.still_head {
        retargeter = retargeter.with_head();
    }
    let ja = &retargeter.ja;
    let times: Vec<f32> = clip
        .tracks
        .first()
        .map(|track| track.orientations.iter().map(|key| key.0).collect())
        .unwrap_or_else(Vec::new);
    let mut tracks: BTreeMap<usize, NodeTrack> = BTreeMap::new();
    let mut eased = Eased::default();
    for (key, &time) in times.iter().enumerate() {
        let finals = ja.finals(clip, key);
        let ground = options.ground.map_or(Vec3::ZERO, |ground| ground(time));
        let at = (&mut eased, time * 1000.0);
        let (posed, _) = retargeter.frame(&finals, ground, (&[], &[], &[]), at, 0.0);
        for (node, q) in posed.rotations {
            tracks
                .entry(node)
                .or_insert_with(|| track(&kotor.nodes[node].name))
                .orientations
                .push((time, [q.x, q.y, q.z, q.w]));
        }
        for (node, place) in posed.weapons {
            tracks
                .entry(node)
                .or_insert_with(|| track(&kotor.nodes[node].name))
                .positions
                .push((time, place.to_array()));
        }
        if let Some((root, offset)) = posed.root {
            tracks
                .entry(root)
                .or_insert_with(|| track(&kotor.nodes[root].name))
                .positions
                .push((time, offset.to_array()));
        }
    }
    AnimationIr {
        name: clip.name.clone(),
        length: clip.length,
        transition: 0.0,
        root: None,
        tracks: tracks.into_values().collect(),
        settings: Vec::new(),
        events: Vec::new(),
    }
}

/// What JA's own body does at one key of a clip.
#[derive(Debug, Clone, Copy)]
pub struct OwnKey {
    /// Seconds.
    pub time: f32,
    /// `Posed::ja_soles`.
    pub soles: Soles,
    /// `Posed::ja_second`.
    pub second: Option<f32>,
    /// `Posed::ja_fingers`.
    pub fingers: Option<Fingers>,
}

/// What JA's own body does at every key of `clip`. `None` for a skeleton
/// without feet.
pub fn own_keys(
    kotor: &ModelIr,
    gla: &Gla,
    clip: &AnimationIr,
    options: &Options,
) -> Option<Vec<OwnKey>> {
    let retargeter = Retargeter::new(kotor, gla, options);
    (clip.tracks.first()?.orientations.iter().enumerate())
        .map(|(key, &(time, _))| {
            let finals = retargeter.ja.finals(clip, key);
            Some(OwnKey {
                time,
                soles: retargeter.soles(&finals, Vec3::ZERO)?,
                second: retargeter.ja_second(&finals),
                fingers: retargeter.ja_fingers(&finals),
            })
        })
        .collect()
}

/// The points of JA's soles in the base pose, whose lowest one is at `lowest`.
/// That pose splays the legs, and each sole lies across its shin.
fn sole_points(ja: &Ja, lowest: f32) -> Option<[[(usize, Vec3); 8]; 2]> {
    let side =
        |knee: &str, ankle: &str| {
            let (knee, bone) = (ja.bone(knee)?, ja.bone(ankle)?);
            let ankle = ja.base(bone);
            let down = (ankle - ja.base(knee)).with_y(0.0).try_normalize()?;
            // The base pose faces −Y.
            let (ahead, across) = (Vec3::NEG_Y, down.cross(Vec3::NEG_Y));
            let widest = SOLE.iter().fold(0.0f32, |most, p| most.max(p[1]));
            let long = (ankle.z - lowest - widest * across.z.abs()) / down.z.abs().max(0.5);
            Some(SOLE.map(|[before, beside]| {
                (bone, ankle + down * long + ahead * before + across * beside)
            }))
        };
    Some([side("ltibia", "ltalus")?, side("rtibia", "rtalus")?])
}

/// One retargeted moment: each posed node's local rotation, and the root
/// node's key (added, scaled by the model's animation scale, to its rest
/// position as the animator does).
#[derive(Debug, Clone, Default)]
pub struct Posed {
    pub rotations: Vec<(usize, Quat)>,
    pub root: Option<(usize, Vec3)>,
    /// Each gripping hand's weapon node's key, as the root's: none under
    /// the hand, or off it where JA's tag bone carries the hilt away.
    pub weapons: Vec<(usize, Vec3)>,
    /// JA's own joints in `JA_ARMS` order (KOTOR model space, metres, JA's
    /// floor on the model's), for traces beside the drawn arms.
    pub ja_arms: Vec<Vec3>,
    /// The soles of JA's own body, for a KOTOR body to stand where it does.
    pub ja_soles: Option<Soles>,
    /// How much JA's own left hand holds the hilt in the right one (0 to 1).
    /// `None` where that is not known.
    pub ja_second: Option<f32>,
    /// How far JA's own fingers bend. `None` for a skeleton without them.
    pub ja_fingers: Option<Fingers>,
}

/// How far (radians, none for a straight finger) the fingers of a JA body
/// bend at the knuckle and at the middle joint, of the left and the right
/// hand: first the index finger, then the other three, which JA moves as one.
pub type Fingers = [[[f32; 2]; 2]; 2];

/// JA's finger bones, as in `Fingers`: the one from the knuckle and the one
/// from the middle joint.
const FINGERS: [[[&str; 2]; 2]; 2] = [
    [["l_d2_j1", "l_d2_j2"], ["l_d4_j1", "l_d4_j2"]],
    [["r_d2_j1", "r_d2_j2"], ["r_d4_j1", "r_d4_j2"]],
];
/// How far (radians) their middle joints bend in the base pose, measured on
/// Kyle's mesh. No bone marks the tip of a finger.
const MIDDLE_BENDS: [f32; 2] = [0.14, 0.59];

/// One finger of JA's skeleton.
#[derive(Debug, Clone, Copy)]
struct JaFinger {
    /// The hand and the finger's two bones.
    bones: [usize; 3],
    /// What both joints bend about, in the base pose.
    axis: Vec3,
    /// How far they bend there.
    base: [f32; 2],
}

impl JaFinger {
    fn all(ja: &Ja) -> Option<[[JaFinger; 2]; 2]> {
        let side = |hand: &str, fingers: [[&str; 2]; 2]| {
            let hand = ja.bone(hand)?;
            let bones = fingers.map(|f| f.map(|name| ja.bone(name)));
            let [[index, index_middle], [others, others_middle]] = bones;
            let fingers = [[index?, index_middle?], [others?, others_middle?]];
            let knuckles = 0.5 * (ja.base(fingers[0][0]) + ja.base(fingers[1][0]));
            let palm = knuckles - ja.base(hand);
            let one = |[first, second]: [usize; 2], middle: f32| {
                let way = ja.base(second) - ja.base(first);
                Some(JaFinger {
                    bones: [hand, first, second],
                    axis: palm.cross(way).try_normalize()?,
                    base: [palm.angle_between(way), middle],
                })
            };
            Some([
                one(fingers[0], MIDDLE_BENDS[0])?,
                one(fingers[1], MIDDLE_BENDS[1])?,
            ])
        };
        Some([side("lhand", FINGERS[0])?, side("rhand", FINGERS[1])?])
    }

    fn bends(&self, finals: &[Frame]) -> [f32; 2] {
        let [hand, first, second] = self.bones.map(|b| finals[b].rotation);
        let about = |from: Quat, to: Quat| {
            let turn = from.inverse() * to;
            let (sin, cos) = (turn.xyz().dot(self.axis), turn.w);
            2.0 * (sin * cos.signum()).atan2(cos.abs())
        };
        [
            self.base[0] + about(hand, first),
            self.base[1] + about(first, second),
        ]
    }
}

/// The soles of a JA body in the KOTOR model's space, as large as its legs
/// (metres, JA's floor on the model's), left and right: four points of the
/// heel, then four of the ball and the toes.
pub type Soles = [[Vec3; 8]; 2];

/// How far the points of JA's sole are before the ankle and beside it (metres).
const SOLE: [[f32; 2]; 8] = [
    [-0.06, -0.03],
    [-0.06, 0.03],
    [0.02, -0.035],
    [0.02, 0.035],
    [0.11, -0.04],
    [0.11, 0.04],
    [0.17, -0.03],
    [0.17, 0.03],
];

/// JA's arm joints a `Posed` carries: each side's shoulder, elbow and wrist.
pub const JA_ARMS: [&str; 6] = [
    "rhumerus", "rradius", "rhand", "lhumerus", "lradius", "lhand",
];

/// `retarget_with` one moment at a time, for a player animated live: the
/// skeletons are lined up once, then each JA pose (`g2::Player::pose`, one
/// local per GLA bone) becomes a KOTOR pose.
pub struct Retargeter<'a> {
    kotor: &'a ModelIr,
    ja: Ja<'a>,
    k: Kotor<'a>,
    scale: f32,
    pelvis: Option<usize>,
    root: Option<usize>,
    /// The rotations held on nodes JA does not move (`Options::hold`), by
    /// node.
    hold: Vec<Option<Quat>>,
    grips: Vec<&'a Grip>,
    /// JA's left hand bolt: its bone and its frame in the base pose
    /// (`Options::off_bolt`).
    off_bolt: Option<(usize, Frame)>,
    ja_sole: f32,
    arms: Option<AimArms>,
    /// JA's left and right hand bones.
    hands: Option<[usize; 2]>,
    /// JA's `JA_ARMS` bones.
    arm_bones: Vec<usize>,
    /// The points of JA's soles, left and right: the bone that carries each,
    /// and its place in the base pose.
    sole_points: Option<[[(usize, Vec3); 8]; 2]>,
    /// JA's fingers, as in `Fingers`.
    ja_fingers: Option<[[JaFinger; 2]; 2]>,
    /// KOTOR's hip joints (`lthigh_g`, `rthigh_g`): the pelvis's pivot.
    hips: Option<[usize; 2]>,
    /// A woman's body moves as K1's women do (`Woman`).
    woman: Option<Woman>,
    /// A man's body stands square when the caller asks (`Man`,
    /// `Eased::stand_square`).
    man: Option<Man>,
    /// The nodes a man's trunk turns as one when it stands upright
    /// (`Retargeter::squared`): `torso_g` and each node under it that takes
    /// its turn from JA (`Kotor::mapped_at`). The other nodes under it
    /// follow their parents.
    trunk: Vec<usize>,
    /// Each of JA's foot bones with its KOTOR foot node (`FEET`).
    feet: Vec<(usize, usize)>,
    /// The thigh, the shin and the foot over each of `feet`, for a new body:
    /// its two legs are not as long against each other's as JA's when one
    /// kneels, so each foot is set to its own height.
    legs: Vec<[usize; 3]>,
    /// JA's cranium and the head hook of a new body that turns as it
    /// (`with_head`).
    head: Option<(usize, usize)>,
    /// What else may carry a new body on the floor (`Bearer`).
    bearers: Vec<Bearer>,
    /// KOTOR's head hook node (`HEAD_HOOK`).
    head_hook: Option<usize>,
    /// Whether each node is the root or under it: the nodes the root's
    /// travel moves.
    under_root: Vec<bool>,
    /// The nodes every pose sets: the mapped ones, the held ones, and the
    /// nodes the pose takes at rest that carry the others (`carriers`).
    posed_nodes: Vec<usize>,
    /// Per-skeleton collar shrug limits (`Options::collar_limits`).
    collar_limits: CollarLimits,
}

/// The nodes K1's women's style moves (`Retargeter::cocked`,
/// `Retargeter::tucked`). K1 has no female attacks, only a female ready
/// stance, but its women's own clips (`g2r1`, `walk`, `pause1`) against its
/// men's stand with the feet 8 to 10 cm nearer together, the elbows 3 to
/// 5 cm nearer the body, the hips cocked about 8° over the leg that bears
/// the weight, and swinging 16° in the walk (a man's 5°). JA's moves on the
/// female skeleton keep a man's width but for 1 to 2 cm, so a woman's body
/// takes these on top of them, view only.
#[derive(Debug, Clone, Copy)]
struct Woman {
    pelvis: usize,
    /// Left, right: thigh, shin, foot.
    legs: [[usize; 3]; 2],
    /// The spine's line, low to high (`torso_g`, `torsoupr_g`).
    spine: [usize; 2],
}

impl Woman {
    /// Resolves female movement style according to `style`:
    /// - `MoveStyle::Auto`: K1's retail `off_spine` collar heuristic.
    /// - `MoveStyle::Man`: disabled.
    /// - `MoveStyle::Woman`: enabled whenever the leg/spine bones exist.
    fn of(k: &Kotor, style: MoveStyle) -> Option<Woman> {
        match style {
            MoveStyle::Man => return None,
            MoveStyle::Auto => {
                let collar = k.node("lcollar_g")?;
                if !off_spine(k.rest[collar].position) {
                    return None;
                }
            }
            MoveStyle::Woman => {}
        }
        let leg = |s: &str| {
            let [thigh, shin, foot] =
                ["thigh_g", "shin_g", "foot_g"].map(|part| k.node(&format!("{s}{part}")));
            Some([thigh?, shin?, foot?])
        };
        Some(Woman {
            pelvis: k.node("pelvis_g")?,
            legs: [leg("l")?, leg("r")?],
            spine: [k.node("torso_g")?, k.node("torsoupr_g")?],
        })
    }
}

/// The nodes a man's square stance moves (`Retargeter::squared`).
///
/// JA's plain standing pose and its idle (`BOTH_STAND1`,
/// `BOTH_STAND1IDLE1`) put the weight on one leg. On Carth's body the hips'
/// middle stands 7.5 cm to the right of the feet's middle, and the right
/// hip stands 2.5 cm higher than the left. During the idle the hips go as
/// far as 10 cm to the side. That is how K1's women stand, and the player
/// saw a man in the low ready stand like a woman. So while the caller asks
/// for it, a man's body levels its hips, moves them over the middle of its
/// feet and stands its trunk upright from side to side. The feet stay
/// where JA's pose puts them. View only, as the rest.
#[derive(Debug, Clone, Copy)]
struct Man {
    pelvis: usize,
    /// Left, right: thigh, shin, foot.
    legs: [[usize; 3]; 2],
    /// The trunk: the node it turns about (`torso_g`) and the node at its
    /// top (`headhook`, or `torsoupr_g` on a body without one).
    trunk: [usize; 2],
}

impl Man {
    /// K1's male skeleton (its collars start on the spine, `off_spine`).
    fn of(k: &Kotor) -> Option<Man> {
        let collar = k.node("lcollar_g")?;
        if off_spine(k.rest[collar].position) {
            return None;
        }
        let leg = |s: &str| {
            let [thigh, shin, foot] =
                ["thigh_g", "shin_g", "foot_g"].map(|part| k.node(&format!("{s}{part}")));
            Some([thigh?, shin?, foot?])
        };
        let top = k.node(HEAD_HOOK).or_else(|| k.node("torsoupr_g"))?;
        Some(Man {
            pelvis: k.node("pelvis_g")?,
            legs: [leg("l")?, leg("r")?],
            trunk: [k.node("torso_g")?, top],
        })
    }
}

/// `Retargeter::squared`'s pose: the travel that moves the hips over the
/// feet, the pelvis's turn (global), and each leg's foot's place and turn
/// before the move.
struct Squared {
    travel: Vec3,
    pelvis: (usize, Quat),
    feet: [([usize; 3], Frame); 2],
    /// The way across the hips (level) and the share of the square stance
    /// shown, for the trunk's turn after the hips have moved.
    side: Vec3,
    share: f32,
    /// How far the trunk leans forward now (radians, `Posture::lean`).
    lean: f32,
}

/// How long (seconds) a man's body takes to stand square, and to go back
/// to JA's pose (`Retargeter::squared`).
const SQUARE_S: f32 = 0.4;

/// `Retargeter::cocked`'s pose: the travel moving the hips' middle back
/// where it was, the pelvis's turn (global), and each leg's ankle's place.
struct Cock {
    travel: Vec3,
    pelvis: (usize, Quat),
    ankles: [([usize; 3], Vec3); 2],
}

/// The hips' cock over the leg bearing the weight (radians). K1's women
/// cock 8°; that much over JA's moves looked too strong (the owner's call).
const HIP_COCK: f32 = 5.0 * std::f32::consts::PI / 180.0;
/// The roll (radians) the cock stops short of: the nearer JA's own roll is
/// to it, the less of the cock is added, and none past it.
const HIP_MOST: f32 = 12.0 * std::f32::consts::PI / 180.0;
/// How much nearer under the hips (metres) one foot is than the other for
/// the cock to be about three quarters over it. Wide enough that the hips
/// roll across through a whole step, not at the moment the feet pass.
const WEIGHT_SPREAD: f32 = 0.10;
/// How fast the cock follows the weight (1/seconds): it settles on a new
/// side in about a third of a second, so a walk's steps roll the hips over
/// and a run's quicker steps roll them less.
const HIP_FOLLOWS: f32 = 18.0;
/// A gap between two poses (seconds) past which the cock starts afresh.
const HIP_GAP_S: f32 = 0.5;
/// A lifted foot bears less: its height (metres) counts this many times
/// as distance out from under the hips.
const LIFT_WEIGHS: f32 = 3.0;
/// The cock fades out as the lower foot leaves the ground (metres): whole
/// up to the first, none from the second.
const GROUNDED: (f32, f32) = (0.05, 0.15);
/// How far each foot comes in (metres), and at most what share of its
/// distance out from under the hips.
const NARROW: (f32, f32) = (0.035, 0.25);
/// How far each elbow comes in toward the spine (metres), never nearer it
/// than the second.
const ELBOW_IN: (f32, f32) = (0.035, 0.13);
/// The most the arm turns about its shoulder-wrist line to tuck the elbow
/// (radians): past it the forearm's roll against the hand shows.
const ELBOW_TURN_MOST: f32 = 0.35;
/// How fast the tuck follows what each pose wants (1/seconds).
const TUCK_FOLLOWS: f32 = 16.0;
/// A knee this far out of the line from the hip to the ankle has no side of
/// its own yet, and one this far out has (metres).
const KNEE_BENT: (f32, f32) = (0.015, 0.05);
/// A foot that JA lifts less than the first (metres) goes to its own height,
/// and one that it lifts more than the second goes with the body.
const STOOD: (f32, f32) = (0.05, 0.16);

impl<'a> Retargeter<'a> {
    /// `options.ground` is not used: `pose` takes the travel.
    pub fn new(kotor: &'a ModelIr, gla: &'a Gla, options: &Options<'a>) -> Retargeter<'a> {
        let ja = Ja::new(gla);
        let k = Kotor::new(kotor, &ja);
        let scale = k.scale;
        let pelvis = ja.bone("pelvis");
        let root = k.root(&ja);
        let hold: BTreeMap<usize, Quat> = options
            .hold
            .iter()
            .filter_map(|(name, [x, y, z, w])| {
                let node = k.node(name)?;
                (!k.mapped.contains_key(&node))
                    .then(|| (node, Quat::from_xyzw(*x, *y, *z, *w).normalize()))
            })
            .collect();
        let arms = AimArms::of(&k);
        let hands = ja
            .bone("lhand")
            .zip(ja.bone("rhand"))
            .map(<[usize; 2]>::from);
        let arm_bones = JA_ARMS.iter().filter_map(|name| ja.bone(name)).collect();
        let sole_points = sole_points(&ja, options.ja_sole);
        let ja_fingers = JaFinger::all(&ja);
        let hips = k
            .node("lthigh_g")
            .zip(k.node("rthigh_g"))
            .map(<[usize; 2]>::from);
        let (own_style, own_limits) = body_traits(kotor);
        let style = match options.style {
            MoveStyle::Auto => own_style,
            asked => asked,
        };
        let collar_limits = if options.collar_limits == CollarLimits::default() {
            own_limits
        } else {
            options.collar_limits
        };
        let woman = Woman::of(&k, style);
        let man = Man::of(&k);
        let count = kotor.nodes.len();
        let trunk = man.map_or_else(Vec::new, |man| {
            let [torso, _] = man.trunk;
            let under_torso = |node: usize| {
                let mut at = Some(node);
                while let Some(here) = at {
                    if here == torso {
                        return true;
                    }
                    at = kotor.nodes[here].parent;
                }
                false
            };
            (0..count)
                .filter(|&node| node == torso || (k.mapped_at[node].is_some() && under_torso(node)))
                .collect()
        });
        let feet = FEET
            .iter()
            .filter_map(|&(ja_foot, kotor_foot)| Some((ja.bone(ja_foot)?, k.node(kotor_foot)?)))
            .collect();
        let legs = ["l", "r"]
            .into_iter()
            .filter(|_| k.fingers)
            .filter_map(|side| {
                let [thigh, shin, foot] =
                    ["thigh_g", "shin_g", "foot_g"].map(|part| k.node(&format!("{side}{part}")));
                Some([thigh?, shin?, foot?])
            })
            .collect();
        let head_hook = k.node(HEAD_HOOK);
        let mut under_root = vec![false; count];
        for (index, node) in kotor.nodes.iter().enumerate() {
            under_root[index] = Some(index) == root || node.parent.is_some_and(|p| under_root[p]);
        }
        let posed_nodes = (k.mapped.keys())
            .chain(hold.keys())
            .chain(&carriers(&k, &hold))
            .copied()
            .collect();
        let mut held = vec![None; count];
        for (&node, &rotation) in &hold {
            held[node] = Some(rotation);
        }
        Retargeter {
            woman,
            man,
            trunk,
            feet,
            legs,
            head: None,
            bearers: Bearer::all(&k, &ja),
            head_hook,
            under_root,
            posed_nodes,
            hips,
            arms,
            arm_bones,
            sole_points,
            ja_fingers,
            hands,
            kotor,
            ja,
            k,
            scale,
            pelvis,
            root,
            hold: held,
            grips: options.grips.clone(),
            off_bolt: options
                .off_bolt
                .as_ref()
                .filter(|bolt| bolt.bone < gla.bones.len())
                .map(|bolt| (bolt.bone, Frame::of(&bolt.matrix))),
            ja_sole: options.ja_sole,
            collar_limits,
        }
    }

    /// A new body's head turns as JA's does, by its hook. For a clip that is
    /// played as it is. In play the head look turns the head.
    fn with_head(mut self) -> Self {
        let head = self.ja.bone("cranium").zip(self.head_hook);
        self.head = head.filter(|_| self.k.fingers && self.k.node("head_g").is_none());
        self.posed_nodes.extend(self.head.map(|(_, hook)| hook));
        self
    }

    /// How near JA's pose (`finals`) brings its hands (0 to 1): all the
    /// way with them `TWO_HANDED.0` apart or nearer, none from
    /// `TWO_HANDED.1`.
    fn off_hand(&self, finals: &[Frame]) -> Option<f32> {
        let (near, far) = TWO_HANDED;
        Some(smooth(far, near, self.apart(finals)?))
    }

    /// How far apart (metres) JA's pose (`finals`) has its hands.
    fn apart(&self, finals: &[Frame]) -> Option<f32> {
        let [left, right] = self.hands?;
        let at = |bone: usize| finals[bone].point(self.ja.base(bone));
        Some(at(left).distance(at(right)))
    }

    /// How much (0 to 1) JA's own pose (`finals`) has its left fist on the
    /// hilt that `grip`'s hand holds: the left hand bolt near the hilt's
    /// line (`ON_HILT`) and a hilt hung there running the same way
    /// (`ALONG_HILT`), whether above the right fist or below it. None
    /// without JA's left hand bolt.
    fn ja_hold(&self, finals: &[Frame], grip: &Grip) -> Option<f32> {
        let (bone, bolt) = self.off_bolt?;
        let right = TURN * finals[grip.bone].point(grip.bolt_at);
        let left = TURN * finals[bone].point(bolt.position);
        let up = grip.held(finals) * Vec3::Z;
        let left_up = TURN * finals[bone].rotation * bolt.rotation * grip.hilt.inverse() * Vec3::Z;
        let off = left - right;
        let from_line = (off - up * off.dot(up)).length();
        Some(
            smooth(ON_HILT.1, ON_HILT.0, from_line)
                * smooth(ALONG_HILT.0, ALONG_HILT.1, left_up.dot(up)),
        )
    }

    /// How much (0 to 1) JA's own pose (`finals`) has its left hand round a
    /// lone hilt in the right one: near its line (`HOLDS`), not far along it
    /// (`HOLDS_BY`, a staff's handle being longer) and turned along it, either
    /// way round. `None` without JA's left hand bolt.
    fn ja_second(&self, finals: &[Frame]) -> Option<f32> {
        let [grip] = self.grips.as_slice() else {
            return None;
        };
        let (bone, bolt) = self.off_bolt?;
        let off = finals[bone].point(bolt.position) - finals[grip.bone].point(grip.bolt_at);
        let off = TURN * off;
        let up = grip.held(finals) * Vec3::Z;
        let left_up = TURN * finals[bone].rotation * bolt.rotation * grip.hilt.inverse() * Vec3::Z;
        let along = off.dot(up);
        let by = HOLDS_BY[usize::from(grip.staff)];
        // A blade that stabs down comes out under the little finger.
        let same = left_up.dot(up).abs();
        Some(
            smooth(HOLDS.1, HOLDS.0, (off - up * along).length())
                * smooth(by.1, by.0, along.abs())
                * smooth(HOLDS_WAY.0, HOLDS_WAY.1, same),
        )
    }

    /// How far JA's own fingers bend, for `Posed::ja_fingers`.
    fn ja_fingers(&self, finals: &[Frame]) -> Option<Fingers> {
        let fingers = self.ja_fingers.as_ref()?;
        Some(fingers.map(|side| side.map(|finger| finger.bends(finals))))
    }

    /// The left arm's turns (globals) putting its wrist where JA's is from
    /// the right wrist, as far as JA's hands are together (`off_hand`).
    fn spaced(&self, finals: &[Frame], globals: &[Frame]) -> BTreeMap<usize, Quat> {
        let (Some(arms), Some([left, right]), Some(near)) =
            (self.arms, self.hands, self.off_hand(finals))
        else {
            return BTreeMap::new();
        };
        let Some(([upper, fore, hand], _)) = arms.left.filter(|_| near > 0.0) else {
            return BTreeMap::new();
        };
        let at = |b: usize| TURN * finals[b].point(self.ja.base(b));
        let wrist = globals[hand].position;
        let wanted = globals[arms.right[2]].position + (at(left) - at(right));
        bend(globals, [upper, fore], wrist, wrist.lerp(wanted, near))
            .map_or_else(BTreeMap::new, BTreeMap::from)
    }

    /// A woman's hips cocked over the leg that bears the weight (`HIP_COCK`)
    /// about their middle, and where each leg then bends its ankle: where
    /// it was but nearer the other (`NARROW`). The weight is on the foot
    /// nearer under the hips and lower; standing it cocks the hips, walking
    /// it swings them as the weight changes feet. The cock follows the
    /// weight over time (`Followed`), so it never jumps from side to side.
    fn cocked(
        &self,
        globals: &[Frame],
        (travel, ground): (Vec3, Vec3),
        (hips, ms): (&mut Followed, f32),
    ) -> Option<Cock> {
        let woman = self.woman.filter(|_| !audit_off("female"))?;
        let [left, right] = woman.legs;
        let hip = |leg: [usize; 3]| globals[leg[0]].position;
        let ankle = |leg: [usize; 3]| globals[leg[2]].position;
        let middle = (hip(left) + hip(right)) / 2.0;
        let across = hip(right) - hip(left);
        let side = across.with_z(0.0).try_normalize()?;
        let out = |leg: [usize; 3], way: f32| way * (ankle(leg) - middle).dot(side);
        let lift =
            |leg: [usize; 3]| (ankle(leg).z - self.k.rest[leg[2]].position.z - ground.z).max(0.0);
        let bears = |leg: [usize; 3], way: f32| out(leg, way).max(0.0) + LIFT_WEIGHS * lift(leg);
        // Above 0: the right foot bears the weight, its hip goes up.
        let weight = ((bears(left, -1.0) - bears(right, 1.0)) / WEIGHT_SPREAD).tanh();
        let grounded = smooth(GROUNDED.1, GROUNDED.0, lift(left).min(lift(right)));
        let roll = (across.z / across.length().max(f32::EPSILON))
            .clamp(-1.0, 1.0)
            .asin();
        // The cock slows as the roll nears `HIP_MOST` and never passes it.
        let cock = hips.follow(HIP_COCK * weight * grounded, ms, HIP_FOLLOWS);
        let room = (HIP_MOST - roll * cock.signum()).max(0.0);
        let added = if room > 0.0 {
            cock.signum() * room * (cock.abs() / room).tanh()
        } else {
            0.0
        };
        let turn = Quat::from_axis_angle(side.cross(Vec3::Z), added);
        let pelvis = globals[woman.pelvis].position;
        let moved = travel + middle + turn * (pelvis - middle) - pelvis;
        let ankles = [(left, -1.0), (right, 1.0)].map(|(leg, way)| {
            let narrow = (out(leg, way) * NARROW.1).clamp(0.0, NARROW.0);
            (leg, ankle(leg) - side * way * narrow)
        });
        Some(Cock {
            travel: moved,
            pelvis: (
                woman.pelvis,
                (turn * globals[woman.pelvis].rotation).normalize(),
            ),
            ankles,
        })
    }

    /// A man's stance squared (`Man`), by the share `square` has eased to
    /// at `ms`: the hips levelled about their middle and moved across over
    /// the middle of the feet. The travel, the pelvis's turn (global), and
    /// each foot as it stood before. None for a body that is not a man's,
    /// or while the stance is not asked for and has eased out.
    fn squared(
        &self,
        globals: &[Frame],
        travel: Vec3,
        (square, ms): (&mut Square, f32),
    ) -> Option<Squared> {
        let man = self.man.filter(|_| !audit_off("square"))?;
        let (share, lean, sink) = square.follow(ms);
        if share <= 0.0 {
            return None;
        }
        let [left, right] = man.legs;
        let hip = |leg: [usize; 3]| globals[leg[0]].position;
        let ankle = |leg: [usize; 3]| globals[leg[2]].position;
        let middle = (hip(left) + hip(right)) / 2.0;
        let across = hip(right) - hip(left);
        let side = across.with_z(0.0).try_normalize()?;
        // Above 0: the right hip stands higher. A turn about this axis by
        // a positive angle raises the right hip.
        let roll = (across.z / across.length().max(f32::EPSILON))
            .clamp(-1.0, 1.0)
            .asin();
        let level = Quat::from_axis_angle(side.cross(Vec3::Z), -roll * share);
        let feet = (ankle(left) + ankle(right)) / 2.0;
        let shift = side * (feet - middle).dot(side) * share;
        let pelvis = globals[man.pelvis].position;
        // The hips sink as the knees bend, and go back as they sink
        // (`Posture::sink`, `SIT_BACK`).
        let ahead = Vec3::Z.cross(side);
        let sat = Vec3::Z * sink + ahead * (sink * SIT_BACK);
        let moved = travel + middle + level * (pelvis - middle) - pelvis + shift - sat;
        Some(Squared {
            travel: moved,
            pelvis: (
                man.pelvis,
                (level * globals[man.pelvis].rotation).normalize(),
            ),
            feet: [left, right].map(|leg| (leg, globals[leg[2]])),
            side,
            share,
            lean,
        })
    }

    /// The turn (global, about `torso_g`) that stands a man's trunk
    /// upright from side to side by `share`, and then leans it `forward`
    /// (radians) about the line across the hips. The first turn takes the
    /// line from `torso_g` to the top of the trunk about the way ahead
    /// until it has no lean across `side`.
    fn trunk_upright(
        &self,
        globals: &[Frame],
        side: Vec3,
        (share, forward): (f32, f32),
    ) -> Option<Quat> {
        let [torso, top] = self.man?.trunk;
        let line = globals[top].position - globals[torso].position;
        let lean = line.dot(side);
        let rest = (line - side * lean).length();
        if rest < 1e-3 {
            return None;
        }
        // A positive angle about this axis tips the top toward the left.
        let upright = Quat::from_axis_angle(side.cross(Vec3::Z), lean.atan2(rest) * share);
        // A negative angle about the way to the right tips the top forward.
        let leant = Quat::from_axis_angle(side, -forward);
        Some(leant * upright)
    }

    /// A woman's elbows turned in toward the spine (`ELBOW_IN`) about each
    /// arm's shoulder-wrist line, so the wrist and the hand stay: the arms'
    /// turns (globals). On a new body they follow what the pose wants over
    /// time, because an arm that straightens or passes the spine changes it all
    /// at once.
    fn tucked(
        &self,
        globals: &[Frame],
        (turns, ms): (&mut [Followed; 2], f32),
    ) -> Vec<(usize, Quat)> {
        let woman = self.woman.filter(|_| !audit_off("female"));
        let (Some(woman), Some(arms)) = (woman, self.arms) else {
            return Vec::new();
        };
        let [low, high] = woman.spine.map(|n| globals[n].position);
        let Some(spine) = (high - low).try_normalize() else {
            return Vec::new();
        };
        [Some(arms.right), arms.left.map(|(left, _)| left)]
            .into_iter()
            .zip(turns)
            .filter_map(|(arm, turned)| Some((arm?, turned)))
            .filter_map(|([upper, fore, hand], turned)| {
                let (shoulder, elbow) = (globals[upper].position, globals[fore].position);
                let line = (globals[hand].position - shoulder).try_normalize()?;
                let square = |v: Vec3| v - line * v.dot(line);
                let bent = square(elbow - shoulder);
                let inward = low + spine * (elbow - low).dot(spine) - elbow;
                let toward = square(inward);
                let reach = bent.length().max(1e-3);
                let along = toward.length().max(1e-3);
                let cos = bent.dot(toward) / (reach * along);
                let apart = line.dot(bent.cross(toward)).atan2(bent.dot(toward));
                // Faded as the arm straightens (no elbow to tuck) and as the
                // elbow points away from the spine (which way is in flips).
                let wanted = (inward.length() - ELBOW_IN.1).clamp(0.0, ELBOW_IN.0)
                    * smooth(0.01, 0.05, reach)
                    * smooth(-0.9, -0.3, cos);
                let step = (wanted / reach).min(apart.abs()).min(ELBOW_TURN_MOST);
                let step = step * apart.signum();
                let step = if self.k.fingers {
                    turned.follow(step, ms, TUCK_FOLLOWS)
                } else {
                    step
                };
                if step.abs() < 1e-4 {
                    return None;
                }
                let turn = Quat::from_axis_angle(line, step);
                Some([
                    (upper, (turn * globals[upper].rotation).normalize()),
                    (fore, (turn * globals[fore].rotation).normalize()),
                ])
            })
            .flatten()
            .collect()
    }

    /// The KOTOR model's node names, in its order.
    pub fn node_names(&self) -> Vec<&str> {
        self.kotor.nodes.iter().map(|n| n.name.as_str()).collect()
    }

    /// A JA pose (bone locals: rotation, position in metres) with the
    /// model moved by `ground` (KOTOR model space, metres), each gripping
    /// hand in `reach` reaching for its blade (`Reach`), each gun held by
    /// its arm's aim in `aims` (`Aim`), and the left hand on a lone hilt and a
    /// woman's hips as `eased` has them, eased at `ms` (`Eased`). `in_fist` (0 to 1) is
    /// how much a hilt that JA's tag bone turns round in JA's hand turns in
    /// the KOTOR fist (`Grip::fist`). At 0 the hand always turns with the
    /// hilt. Each hand in `touches` is pulled last onto its place
    /// (`Touch`).
    pub fn pose(
        &self,
        locals: &[(Quat, Vec3)],
        ground: Vec3,
        (reach, aim, touches): (&[Reach], &[Aim], &[Touch]),
        eased: (&mut Eased, f32),
        in_fist: f32,
    ) -> Posed {
        let finals = self.ja.finals_of(locals);
        self.frame(&finals, ground, (reach, aim, touches), eased, in_fist)
            .0
    }

    /// Where JA's own soles are, for `Posed::ja_soles`.
    fn soles(&self, finals: &[Frame], ground: Vec3) -> Option<Soles> {
        let floor = Vec3::Z * crate::ORIGIN_HEIGHT;
        let place = |(bone, at): (usize, Vec3)| {
            TURN * (finals[bone].point(at) + floor) * self.scale + ground
        };
        Some(self.sole_points?.map(|side| side.map(place)))
    }

    /// The body's scale against JA's (`pelvis_scale`): how far its root
    /// travels, and how far its hands reach, for each metre of JA's.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Where the KOTOR nodes `names` stand (model space, metres) at key
    /// `key` of `clip` (a `crate::combo` clip), each hand in `touches`
    /// pulled onto its place: what the view draws for that key, for
    /// measuring a touch (`game::grapple_view`).
    pub fn touched(
        &self,
        clip: &AnimationIr,
        key: usize,
        touches: &[Touch],
        names: &[&str],
    ) -> Vec<Vec3> {
        let finals = self.ja.finals(clip, key);
        let mut eased = Eased::default();
        let (_, globals) = self.frame(
            &finals,
            Vec3::ZERO,
            (&[], &[], touches),
            (&mut eased, 0.0),
            0.0,
        );
        names
            .iter()
            .filter_map(|name| Some(globals[self.k.node(name)?].position))
            .collect()
    }

    /// The support hand put back on a lone right gun after other turns
    /// moved the gun (`Aim::support`): the turns (globals, in the order a
    /// parent comes before its children) of the left arm, hand and fingers
    /// on the body whose nodes stand at `globals` (position, rotation, in
    /// the model's space), its fingers already closed round the gun. None
    /// without a support hand.
    ///
    /// The hand takes the gun at the place the last pose found
    /// (`eased`, `SupportPlace`), so it does not slide along the gun as
    /// those turns move it.
    pub fn regrip(&self, globals: &[(Vec3, Quat)], aim: &Aim, eased: &Eased) -> Vec<(usize, Quat)> {
        let keeps = 1.0 - aim.support_free.clamp(0.0, 1.0);
        if keeps <= 0.0 {
            return Vec::new();
        }
        let (Some(arms), Some(support)) = (&self.arms, aim.support) else {
            return Vec::new();
        };
        let Some(left) = arms.left.filter(|_| aim.side == Side::Right) else {
            return Vec::new();
        };
        let frames: Vec<Frame> = (globals.iter())
            .map(|&(position, rotation)| Frame { rotation, position })
            .collect();
        if frames.len() < self.kotor.nodes.len() {
            return Vec::new();
        }
        let support = carried_support((aim, support), eased.support.back);
        let mut turns = support_turns(&frames, arms, left, (aim, support), false);
        if keeps < 1.0 {
            for (node, turn) in &mut turns {
                *turn = frames[*node].rotation.slerp(*turn, keeps).normalize();
            }
        }
        turns
    }

    fn frame(
        &self,
        finals: &[Frame],
        ground: Vec3,
        (reach, aims, touches): (&[Reach], &[Aim], &[Touch]),
        (eased, ms): (&mut Eased, f32),
        in_fist: f32,
    ) -> (Posed, Vec<Frame>) {
        let (ja, k, kotor) = (&self.ja, &self.k, self.kotor);
        let (scale, root) = (self.scale, self.root);
        let grips = self.grips.as_slice();
        let under = self.under_root.as_slice();
        // Clips stand the model on a floor `ORIGIN_HEIGHT` below its origin;
        // the base pose stands on the origin.
        let travel = self.pelvis.map_or(Vec3::ZERO, |b| {
            let floor = Vec3::Z * crate::ORIGIN_HEIGHT;
            TURN * (finals[b].point(ja.base(b)) + floor - ja.base(b)) * scale
        }) + ground;
        let plan = k.plan(ja, finals, (grips, in_fist), &self.hold);
        let update = |posing: &mut Posing| posing.update(k, &plan, root);
        let mut posing = Posing::new(k, &plan, root, travel);
        if let Some((cranium, hook)) = self.head {
            let turn = TURN * finals[cranium].rotation * TURN.inverse();
            posing.turn((hook, (turn * k.rest[hook].rotation).normalize()));
            update(&mut posing);
        }
        // JA's pelvis turns about the hip joints; KOTOR's `pelvis_g` sits 13
        // (a woman's) to 19 cm (a man's) above them, so the same tilt swings
        // KOTOR's hips, and the feet, sideways. The root moves across so the
        // hips' middle goes where JA's travel puts the pelvis.
        if let Some([left, right]) = self.hips {
            let globals = &posing.globals;
            let rest = (k.rest[left].position + k.rest[right].position) / 2.0;
            let now = (globals[left].position + globals[right].position) / 2.0;
            let off = rest + posing.travel - now;
            posing.move_root(posing.travel + Vec3::new(off.x, off.y, 0.0), under);
        }
        // Keep the supporting foot at KOTOR's ankle height plus JA's lift
        // of it, scaled: the legs' proportions differ, so scaled pelvis travel
        // alone sinks or floats the feet. The feet share the correction by
        // how low JA holds each (a soft minimum over 3 cm), so it glides
        // rather than jumps when the weight changes feet.
        // Off the ground (a jump), the feet are held that much higher: JA's
        // clips jump in place.
        let height = ground.z;
        let feet: Vec<(f32, f32)> = (self.feet.iter())
            .map(|&(b, n)| {
                let standing = ja.base(b).z - self.ja_sole;
                let lift =
                    (finals[b].point(ja.base(b)).z + crate::ORIGIN_HEIGHT - standing) * scale;
                let wanted = k.rest[n].position.z + lift + height;
                (lift, wanted - posing.globals[n].position.z)
            })
            .chain((self.bearers.iter()).map(|bearer| {
                let (lift, rise) = bearer.lift(k, (finals, &posing.globals), scale);
                (lift, rise + height)
            }))
            .collect();
        if let Some(low) = feet.iter().map(|f| f.0).reduce(f32::min) {
            let weights: Vec<f32> = feet.iter().map(|f| (-(f.0 - low) / 0.03).exp()).collect();
            let total: f32 = weights.iter().sum();
            let dz = feet.iter().zip(&weights).map(|(f, w)| f.1 * w).sum::<f32>() / total;
            if dz.abs() > 1e-5 {
                posing.move_root(posing.travel + Vec3::Z * dz, under);
            }
        }
        // A woman's hips cock over the leg bearing the weight, the feet a
        // little nearer together.
        if let Some(Cock {
            travel: moved,
            pelvis,
            ankles,
        }) = self.cocked(
            &posing.globals,
            (posing.travel, ground),
            (&mut eased.hips, ms),
        ) {
            posing.move_root(moved, under);
            posing.turn(pelvis);
            update(&mut posing);
            let globals = &posing.globals;
            let bent: Vec<(usize, Quat)> = (ankles.into_iter())
                .filter_map(|([thigh, shin, foot], wanted)| {
                    let [hip, knee, ankle] = [thigh, shin, foot].map(|n| globals[n].position);
                    // The knee of a new body's nearly straight leg points
                    // where its thigh has its front.
                    let ahead =
                        globals[thigh].rotation * k.rest[thigh].rotation.inverse() * Vec3::Y;
                    let bent = from_segment(knee, hip, ankle);
                    let pole = (ahead, smooth(KNEE_BENT.1, KNEE_BENT.0, bent));
                    if !k.fingers {
                        return bend(globals, [thigh, shin], ankle, wanted);
                    }
                    bend_toward(globals, [thigh, shin], (ankle, wanted), (ahead, Some(pole)))
                })
                .flatten()
                .collect();
            for turn in bent {
                posing.turn(turn);
            }
            update(&mut posing);
        }
        // The root's height suits both feet only when the legs are alike
        // bent. A new body's foot that JA has near the floor goes to its own
        // height.
        let stood: Vec<(usize, Quat)> = (self.legs.iter())
            .filter_map(|&[thigh, shin, foot]| {
                let &(b, _) = self.feet.iter().find(|&&(_, n)| n == foot)?;
                let standing = ja.base(b).z - self.ja_sole;
                let lift =
                    (finals[b].point(ja.base(b)).z + crate::ORIGIN_HEIGHT - standing) * scale;
                let globals = &posing.globals;
                let ankle = globals[foot].position;
                let off = k.rest[foot].position.z + lift + height - ankle.z;
                let share = smooth(STOOD.1, STOOD.0, lift);
                let ahead = globals[thigh].rotation * k.rest[thigh].rotation.inverse() * Vec3::Y;
                let wanted = ankle + Vec3::Z * off * share;
                (share * off.abs() > 1e-4)
                    .then(|| bend_toward(globals, [thigh, shin], (ankle, wanted), (ahead, None)))?
            })
            .flatten()
            .collect();
        for turn in stood {
            posing.turn(turn);
        }
        update(&mut posing);
        // A man's hips stand level over the middle of his feet and his
        // trunk upright, while the caller asks (`Man`). Each leg then bends
        // so its foot stays where it stood, turned as it was.
        if let Some(Squared {
            travel: moved,
            pelvis,
            feet,
            side,
            share,
            lean,
        }) = self.squared(&posing.globals, posing.travel, (&mut eased.square, ms))
        {
            posing.move_root(moved, under);
            posing.turn(pelvis);
            update(&mut posing);
            // The trunk turns as one, about `torso_g`: each node that takes
            // its turn from JA turns as far, and the others follow.
            if let Some(turn) = self.trunk_upright(&posing.globals, side, (share, lean)) {
                for &node in &self.trunk {
                    let turned = (turn * posing.globals[node].rotation).normalize();
                    posing.turn((node, turned));
                }
                update(&mut posing);
            }
            let globals = &posing.globals;
            // A knee bends forward: the way ahead is square to the hips'
            // line.
            let ahead = Vec3::Z.cross(side);
            let bent: Vec<(usize, Quat)> = (feet.iter())
                .filter_map(|&([thigh, shin, foot], stood)| {
                    bend_toward(
                        globals,
                        [thigh, shin],
                        (globals[foot].position, stood.position),
                        (ahead, None),
                    )
                })
                .flatten()
                .collect();
            for turn in bent {
                posing.turn(turn);
            }
            update(&mut posing);
            for ([_, _, foot], stood) in feet {
                posing.turn((foot, stood.rotation));
            }
            update(&mut posing);
        }
        // With JA's hands together (a two-handed hold), the left wrist keeps
        // JA's own spacing from the right one, not the spacing KOTOR's longer
        // arms or a woman's collars give it.
        for turn in self.spaced(finals, &posing.globals) {
            posing.turn(turn);
        }
        update(&mut posing);
        // Only clone `Posing` and run blade reach/off-hand-hold when grips or
        // reaches exist; unarmed and gun-wielding characters skip the clone
        // and reset gait state cleanly.
        if reach.is_empty() && grips.is_empty() {
            for slot in &mut eased.gait {
                *slot = GaitHand::default();
            }
            let _ = eased.off_hand.ease(0.0, ms);
        } else {
            let as_ja = posing.clone();
            // A blade held before the eyes it is looked through goes from one
            // gait's place to the next over a blend (`GaitHand`). Inactive gait
            // slots reset so toggling 1P/3P or swapping weapons starts fresh.
            let mut gait_active = [false; 2];
            let has_gait = !audit_off("gait") && reach.iter().any(|r| r.gait.is_some());
            let blended: std::borrow::Cow<'_, [Reach]> = if has_gait {
                std::borrow::Cow::Owned(
                    reach
                        .iter()
                        .map(|reach| match (reach.gait, grips.get(reach.grip)) {
                            (Some(view), Some(grip)) if reach.grip < 2 => {
                                gait_active[reach.grip] = true;
                                eased.gait[reach.grip].through(&as_ja.globals, grip, reach, &view)
                            }
                            _ => *reach,
                        })
                        .collect(),
                )
            } else {
                std::borrow::Cow::Borrowed(reach)
            };
            for (slot, active) in eased.gait.iter_mut().zip(gait_active) {
                if !active {
                    *slot = GaitHand::default();
                }
            }
            let reach = blended.as_ref();
            if !reach.is_empty() {
                // The pose with each reach that carries the left hand
                // (`Reach::carries`) taken `scale` of its way and turn, put in `into`.
                let reached = |scale: f32, into: &mut Posing| {
                    into.copy_from(&as_ja);
                    let reaches = reach
                        .iter()
                        .filter_map(|reach| Some((grips.get(reach.grip)?, reach)));
                    for (grip, reach) in reaches {
                        let scale = if reach.carries { scale } else { 1.0 };
                        let scaled = Reach {
                            share: reach.share * scale,
                            leash: reach.leash / scale.max(1e-3),
                            turn: reach.turn * scale,
                            ..*reach
                        };
                        for turn in reach_turns(&as_ja.globals, grip, &scaled) {
                            into.turn(turn);
                        }
                    }
                    update(into);
                };
                reached(1.0, &mut posing);
                // A reach that carries the left hand stops short where its blade
                // would come nearer the head than `HEAD_CLEAR`, and nearer than the
                // pose before the reach has it: the KOTOR head stands higher than
                // JA's, where the sim's blade is held.
                let clearance =
                    |globals: &[Frame]| head_clearance(globals, self.head_hook, grips, reach);
                if let Some(least) = clearance(&as_ja.globals).map(|before| before.min(HEAD_CLEAR))
                    && clearance(&posing.globals).is_some_and(|after| after < least)
                {
                    let (mut clear, mut near) = (0.0, 1.0);
                    for _ in 0..CLEAR_STEPS {
                        let middle = (clear + near) / 2.0;
                        reached(middle, &mut posing);
                        if clearance(&posing.globals).is_some_and(|after| after >= least) {
                            clear = middle;
                        } else {
                            near = middle;
                        }
                    }
                    reached(clear, &mut posing);
                }
            }
            // One hilt in the right hand: the left hand holds it too where JA's
            // does, letting go as the hilt goes where the KOTOR body puts it
            // (`Reach::free`).
            let left = self
                .arms
                .and_then(|arms| Some((arms.left?.0, arms.left_weapon?)));
            // How far the reach carried a lone hilt's hand, when the left hand
            // goes with it (`Reach::carries`).
            let carried = reach
                .iter()
                .filter(|reach| reach.carries)
                .find_map(|reach| {
                    let hand = grips.get(reach.grip)?.hand;
                    Some(posing.globals[hand].position - as_ja.globals[hand].position)
                })
                .unwrap_or(Vec3::ZERO);
            let both = (as_ja.globals.as_slice(), posing.globals.as_slice());
            let both_hands = reach.iter().any(|reach| reach.both);
            let held = match (grips, left, self.apart(finals)) {
                // A body with fingers takes hold of the staff later, in its
                // own time (`body_motion`).
                ([grip], _, _) if grip.staff && (k.fingers || audit_off("staff")) => None,
                ([grip], Some(left), Some(apart)) if grip.staff => {
                    let near = smooth(STAFF_HANDS.1, STAFF_HANDS.0, apart);
                    staff_hold(both, grip, left, near)
                }
                // Both hands on the hilt in any pose (`Reach::both`).
                ([grip], Some(left), _) if both_hands && !audit_off("grip") => {
                    let shoulder = posing.globals[left.0[0]].position;
                    off_hand_hold(both, grip, left, (1.0, carried, Some(1.0)), Some(shoulder))
                }
                ([grip], Some(left), Some(apart)) if !audit_off("grip") => {
                    let near = smooth(TWO_HANDED.1, TWO_HANDED.0, apart);
                    // In a Movie Duels stance JA's own pose says whether the
                    // left hand holds the hilt: its left fist can sit above the
                    // right one, where K1's shorter hilt has no room, and the
                    // KOTOR arm then leaves it beside the blade.
                    let ja = reach
                        .iter()
                        .any(|reach| reach.carries)
                        .then(|| self.ja_hold(finals, grip))
                        .flatten();
                    off_hand_hold(both, grip, left, (near, carried, ja), None)
                }
                _ => None,
            };
            let free = reach.iter().map(|reach| reach.free).fold(0.0, f32::max);
            let wanted = held.map_or(0.0, |(wanted, _)| wanted) * (1.0 - free.clamp(0.0, 1.0));
            let share = eased.off_hand.ease(wanted, ms);
            // A hand whose fingers follow the hilt keeps its own turn.
            let held = held.map(|(wanted, at)| match left.filter(|_| k.fingers) {
                Some(([_, _, hand], weapon)) => {
                    (wanted, as_turned(&posing.globals, (hand, weapon), at))
                }
                None => (wanted, at),
            });
            if let (Some((_, hold_at)), Some((arm, _))) = (held.filter(|_| share > 0.0), left)
                && let Some(turns) = hold_turns(&posing.globals, arm, hold_at, share)
            {
                for turn in turns {
                    posing.turn(turn);
                }
                update(&mut posing);
            }
            // The hold may want the arm somewhere else at once, where the
            // left hand changes its side of a staff. A body with fingers
            // shows that, so its arm takes the time.
            if let Some(([upper, fore, _], _)) = left.filter(|_| k.fingers && reach.is_empty()) {
                let under = |globals: &[Frame], node: usize| {
                    let above = kotor.nodes[node]
                        .parent
                        .map_or(Frame::IDENTITY, |p| globals[p]);
                    above.inverse().then(globals[node]).rotation
                };
                let clip = [upper, fore].map(|n| under(&as_ja.globals, n));
                let mut shown = [upper, fore].map(|n| under(&posing.globals, n));
                if let Some((was_clip, was, seconds)) = eased
                    .off_hand
                    .arm
                    .map(|(c, s, at)| (c, s, (ms - at) / 1000.0))
                    && (0.0..=HIP_GAP_S).contains(&seconds)
                {
                    for (i, node) in [upper, fore].into_iter().enumerate() {
                        let went = was_clip[i].angle_between(clip[i]);
                        let most =
                            went.max((ARM_FOLLOWS + ARM_FIRMER * eased.off_hand.firm) * seconds);
                        let angle = was[i].angle_between(shown[i]);
                        if angle > most {
                            shown[i] = was[i].slerp(shown[i], most / angle).normalize();
                            let above = kotor.nodes[node]
                                .parent
                                .map_or(Frame::IDENTITY, |p| posing.globals[p]);
                            posing.turn((node, (above.rotation * shown[i]).normalize()));
                            update(&mut posing);
                            // The joint under it is turned with it.
                            if i == 0 {
                                shown[1] = under(&posing.globals, fore);
                            }
                        }
                    }
                }
                let since = eased
                    .off_hand
                    .arm
                    .map_or(0.0, |(_, _, at)| (ms - at).max(0.0) / 1000.0);
                let firm = share >= 1.0 && grips.first().is_some_and(|grip| !grip.staff);
                eased.off_hand.firm = if firm {
                    eased.off_hand.firm + since
                } else {
                    0.0
                };
                eased.off_hand.arm = Some((clip, shown, ms));
            }
        }
        // Each arm its own gun; the left hand under a lone right one. JA
        // holds no gun up in the left hand: a left gun beside a right one is
        // held where the right is, mirrored across the chest (`mirrored`).
        let lone = aims.len() == 1;
        let mut right_muzzle = None;
        let shown = |aim: &&Aim| aim.weight > 0.0 || aim.stow.is_some_and(|stow| stow.share > 0.0);
        // A rifle shot turns the chest before the arms reach the guns. The
        // hands then reach from where they stood before that turn, so the
        // guns keep their line and only the body behind them turns.
        if let Some(arms) = &self.arms
            && let Some(turn) =
                (aims.iter().filter(shown)).find_map(|aim| chest_bow(&posing.globals, arms, aim))
        {
            posing.turn(turn);
            update(&mut posing);
        }
        let mut wrists = None;
        let mut shoulders = None;
        if let Some(arms) = &self.arms
            && let Some(turn) =
                (aims.iter().filter(shown)).find_map(|aim| chest_turn(&posing.globals, arms, aim))
        {
            let sides = [Side::Right, Side::Left];
            wrists = Some(sides.map(|side| posing.globals[arms.hand(side)].position));
            shoulders = Some(sides.map(|side| posing.globals[arms.upper(side)].position));
            posing.turn(turn);
            update(&mut posing);
        }
        for aim in aims.iter().filter(shown) {
            let Some(arms) = &self.arms else { break };
            let mut aim = *aim;
            if let (Side::Left, None, Some(muzzle)) = (aim.side, aim.hold, right_muzzle) {
                aim.hold = mirrored(&posing.globals, arms, (muzzle, aim.target - muzzle));
            }
            let aim = &aim;
            // The shot pushes the shoulder back before the arm reaches the
            // gun, so the elbow bends to keep the hand where the gun is.
            let before = |taken: Option<[Vec3; 2]>, bone: usize| match (taken, aim.side) {
                (Some([right, _]), Side::Right) => right,
                (Some([_, left]), Side::Left) => left,
                (None, _) => posing.globals[bone].position,
            };
            let wrist = before(wrists, arms.hand(aim.side));
            // The stock stays where the shoulder stood before the shot
            // pushed it, so the kick moves the gun back by its own push.
            let shoulder = before(shoulders, arms.upper(aim.side));
            if let Some(turn) = shoulder_turn(&posing.globals, arms, aim) {
                posing.turn(turn);
                update(&mut posing);
            }
            // A gun held up before the eyes where an arm falls short of it:
            // the shoulders shrug toward it first (`hold_collars`).
            let shrugs = if audit_off("shrug") {
                [None; 2]
            } else {
                hold_collars(&posing.globals, arms, aim, wrist, self.collar_limits)
            };
            if shrugs.iter().any(Option::is_some) {
                for turn in shrugs.into_iter().flatten() {
                    posing.turn(turn);
                }
                update(&mut posing);
            }
            let (turns, mut unkicked) = aim_turns(&posing.globals, arms, aim, (wrist, shoulder));
            for turn in turns {
                posing.turn(turn);
            }
            update(&mut posing);
            // Carried at ease (`Ease`): from the aimed pose toward the
            // carry, the arm bent again from where it now stands. Fades out
            // as holstering takes over (`aim.stow`), and requires both
            // shoulders to find the chest midpoint.
            let stow_keep = 1.0 - aim.stow.map_or(0.0, |stow| stow.share.clamp(0.0, 1.0));
            if let (Some(ease), Some(_)) = (
                aim.ease.filter(|ease| ease.share * stow_keep > 0.0),
                arms.left,
            ) {
                let share = (ease.share * stow_keep).min(1.0);
                let globals = &posing.globals;
                let chest = (globals[arms.upper(Side::Right)].position
                    + globals[arms.upper(Side::Left)].position)
                    / 2.0;
                let (kick, kick_pivot) = if ease.kicks {
                    (aim.kick, aim.kick_pivot)
                } else {
                    ((0.0, 0.0), 0.0)
                };
                let carried = Aim {
                    target: chest + ease.target,
                    hold: Some(chest + ease.hold),
                    weight: share,
                    butt: None,
                    // Keep the gun arm's elbow preference (`Aim::elbow`) for
                    // every outside stance that sets one (single pistols,
                    // pairs, repeaters, heavy repeaters).
                    elbow: aim.elbow,
                    forward: 0.0,
                    kick,
                    kick_pivot,
                    shoulder: 0.0,
                    chest: 0.0,
                    stow: None,
                    ease: None,
                    ..*aim
                };
                let now = (
                    globals[arms.hand(aim.side)].position,
                    globals[arms.upper(aim.side)].position,
                );
                let (turns, carried_unkicked) = aim_turns(globals, arms, &carried, now);
                unkicked = unkicked.lerp(carried_unkicked, share);
                for turn in turns {
                    posing.turn(turn);
                }
                update(&mut posing);
                // The trigger elbow of a gun carried in both hands swings
                // out to its side and back (`CARRY_ELBOW_OUT_DEG`), about
                // the line from the shoulder to the wrist, so the hand
                // stays where it is.
                if aim.butt.is_some() {
                    let globals = &posing.globals;
                    let across = (globals[arms.upper(Side::Right)].position
                        - globals[arms.upper(Side::Left)].position)
                        * Vec3::new(1.0, 1.0, 0.0);
                    if let Some(right) = across.try_normalize() {
                        let back = right.cross(Vec3::Z);
                        let out = match aim.side {
                            Side::Right => right,
                            Side::Left => -right,
                        };
                        let (sin, cos) = CARRY_ELBOW_OUT_DEG.to_radians().sin_cos();
                        let way = out * sin + Vec3::NEG_Z * cos + back * CARRY_ELBOW_BACK;
                        let bones = [arms.bone(aim.side, 0), arms.bone(aim.side, 1)];
                        let wrist = globals[arms.hand(aim.side)].position;
                        let pole = Some((way, share));
                        if let Some(turns) =
                            bend_toward(globals, bones, (wrist, wrist), (Vec3::NEG_Z, pole))
                        {
                            for turn in turns {
                                posing.turn(turn);
                            }
                            update(&mut posing);
                        }
                    }
                }
            }
            // A left gun is held mirrored from where the right one stands
            // without its kick, so a right-hand shot leaves the left gun
            // still.
            if aim.side == Side::Right {
                right_muzzle = Some(posing.globals[arms.weapon].point(aim.muzzle) + unkicked);
            }
            // The support hand holds the gun as far as it has not let go
            // of it (`Aim::support_free`). Part of the way, each of the
            // left arm's nodes is turned that far from the pose's turn to
            // the hold's.
            let keeps = 1.0 - aim.support_free.clamp(0.0, 1.0);
            if let (true, Side::Right, Some(support), Some(left)) =
                (lone && keeps > 0.0, aim.side, aim.support, arms.left)
            {
                let wanted = carried_back(&posing.globals, arms, left.0, (aim, support));
                let kicked = [aim.kick.0, aim.kick.1, aim.shoulder, aim.chest]
                    .iter()
                    .any(|part| part.abs() > 1e-4);
                let back = eased.support.follow(wanted, kicked, ms);
                let support = carried_support((aim, support), back);
                for (node, turn) in support_turns(&posing.globals, arms, left, (aim, support), true)
                {
                    let turn = if keeps >= 1.0 {
                        turn
                    } else {
                        posing.globals[node].rotation.slerp(turn, keeps).normalize()
                    };
                    posing.turn((node, turn));
                }
                update(&mut posing);
            }
        }
        // A woman's elbows nearer her body, the wrists where they were.
        for turn in self.tucked(&posing.globals, (&mut eased.tuck, ms)) {
            posing.turn(turn);
        }
        update(&mut posing);
        // Last, each touching hand onto its place: the collar turned
        // toward it where the arm alone falls short (`reach_collar`), then
        // the upper arm and forearm bent so the wrist goes `weight` of the
        // way there.
        for touch in touches.iter().filter(|touch| touch.weight > 0.0) {
            let arm = self.arms.and_then(|arms| match touch.side {
                Side::Right => Some(arms.right),
                Side::Left => arms.left.map(|(arm, _)| arm),
            });
            let Some([upper, fore, hand]) = arm else {
                continue;
            };
            let wrist = posing.globals[hand].position;
            let target = touch
                .window
                .map_or(touch.target, |window| window.within(wrist));
            let wanted = wrist.lerp(target, touch.weight.min(1.0));
            if wanted.distance_squared(wrist) <= 1e-10 {
                continue;
            }
            let collar = (kotor.nodes[upper].parent).filter(|&c| {
                let name = kotor.nodes[c].name.as_bytes();
                name.len() >= 8 && name[name.len() - 8..].eq_ignore_ascii_case(b"collar_g")
            });
            if let Some(turn) = collar.and_then(|c| {
                reach_collar(
                    &posing.globals,
                    [c, upper, fore, hand],
                    wanted,
                    self.collar_limits,
                )
            }) {
                posing.turn(turn);
                update(&mut posing);
            }
            let wrist = posing.globals[hand].position;
            if let Some(bent) = bend(&posing.globals, [upper, fore], wrist, wanted) {
                for turn in bent {
                    posing.turn(turn);
                }
                update(&mut posing);
            }
        }
        let Posing {
            travel,
            turned,
            globals,
            ..
        } = posing;
        let parent_of = |node: usize| {
            kotor.nodes[node]
                .parent
                .map_or(Frame::IDENTITY, |p| globals[p])
        };
        // The support hand's fingers, curled round a gun, are turned though
        // no JA bone drives them.
        let curled = self.arms.iter().flat_map(|arms| {
            (arms.left.iter())
                .flat_map(|(_, fingers)| fingers.iter().flatten())
                .filter(|&&node| {
                    turned[node].is_some()
                        && self.hold[node].is_none()
                        && k.mapped_at[node].is_none()
                })
        });
        let rotations = (self.posed_nodes.iter())
            .chain(curled)
            .map(|&node| (node, parent_of(node).inverse().then(globals[node]).rotation))
            .collect();
        // The animator adds `animation scale × key` to the rest position.
        let root = root.map(|root| {
            let offset = parent_of(root).rotation.inverse() * travel
                / kotor.animation_scale.max(f32::EPSILON);
            (root, offset)
        });
        let floor = Vec3::Z * crate::ORIGIN_HEIGHT;
        let ja_arms = self
            .arm_bones
            .iter()
            .map(|&b| TURN * (finals[b].point(ja.base(b)) + floor) + ground)
            .collect();
        let weapons = grips
            .iter()
            .map(|grip| {
                let local = parent_of(grip.weapon).inverse().then(globals[grip.weapon]);
                let moved = local.position - k.local[grip.weapon].position;
                (grip.weapon, moved / kotor.animation_scale.max(f32::EPSILON))
            })
            .collect();
        (
            Posed {
                rotations,
                root,
                weapons,
                ja_arms,
                ja_soles: self.soles(finals, ground),
                ja_second: self.ja_second(finals),
                ja_fingers: self.ja_fingers(finals),
            },
            globals,
        )
    }
}

/// The nodes a pose takes at rest under their parents (neither mapped nor
/// held) that a mapped node or a weapon node (`rhand`, `lhand`) hangs from,
/// and the weapon nodes themselves: `rbicepl_g` between the upper arm and
/// the forearm, `hturn_g`, the dummies over the pelvis. The pose sets them
/// as it took them, so a clip the body plays besides (a creature's idle)
/// cannot move the hands or the guns off where the pose put them.
fn carriers(k: &Kotor, hold: &BTreeMap<usize, Quat>) -> Vec<usize> {
    let nodes = &k.ir.nodes;
    let weapons = asset_odyssey::hooks::HANDS
        .iter()
        .filter_map(|name| k.node(name));
    let mut carriers = Vec::new();
    for start in k.mapped.keys().copied().chain(weapons) {
        let mut at = Some(start);
        while let Some(node) = at {
            if !k.mapped.contains_key(&node)
                && !hold.contains_key(&node)
                && !carriers.contains(&node)
            {
                carriers.push(node);
            }
            at = nodes[node].parent;
        }
    }
    carriers.sort_unstable();
    carriers
}

fn track(node: &str) -> NodeTrack {
    NodeTrack {
        node: node.to_string(),
        positions: Vec::new(),
        orientations: Vec::new(),
    }
}

/// A KOTOR hand holding a JA hilt the KOTOR way: KOTOR hangs a weapon at
/// the hand's weapon node (`rhand`), its grip at the node and its blade up
/// the node's +Z (the K1 hilts run so). The JA hilt is turned to match
/// (`hilt`: its blade direction onto +Z, rolled to sit as JA's hand holds it
/// in the base pose), and each moment the hand is turned so the hilt points
/// exactly as JA's does (`TURN · D(tag bone) · bolt`); the fingers take a
/// KOTOR grip pose (`Options::hold`). The hilt's place then follows the
/// KOTOR arm.
#[derive(Debug, Clone)]
pub struct Grip {
    /// KOTOR's hand bone (`rhand_g`) and weapon node (`rhand`).
    pub hand: usize,
    pub weapon: usize,
    /// The JA bone the hand bolt hangs on, and the bolt's rotation.
    bone: usize,
    bolt: Quat,
    /// Hilt space to the weapon node's space.
    hilt: Quat,
    /// KOTOR's upper arm and forearm (`rbicep_g`, `rforearm_g`), which bend
    /// for a reach.
    arm: Option<[usize; 2]>,
    /// A double-bladed hilt (`Grip::staff`): the left hand takes it beside
    /// the right wherever JA's takes JA's longer one.
    staff: bool,
    /// JA's hand bone on the same side, which carries the tag bone, and
    /// where the bolt sits in JA's base pose (metres).
    ja_hand: Option<usize>,
    bolt_at: Vec3,
}

/// Where a gripping hand's blade should be (`Retargeter::pose`): the hand
/// turns so the blade of the hilt at its weapon node runs along
/// `direction` and moves `share` (0 to 1) of the way to where it leaves
/// the hilt at `muzzle` (KOTOR model space, metres), the upper arm and
/// forearm bending to carry it there, the wrist moving `most` metres at
/// most (`REACH` for the sim's blade).
#[derive(Debug, Clone, Copy)]
pub struct Reach {
    /// The grip's place among the retargeter's.
    pub grip: usize,
    pub muzzle: Vec3,
    pub direction: Vec3,
    /// Where the blade leaves the hilt and which way it runs, in the weapon
    /// node's space.
    pub origin: Vec3,
    pub along: Vec3,
    pub share: f32,
    pub most: f32,
    /// How far from that place the hilt may stay at the most (metres),
    /// whatever `share` says. Infinite where only `share` counts.
    pub leash: f32,
    /// How much the hand turns the blade onto `direction` (0 to 1): at 0 the
    /// blade keeps the drawn pose's own turn, at 1 it points the sim's way.
    pub turn: f32,
    /// How much the place is the KOTOR body's own (0 to 1: a blade held
    /// before a first-person eye) rather than where JA's shorter arm put
    /// the sim's blade: the off hand lets a lone hilt go.
    pub free: f32,
    /// The left hand goes where the reach carries the right hand's lone
    /// hilt, as far as it held the hilt before the reach
    /// (`off_hand_hold`). Without it, the left hand lets the hilt go once
    /// the reach takes it out of the left hand's reach.
    pub carries: bool,
    /// The body is seen from its own eyes, in first person. Its head is not
    /// drawn then, so a reach that carries the left hand does not stop
    /// short of the head (`head_clearance`).
    pub eye: bool,
    /// The left hand holds the right hand's lone hilt in any pose, however
    /// far apart JA's own pose has the hands. It is turned about the hilt so
    /// its wrist lies on the side toward its shoulder, so a hilt turned far
    /// round does not twist it (`off_hand_hold`). A first-person two-handed
    /// style asks for this, so the left hand stays on the hilt in its
    /// blocks.
    pub both: bool,
    /// The blade is held before the eyes it is looked through: its place
    /// goes from one gait's to the next over a blend (`GaitHand`).
    pub gait: Option<GaitView>,
}

/// The view a blade is held before, for its blend from one gait's place to
/// the next (`GaitHand`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GaitView {
    /// The eyes, and the view's forward, right and up (KOTOR model space).
    pub eyes: Vec3,
    pub axes: [Vec3; 3],
    /// The time of the pose (ms).
    pub ms: f64,
    /// When the body's gait last changed (ms), if it has.
    pub changed: Option<f64>,
    /// How long the blade takes to blend to a new gait's place (ms).
    pub blend_ms: f32,
    /// The blade stands in a gait's pose: not in a swing, a block or a
    /// parry.
    pub steady: bool,
}

/// How long a blade takes to leave a gait's blend for a swing, a block or a
/// parry that starts while the blend is under way (ms). The swing then
/// lands where the sim's does.
pub const GAIT_LEAVE_MS: f32 = 80.0;

/// A blade held before the eyes it is looked through, from frame to frame
/// (`Eased`). A gripping hand follows the body's pose and reaches for the
/// sim's blade (`Reach`). When the body starts to move, stops or turns to
/// move another way, all of these change within about 0.1 seconds: the
/// sim blends its blade to the new gait's pose over 100 ms, the reach for a
/// held stance comes and goes, and the legs swing round to the way the
/// body travels. Seen from the head with the blade just before the eye,
/// the blade jumped across the screen.
///
/// The blade's place is therefore kept in the view's own frame: where it
/// leaves its hilt, from the eyes, and the way it runs. When the gait
/// changes (`GaitView::changed`), the blade blends from the place it was
/// last shown at to the place the pose now gives it, over
/// `GaitView::blend_ms`, eased in and out. A further change during the
/// blend starts again from the place shown. With no change under way the
/// blade stands exactly where the pose has it, so a run keeps its own
/// sway. A swing, a block or a parry that starts during a blend ends the
/// blend over `GAIT_LEAVE_MS`.
#[derive(Debug, Clone, Copy, Default)]
pub struct GaitHand {
    /// Where the blade was shown on the last pose, in the view's frame
    /// (ahead, left, up): where it leaves its hilt, and the way it runs.
    shown: Option<(Vec3, Vec3)>,
    /// The blend under way: the place it started from, when it started
    /// (ms), and how long it lasts (ms).
    from: Option<((Vec3, Vec3), f64, f32)>,
    /// The change of gait already answered.
    answered: Option<f64>,
    /// Last pose time seen, so a rewind resets state even when no blend is active.
    last_ms: Option<f64>,
}

impl GaitHand {
    /// Where the blade shows at the view's time, wanted at `wanted` (the
    /// view's frame).
    pub fn shown(&mut self, wanted: (Vec3, Vec3), view: &GaitView) -> (Vec3, Vec3) {
        // A pose out of order in time (a rewind) starts afresh.
        if self.last_ms.is_some_and(|last| view.ms < last - 500.0)
            || self
                .from
                .is_some_and(|(_, start, _)| view.ms < start - 500.0)
        {
            *self = GaitHand::default();
        }
        self.last_ms = Some(view.ms);
        // The blend starts on the first pose that knows of the change, from
        // the place shown on the pose before. The body's pose answers a
        // change as soon as its snapshot arrives, which is a little before
        // the view's own time reaches it: the reach for a held stance
        // starts to come or go at once.
        if let Some(at) = view.changed
            && self.answered != view.changed
        {
            self.answered = view.changed;
            if let Some(shown) = self.shown.filter(|_| {
                view.steady
                    && view.blend_ms > 0.0
                    && view.blend_ms.is_finite()
                    && (view.ms - at).abs() < 500.0
            }) {
                self.from = Some((shown, view.ms, view.blend_ms));
            }
        }
        if !view.steady
            && let (Some((_, start, length)), Some(shown)) = (self.from, self.shown)
            && start + f64::from(length) - view.ms > f64::from(GAIT_LEAVE_MS)
        {
            self.from = Some((shown, view.ms, GAIT_LEAVE_MS));
        }
        let out = match self.from {
            Some((from, start, length)) => {
                let t = if !length.is_finite() || length <= 0.0 {
                    1.0
                } else {
                    ((view.ms - start) as f32 / length).clamp(0.0, 1.0)
                };
                if t >= 1.0 {
                    self.from = None;
                    wanted
                } else {
                    let w = t * t * (3.0 - 2.0 * t);
                    let dir = match (from.1.try_normalize(), wanted.1.try_normalize()) {
                        (Some(a), Some(b)) => {
                            let rot = Quat::IDENTITY.slerp(Quat::from_rotation_arc(a, b), w);
                            (rot * a).normalize_or(b)
                        }
                        _ => wanted.1,
                    };
                    (from.0.lerp(wanted.0, w), dir)
                }
            }
            None => wanted,
        };
        self.shown = Some(out);
        out
    }

    /// `reach` as the blend has it: the reach that puts the blade in full
    /// where the blend shows it, from where `reach` would put it on the
    /// pose `globals`.
    fn through(&mut self, globals: &[Frame], grip: &Grip, reach: &Reach, view: &GaitView) -> Reach {
        let (hand, weapon) = (grip.hand, grip.weapon);
        // Where `reach_turns` would put the blade.
        let hand_frame = globals[hand];
        let weapon_local = hand_frame.inverse().then(globals[weapon]);
        let Some(along) = (globals[weapon].rotation * reach.along).try_normalize() else {
            return *reach;
        };
        let mut aim = Quat::from_rotation_arc(along, reach.direction.normalize_or(along));
        if reach.turn < 1.0 {
            aim = Quat::IDENTITY.slerp(aim, reach.turn.max(0.0));
        }
        let weapon_frame = Frame {
            rotation: (aim * hand_frame.rotation).normalize(),
            position: Vec3::ZERO,
        }
        .then(weapon_local);
        let carried = weapon_frame.point(reach.origin);
        let wrist = hand_frame.position;
        let wanted = reach.muzzle - carried;
        let wrist = wrist + reach.step(wanted - wrist);
        let (muzzle, way) = (wrist + carried, (aim * along).normalize_or(along));
        // The view's frame: ahead, left and up.
        let [forward, right, up] = view.axes;
        let into = |v: Vec3| Vec3::new(v.dot(forward), -v.dot(right), v.dot(up));
        let out_of = |v: Vec3| forward * v.x - right * v.y + up * v.z;
        let (place, rise) = self.shown((into(muzzle - view.eyes), into(way)), view);
        if self.from.is_none() {
            return *reach;
        }
        Reach {
            muzzle: view.eyes + out_of(place),
            direction: out_of(rise),
            share: 1.0,
            turn: 1.0,
            most: f32::MAX,
            ..*reach
        }
    }
}

impl Reach {
    /// The way the wrist goes to put the blade in its place, of the whole
    /// way `way`: `share` of it, or more where the hilt would stay farther
    /// from its place than `leash`.
    fn step(&self, way: Vec3) -> Vec3 {
        let far = way.length();
        let least = if far > self.leash {
            1.0 - self.leash / far
        } else {
            0.0
        };
        way.clamp_length_max(self.most) * self.share.max(least)
    }
}

/// How far a reach moves the wrist at most (metres): beyond it the hand
/// goes that far toward the blade and the gap shows.
pub const REACH: f32 = 0.3;

/// Whether the drawing leaves out `layer`, for the saber animation audit to
/// tell which layer moves a value. `KJK_AUDIT_OFF` names the layers left
/// out, as a comma list of `reach`, `turn`, `staff`, `grip`, `head`,
/// `female`, `fist`, `gait`, `shrug` and `shift`. The `grip` layer is the left hand's hold on
/// a one-handed hilt. The `gait` layer is a first-person blade's blend from
/// one gait's place to the next (`GaitHand`). The `shrug` layer is the
/// shoulders' shrug toward a gun held up before the eyes that an arm cannot
/// reach (`hold_collars`), and `shift` the draw of such a gun toward the
/// chest (`reach_shift`). The `head` layer holds the head level over a
/// leaning body (`HeadBone::level`). The `female` layer is a woman's cocked
/// hips and tucked elbows. The `fist` layer is a reversed hilt turning in
/// the fist (`Grip::fist`). The view's own layers are named here too:
/// `feet`, a humanoid's feet planted on the floor under them
/// (`game::foot_plant`), and `head_look`, a head's look at whom it talks
/// with or glances at (`game::head_look`). The variable is read once. With
/// the variable unset, every layer is drawn. A layer that is left out is
/// left out under both sets of saber rules, so values measured with a switch
/// set are not the JA freeze.
pub fn audit_off(layer: &str) -> bool {
    static OFF: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    OFF.get_or_init(|| {
        std::env::var("KJK_AUDIT_OFF")
            .map(|names| {
                names
                    .split(',')
                    .map(|name| name.trim().to_ascii_lowercase())
                    .collect()
            })
            .unwrap_or(Vec::new())
    })
    .iter()
    .any(|off| off == layer)
}

/// Which arm holds an aimed gun.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Right,
    Left,
}

/// A hand pulled onto a place (`Retargeter::pose`), last of all: its arm's
/// (`side`) wrist taken `weight` (0 to 1) of the way to `target` (KOTOR
/// model space, metres), the upper arm and forearm bending in the arm's own
/// plane (`bend`). A grapple finisher's grabber holds its victim so
/// (`game::grapple_view`).
///
/// With a `window`, the wrist is not taken to `target`. It is taken into
/// the window from wherever the pose has it (`Window::within`), and a
/// wrist that already stands in the window does not move. The hand a body
/// looked through its own eyes holds out for a Force power is kept in view
/// so (`game::cast`).
#[derive(Debug, Clone, Copy)]
pub struct Touch {
    pub side: Side,
    pub target: Vec3,
    pub weight: f32,
    pub window: Option<Window>,
}

/// The part of the view of a body's own eyes that a hand is kept in
/// (`Touch::window`), in KOTOR model space (metres).
#[derive(Debug, Clone, Copy)]
pub struct Window {
    /// Where the eyes stand, and the way they look: forward, right and up.
    pub eye: Vec3,
    pub axes: [Vec3; 3],
    /// The tangents of half the view's height and of half its width.
    pub view: [f32; 2],
    /// The least distance ahead of the eyes the hand stands at (metres).
    pub near: f32,
    /// How far below, above and to either side of the middle of the view
    /// the hand may stand, as shares of the way to the view's edge.
    pub bounds: [f32; 3],
}

impl Window {
    /// `point` brought into the window: at least `near` ahead of the eyes,
    /// and no further from the middle of the view than `bounds` allow at
    /// that distance. A point in the window is returned as it is.
    pub fn within(&self, point: Vec3) -> Vec3 {
        let [forward, right, up] = self.axes;
        let [tall, wide] = self.view;
        let [below, above, aside] = self.bounds;
        if !(point.is_finite()
            && self.eye.is_finite()
            && forward.is_finite()
            && right.is_finite()
            && up.is_finite()
            && tall.is_finite()
            && wide.is_finite()
            && self.near.is_finite()
            && below.is_finite()
            && above.is_finite()
            && aside.is_finite())
        {
            return point;
        }
        let from = point - self.eye;
        let ahead = from.dot(forward).max(self.near.max(0.0));
        let half_w = (ahead * wide.max(0.0) * aside.max(0.0)).max(0.0);
        let across = from.dot(right).clamp(-half_w, half_w);
        let (lo_h, hi_h) = (
            -ahead * tall.max(0.0) * below,
            ahead * tall.max(0.0) * above,
        );
        let (lo_h, hi_h) = if lo_h <= hi_h {
            (lo_h, hi_h)
        } else {
            let mid = 0.5 * (lo_h + hi_h);
            (mid, mid)
        };
        let high = from.dot(up).clamp(lo_h, hi_h);
        self.eye + forward * ahead + right * across + up * high
    }
}

/// The view a gun is held up before (`Aim::view`): its right and its up
/// (KOTOR model space, unit).
///
/// - Each elbow hangs toward the arms' down (`ViewFrame::down`): half way
///   between the world's down and the view's down. Looking level, that is
///   straight down.
/// - The gun arm's elbow swings out along the view's right, and the left
///   arm's along the view's left.
/// - On a steep look each elbow is also swung toward the arms' down, turned
///   25° out to its own side (`ViewFrame::steep`). Looking up, that keeps
///   the forearms below the gun and away from the eye. Looking down, it
///   keeps them from turning over round the gun.
/// - The kick tips the gun up about the view's right.
///
/// Taken from the world's up and the level part of the aim instead, these
/// ways would turn the wrist and the elbows of a gun that points steeply up
/// or down over as the view moves from side to side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewFrame {
    pub right: Vec3,
    pub up: Vec3,
}

/// How far a look must pitch before the elbows start to swing toward the
/// arms' down, and how far before they swing all the way (degrees from
/// level, `ViewFrame::steep`).
pub const STEEP_FROM_DEG: f32 = 25.0;
pub const STEEP_BY_DEG: f32 = 65.0;
/// How far out from the arms' down an elbow is swung on a steep look
/// (degrees, toward its own side).
const STEEP_OUT_DEG: f32 = 25.0;
impl ViewFrame {
    /// The way the view looks.
    pub fn forward(self) -> Vec3 {
        self.up.cross(self.right).normalize_or(Vec3::Y)
    }

    /// The way the elbows hang: half way between the world's down and the
    /// view's down. Looking level both are straight down. Looking straight
    /// up it is 45° below level toward the view, and looking straight down
    /// 45° below level back toward the body. Neither way alone serves every
    /// look. The world's down runs along an arm raised straight up, and the
    /// view's down runs along an arm reaching ahead while the view looks
    /// down. An elbow's way must stand across its arm to mean anything.
    pub fn down(self) -> Vec3 {
        (Vec3::NEG_Z - self.up).normalize_or(Vec3::NEG_Z)
    }

    /// How far the elbows are swung toward the arms' down (0 to 1): none
    /// on a look within `STEEP_FROM_DEG` of level, and all the way past
    /// `STEEP_BY_DEG` up or down. A look near level keeps the arms as the
    /// pose has them.
    pub fn steep(self) -> f32 {
        let pitch = self.forward().z.clamp(-1.0, 1.0).asin().abs().to_degrees();
        smooth(STEEP_FROM_DEG, STEEP_BY_DEG, pitch)
    }

    /// The way out to an arm's `side`: the view's right for the right arm
    /// and its left for the left arm.
    fn out(self, side: Side) -> Vec3 {
        match side {
            Side::Right => self.right,
            Side::Left => -self.right,
        }
    }

    /// The way an elbow on `side` is swung on a steep look: the arms' down,
    /// turned `STEEP_OUT_DEG` toward that side.
    fn elbow_way(self, side: Side) -> Vec3 {
        let (sin, cos) = STEEP_OUT_DEG.to_radians().sin_cos();
        (self.down() * cos + self.out(side) * sin).normalize_or(Vec3::NEG_Z)
    }
}

/// A gun held up and aimed (`Retargeter::pose`), taken `weight` of the way
/// from the pose as JA has it: its arm's hand (`side`) turned so the barrel runs
/// from the muzzle to `target` (KOTOR model space), kicked up by `kick.0`
/// (radians), the gun upright; the wrist moved `forward` along the aim and
/// back by `kick.1` (metres), or with `hold` the arm carrying the muzzle
/// there (a first-person eye's gun, held up before it, its kick up turning
/// the gun about the wrist); with `support`, the left palm under the gun
/// there, its fingers round the far side; with `butt`, the gun placed so
/// its stock sits in the shoulder (`POCKET`) instead of turning about the
/// wrist, the chest bowing toward the target (`CHEST_BOW`).
#[derive(Debug, Clone, Copy)]
pub struct Aim {
    pub side: Side,
    pub target: Vec3,
    /// The gun in its hand's weapon node's space: its muzzle; its barrel
    /// (toward the muzzle) and up, unit; the point under it the other hand
    /// holds.
    pub muzzle: Vec3,
    pub barrel: Vec3,
    pub up: Vec3,
    /// The way that counts as up for the gun (model space, unit). The hand
    /// is turned about the barrel until the gun's own `up` leans as near
    /// this way as it can. `Vec3::Z` holds a gun upright. A hand that may
    /// point past straight up needs another way: with `Vec3::Z` the hand
    /// turns over as the way it points passes the vertical, and no turn
    /// can be made at the vertical itself. The hand that holds a grenade
    /// back does point so when its holder looks up (`game::cast`).
    pub upright: Vec3,
    pub support: Option<Vec3>,
    /// How the support hand holds the gun at `support`: under it, as a
    /// rifle's foregrip is held, or beside a pistol's grip.
    pub support_way: SupportWay,
    /// How far the support hand has let go of the gun (0 to 1). At 0 it
    /// holds the gun at `support`. At 1 the left arm is as the pose has
    /// it. A body looked through its own eyes lets go so while it holds
    /// that hand out for a Force power (`game::cast`).
    pub support_free: f32,
    /// A rifle's stock: the point of the gun placed in the shoulder
    /// (`POCKET`), in the weapon node's space, and how far the gun is
    /// raised to the shoulder (0 to 1).
    pub butt: Option<(Vec3, f32)>,
    /// Which way the elbow points while the arm reaches a gun with no stock
    /// at the shoulder: an angle (radians) from straight down toward the
    /// outside of the body, and how far (0 to 1) the elbow swings there
    /// from the plane the pose has it in. None leaves the elbow in that
    /// plane. A single pistol held at the hip before the eyes uses it, so
    /// the forearm comes to the grip as a hand holding a pistol would
    /// (`game::fp_hands::pistol_elbow_deg`).
    pub elbow: Option<(f32, f32)>,
    /// How far the way `elbow` gives leans back, against the aim's level
    /// way, as a share of that way's length. An arm that hangs at the side
    /// with a pistol has its elbow behind it, and the way down alone says
    /// nothing there, because it runs along the arm.
    pub elbow_back: f32,
    /// The view of a gun held up before its holder's own eyes, or None for
    /// a body seen from outside (`ViewFrame`). With a view, both elbows and
    /// the kick take their ways from the view's right and up, so they hold
    /// steady however steeply the view looks. Without one they take them
    /// from the world's up and the aim's level way, which turn over as the
    /// aim passes the vertical.
    pub view: Option<ViewFrame>,
    pub forward: f32,
    pub kick: (f32, f32),
    /// The point the kick tips the gun about, for a gun held at `hold`: a
    /// share of the way from the wrist (0) to the muzzle (1). At 0 the
    /// muzzle lifts about the wrist. Near 1 the muzzle keeps its place and
    /// the back of the gun drops toward the eye.
    pub kick_pivot: f32,
    /// How far (radians) the gun-side collar bone turns back about the up
    /// axis before the arm reaches the gun: a shot pushing into the
    /// shoulder. The hand still goes where the gun is held.
    pub shoulder: f32,
    /// How far (radians) the chest turns about the up axis before the arms
    /// reach the gun, the gun side going back: a rifle shot pushing the
    /// upper body. The guns still go where they are held, so the muzzle
    /// keeps its line.
    pub chest: f32,
    pub weight: f32,
    pub hold: Option<Vec3>,
    /// The hand on the gun as it sits in its holster, `share` of the way
    /// from the aim (a draw's or a holster's way there, `game::draw_anim`).
    pub stow: Option<Stowed>,
    /// The gun carried at ease (`Ease`), taken that far from the aim above.
    pub ease: Option<Ease>,
}

/// How the support hand holds a gun (`Aim::support_way`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SupportWay {
    /// Under the gun, as a rifle's foregrip is held. The palm lies against
    /// the gun from below. The fingers run across it and a little forward,
    /// and close round its far side.
    #[default]
    Under,
    /// Beside a pistol's grip, as a pistol held in both hands is held. The
    /// palm lies against the left side of the grip, over the fingers of the
    /// hand that grips it. The hand runs forward along the gun and 37° down,
    /// and the fingers close round the front of the other hand's fingers,
    /// under the trigger guard.
    Beside,
}

impl SupportWay {
    /// The way the support hand runs from its wrist to its knuckles, and
    /// the way its palm faces, for a gun whose barrel and up are `barrel`
    /// and `up` (unit). The gun's right is `barrel` crossed with `up`.
    fn hand(self, barrel: Vec3, up: Vec3) -> (Vec3, Vec3) {
        let right = barrel.cross(up);
        match self {
            SupportWay::Under => (barrel * 0.5 + right * 0.85, up),
            SupportWay::Beside => (barrel * 0.8 - up * 0.6, right),
        }
    }
}

/// A gun carried at ease on a body seen from outside: once the aim has
/// posed the arm, the gun is taken `share` (0 to 1) of the way from there
/// to where its muzzle stands at `hold` and its barrel runs to `target`.
/// Both are measured from the middle between the two shoulders as the
/// pose has them (KOTOR model space, metres), so the gun stays before the
/// chest as the body leans into a run or bobs with its steps. A rifle
/// carried low out of a fight is held so. The support hand takes the gun
/// where this leaves it.
///
/// A gun carried so loses its shot's kick, unless `kicks` says it keeps
/// it. A pair of pistols held up in a fight keeps its kick.
#[derive(Debug, Clone, Copy)]
pub struct Ease {
    pub hold: Vec3,
    pub target: Vec3,
    pub share: f32,
    pub kicks: bool,
}

/// A gun in its holster: the body node it hangs from and its place under
/// it (rotation, position in metres), and how far (0 to 1) the hand is on
/// it rather than aiming.
#[derive(Debug, Clone, Copy)]
pub struct Stowed {
    pub node: usize,
    pub place: (Quat, Vec3),
    pub share: f32,
}

/// KOTOR's arms for an aim: each side's upper arm, forearm and hand bone,
/// the right hand's weapon node, and the left hand's finger bases and tips.
#[derive(Debug, Clone, Copy)]
struct AimArms {
    right: [usize; 3],
    weapon: usize,
    left: Option<([usize; 3], [[usize; 2]; 4])>,
    /// The left hand's weapon node (`lhand`).
    left_weapon: Option<usize>,
    /// The left thumb's base bone, which tells the index finger's side of
    /// the hand from the little finger's.
    left_thumb: Option<usize>,
    /// The right and the left collar bone.
    collars: [Option<usize>; 2],
    /// The chest bone (`torsoupr_g`).
    chest: Option<usize>,
    /// Where the node the head hangs from (`headhook`) stands from the
    /// right shoulder joint at rest: up, and toward the body's middle
    /// (`POCKET_FOR_HEAD`).
    head: Option<[f32; 2]>,
}

impl AimArms {
    /// The hand bone of `side`'s arm (the right hand's when the body has no
    /// left arm).
    fn hand(&self, side: Side) -> usize {
        self.bone(side, 2)
    }

    /// The upper arm bone of `side`'s arm, whose joint is the shoulder (the
    /// right one's when the body has no left arm).
    fn upper(&self, side: Side) -> usize {
        self.bone(side, 0)
    }

    fn bone(&self, side: Side, at: usize) -> usize {
        match (side, self.left) {
            (Side::Left, Some((left, _))) => left[at],
            _ => self.right[at],
        }
    }

    fn of(k: &Kotor) -> Option<AimArms> {
        let side = |s: &str| {
            let [upper, fore, hand] =
                ["bicep_g", "forearm_g", "hand_g"].map(|part| k.node(&format!("{s}{part}")));
            Some([upper?, fore?, hand?])
        };
        let fingers: Option<Vec<[usize; 2]>> = ['a', 'b', 'c', 'd']
            .map(|finger| {
                let [base, tip] = ['b', 't'].map(|end| k.node(&format!("l{finger}fngr{end}_g")));
                Some([base?, tip?])
            })
            .into_iter()
            .collect();
        let fingers = fingers.and_then(|fingers| <[[usize; 2]; 4]>::try_from(fingers).ok());
        Some(AimArms {
            right: side("r")?,
            weapon: k.node("rhand")?,
            left: side("l").zip(fingers),
            left_weapon: k.node("lhand"),
            left_thumb: k.node("lthumbb_g"),
            collars: ["rcollar_g", "lcollar_g"].map(|name| k.node(name)),
            chest: k.node("torsoupr_g"),
            head: k
                .node("headhook")
                .zip(k.node("rbicep_g"))
                .map(|(hook, shoulder)| {
                    let off = k.rest[hook].position - k.rest[shoulder].position;
                    [off.z, -off.x]
                }),
        })
    }
}

/// A turn's frame: `forward` and `up` made square, as a rotation from X
/// forward and Z up. An aim turns its hand to the frame of the way the gun
/// points and the way that counts as up for it (`Aim::upright`). There is
/// no frame when the two ways run along each other.
pub fn basis(forward: Vec3, up: Vec3) -> Option<Quat> {
    let forward = forward.try_normalize()?;
    let side = up.cross(forward).try_normalize()?;
    let up = forward.cross(side);
    Some(Quat::from_mat3(&Mat3::from_cols(forward, side, up)).normalize())
}

/// Bone `bone` turned (a global) by `angle` about the up axis, the way that
/// takes the shoulder joint of `aim`'s arm away from the target. `None`
/// when the angle is 0.
///
/// The turn is as strong as the aim is level: all of `angle` for a level
/// aim, half of it for an aim 60° up or down, and none for an aim straight
/// up or down. Which way is "away" comes from the level part of the aim.
/// That part shrinks to nothing as the target passes over or under the
/// shoulder, and its way flips there. A turn that flipped in full would
/// swing the shoulder and the chest forward as often as back on a shot fired
/// straight up or down. An elbow or an arm would then jump into view for a
/// moment, or a gun would jerk after its shot.
fn turned_back(
    globals: &[Frame],
    (arms, aim): (&AimArms, &Aim),
    bone: usize,
    angle: f32,
) -> Option<(usize, Quat)> {
    if !angle.is_finite() || angle == 0.0 {
        return None;
    }
    let upper = match aim.side {
        Side::Right => arms.right[0],
        Side::Left => arms.left?.0[0],
    };
    let shoulder = globals[upper].position;
    let way = aim.target - shoulder;
    let toward = way * Vec3::new(1.0, 1.0, 0.0);
    let level = (toward.length() / way.length().max(1e-4)).clamp(0.0, 1.0);
    let angle = angle * level;
    if angle == 0.0 {
        return None;
    }
    let moves = Vec3::Z.cross(shoulder - globals[bone].position);
    let back = if moves.dot(toward) > 0.0 {
        -angle
    } else {
        angle
    };
    let turn = Quat::from_axis_angle(Vec3::Z, back);
    Some((bone, (turn * globals[bone].rotation).normalize()))
}

/// The collar bone of `aim`'s arm turned back by `Aim::shoulder`
/// (`turned_back`).
fn shoulder_turn(globals: &[Frame], arms: &AimArms, aim: &Aim) -> Option<(usize, Quat)> {
    let collar = match aim.side {
        Side::Right => arms.collars[0]?,
        Side::Left => arms.collars[1]?,
    };
    turned_back(globals, (arms, aim), collar, aim.shoulder * aim.weight)
}

/// The chest turned so the side of `aim`'s arm goes back, by `Aim::chest`
/// (`turned_back`).
fn chest_turn(globals: &[Frame], arms: &AimArms, aim: &Aim) -> Option<(usize, Quat)> {
    turned_back(globals, (arms, aim), arms.chest?, aim.chest * aim.weight)
}

/// How much of the target's height (its pitch from the gun-side shoulder)
/// the chest bows toward before the arms place a rifle at the shoulder
/// (`Aim::butt`): the stock then goes up and down with the shoulder, and the
/// gun pivots about the stock for the rest.
const CHEST_BOW: f32 = 0.5;

/// The chest bowed toward `aim`'s target by `CHEST_BOW` of its pitch from
/// the gun-side shoulder, about the level axis square to it. Only for a gun
/// held at the shoulder (`Aim::butt`), not held up before the eye.
fn chest_bow(globals: &[Frame], arms: &AimArms, aim: &Aim) -> Option<(usize, Quat)> {
    let (_, raised) = aim.butt.filter(|_| aim.hold.is_none())?;
    let chest = arms.chest?;
    let way = (aim.target - globals[arms.upper(aim.side)].position).try_normalize()?;
    let right = way.cross(Vec3::Z).try_normalize()?;
    let pitch = way.z.clamp(-1.0, 1.0).asin() * CHEST_BOW * aim.weight * raised;
    let turn = Quat::from_axis_angle(right, pitch);
    Some((chest, (turn * globals[chest].rotation).normalize()))
}

/// Where a rifle's stock (`Aim::butt`) sits from the gun-side shoulder
/// joint (metres): ahead along the aim (level), up, and toward the body's
/// middle.
pub const POCKET: [f32; 3] = [0.12, 0.01, 0.045];

/// Where the node the head hangs from (`headhook`) stands from the right
/// shoulder joint at rest on Carth's body (`p_carthbb`), where `POCKET` was
/// fitted (metres): up, and toward the body's middle. On a body whose head
/// hangs elsewhere from its shoulder, the pocket moves as far, so the stock
/// comes up toward the cheek as it does on Carth. A player woman's body
/// (`pfbal`) hangs its head 4.9 cm higher and 0.3 cm further in. The rest
/// pose is used, not the pose of the moment, so that breathing, the head's
/// hold and a shot's turns do not move the pocket.
const POCKET_FOR_HEAD: [f32; 2] = [0.0568, 0.1761];

/// The nearest (metres) a gun's grip stands ahead of the gun-side shoulder
/// joint while its stock is in the shoulder (`POCKET`). A gun whose rear end
/// is less than `GRIP_NEAREST - POCKET[0]` (14.5 cm) behind its grip, as the
/// blaster carbine's is (6.5 cm), is held that much further out, so the
/// trigger arm is not folded up against the shoulder and its forearm stays
/// out of the chest (`kjk_game::weapons::GunShape::seat`). The blaster
/// rifle's grip stands 27.4 cm ahead, so it is not moved.
pub const GRIP_NEAREST: f32 = 0.265;

/// How far (degrees) above the side pointing out from the body a rifle's
/// trigger elbow swings while the rifle is raised to the shoulder, aimed
/// level. Under 0 it swings below that side. At -50 the elbow points down
/// and a little out, as a trained shooter tucks it. On Carth's body the
/// upper arm then stands 41 degrees from hanging straight down, and the
/// elbow 22 cm below the shoulder joint. The trigger wrist is bent 74
/// degrees from its rest.
///
/// At 0 the elbow swings straight out to the side, and it sticks out from
/// the body seen in third person. The upper arm then stands 80 degrees from
/// hanging straight down, with the elbow 5 cm below the shoulder joint and
/// the wrist bent 120 degrees. That keeps the forearm 2.8 cm outside the
/// chest. With the elbow down, the blaster rifle's forearm lies against the
/// chest and goes up to 4.4 cm into its surface. The blaster rifle's grip
/// stands only 27 cm ahead of the shoulder joint, so the arm is folded
/// tightly and has no room to clear the chest with the elbow down. At -70
/// the forearm goes 7.3 cm in.
const ELBOW_UP_DEG: f32 = -50.0;
/// How many degrees higher the elbow swings for each degree the aim goes
/// down: the chest bows toward a low target and would bring the elbow down
/// with it.
const ELBOW_UP_PER_PITCH: f32 = 0.5;

/// How many times the place of a rifle at the shoulder is found again
/// from where the last one left its muzzle (`aim_turns`).
const POCKET_STEPS: usize = 3;

/// `direction` (unit) lifted by a kick of `kick` radians: turned up about
/// its level side, or down for a negative kick, never past `STEEPEST` from
/// level either way.
pub fn kicked(direction: Vec3, kick: f32) -> Vec3 {
    let side = direction.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
    let pitch = direction.z.clamp(-1.0, 1.0).asin();
    let kick = kick.clamp((-STEEPEST - pitch).min(0.0), (STEEPEST - pitch).max(0.0));
    Quat::from_axis_angle(side, kick) * direction
}

/// The turns (globals) of `aim`'s arm: the hand turned so the barrel runs
/// along the kicked aim at the target with the gun upright, the arm bent
/// to carry the wrist forward and back from `wrist` (where the hand stood
/// before the shoulder was pushed back), or the muzzle to its hold, or a
/// rifle's stock (`Aim::butt`) into the shoulder (`POCKET` from
/// `shoulder`, where the joint stood before the shot pushed it) and back
/// by the shot's push. Also how far the kick moved the muzzle, backwards:
/// added to where the muzzle ends, it gives where the muzzle would stand
/// without the kick.
fn aim_turns(
    globals: &[Frame],
    arms: &AimArms,
    aim: &Aim,
    (wrist, shoulder): (Vec3, Vec3),
) -> (Vec<(usize, Quat)>, Vec3) {
    let ([upper, fore, hand], weapon) = match aim.side {
        Side::Right => (arms.right, arms.weapon),
        Side::Left => match (arms.left, arms.left_weapon) {
            (Some((left, _)), Some(weapon)) => (left, weapon),
            _ => return (Vec::new(), Vec3::ZERO),
        },
    };
    let hand_frame = globals[hand];
    let gun = globals[weapon].rotation;
    // From where the muzzle will be: the pose's, or on its way to the hold.
    let muzzle = globals[weapon].point(aim.muzzle);
    let from = aim
        .hold
        .map_or(muzzle, |hold| muzzle.lerp(hold, aim.weight));
    let Some(now) = basis(gun * aim.barrel, gun * aim.up) else {
        return (Vec::new(), Vec3::ZERO);
    };
    let mut direction = (aim.target - from).normalize_or_zero();
    // A rifle at the shoulder: its stock in the shoulder, its barrel from
    // the muzzle that leaves to the target.
    let butt = aim.butt.filter(|_| aim.hold.is_none());
    let pocket = |direction: Vec3| {
        let level = (direction * Vec3::new(1.0, 1.0, 0.0)).normalize_or(Vec3::Y);
        let [ahead, up, inward] = POCKET;
        let toward_middle = match aim.side {
            Side::Right => level.cross(Vec3::Z) * -1.0,
            Side::Left => level.cross(Vec3::Z),
        };
        let [up, inward] = match arms.head {
            Some([high, within]) => {
                let [carth_high, carth_within] = POCKET_FOR_HEAD;
                [up + high - carth_high, inward + within - carth_within]
            }
            None => [up, inward],
        };
        shoulder + level * ahead + Vec3::Z * up + toward_middle * inward
    };
    if let Some((butt, _)) = butt {
        let (stock, muzzle) = (globals[weapon].point(butt), muzzle);
        for _ in 0..POCKET_STEPS {
            let Some(steady) = basis(direction, Vec3::Z) else {
                break;
            };
            let placed = pocket(direction) + steady * now.inverse() * (muzzle - stock);
            direction = (aim.target - placed).normalize_or(direction);
        }
    }
    let kicked = match aim.view {
        Some(view) => {
            Quat::from_axis_angle(view.right.normalize_or(Vec3::X), aim.kick.0) * direction
        }
        None => kicked(direction, aim.kick.0),
    };
    let Some(wanted) = basis(kicked, aim.upright) else {
        return (Vec::new(), Vec3::ZERO);
    };
    let turn = Quat::IDENTITY.slerp(wanted * now.inverse(), aim.weight);
    // The hand turned as it would be without the kick up.
    let steady = basis(direction, aim.upright).map_or(turn, |wanted| {
        Quat::IDENTITY.slerp(wanted * now.inverse(), aim.weight)
    });
    let at = hand_frame.position;
    let held = wrist + direction * ((aim.forward - aim.kick.1) * aim.weight);
    // How far the kick's tip moves the muzzle: all of it about the wrist,
    // none of it about the muzzle (`Aim::kick_pivot`).
    let tipped =
        (1.0 - aim.kick_pivot.clamp(0.0, 1.0)) * (turn * (muzzle - at) - steady * (muzzle - at));
    let moved = match (aim.hold, butt) {
        // The muzzle as the hand turned but for the kick carries it, moved
        // onto the hold: the kick tips it from there about its pivot.
        (Some(hold), _) => {
            let carried = turn * (muzzle - at) - tipped;
            wrist.lerp(hold - carried - direction * aim.kick.1, aim.weight)
        }
        // The stock as the hand turned fully carries it, moved into the
        // shoulder and back by the push, as far as the gun is raised.
        (None, Some((butt, raised))) => {
            let carried = wanted * now.inverse() * (globals[weapon].point(butt) - at);
            let shouldered = pocket(direction) - carried - direction * aim.kick.1;
            held.lerp(wrist.lerp(shouldered, aim.weight), raised)
        }
        (None, None) => held,
    };
    let unkicked = match aim.hold {
        Some(_) => direction * (aim.kick.1 * aim.weight) - tipped,
        None => {
            direction * (aim.kick.1 * aim.weight) + (steady * (muzzle - at) - turn * (muzzle - at))
        }
    };
    // A rifle at the shoulder swings its elbow down and a little out to the
    // side, as far as it is raised (`ELBOW_UP_DEG`). Any other gun's elbow
    // swings toward the way `Aim::elbow` gives, if any.
    let level = (direction * Vec3::new(1.0, 1.0, 0.0)).normalize_or(Vec3::Y);
    // The way out to the arm's side and the way down: the view's before the
    // own eyes (`ViewFrame`), else the aim's level side and the world's
    // down.
    let (out, down) = match aim.view {
        Some(view) => (view.out(aim.side), view.down()),
        None => match aim.side {
            Side::Right => (level.cross(Vec3::Z), Vec3::NEG_Z),
            Side::Left => (-level.cross(Vec3::Z), Vec3::NEG_Z),
        },
    };
    // A gun held up where the arm, or the support hand, would not reach is
    // drawn in toward the chest until both reach it (`reach_shift`).
    let moved = match aim.hold {
        Some(_) => {
            moved
                + reach_shift(
                    globals,
                    arms,
                    aim,
                    (moved, turn, at),
                    ([upper, fore, hand], weapon),
                )
        }
        None => moved,
    };
    let steep = aim.view.map_or(0.0, ViewFrame::steep);
    let pole = butt
        .map(|(_, raised)| {
            let pitch = direction.z.clamp(-1.0, 1.0).asin();
            let up = (ELBOW_UP_DEG.to_radians() - pitch * ELBOW_UP_PER_PITCH)
                .clamp(-std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
            (out * up.cos() + Vec3::Z * up.sin(), raised * aim.weight)
        })
        .or_else(|| {
            let (angle, share) = aim.elbow?;
            let hip = out * angle.sin() + down * angle.cos() - level * aim.elbow_back;
            Some((hip, share.clamp(0.0, 1.0).max(steep) * aim.weight))
        })
        .or_else(|| {
            let view = aim.view?;
            Some((view.elbow_way(aim.side), steep * aim.weight))
        });
    let mut turns = bend_toward(globals, [upper, fore], (at, moved), (down, pole))
        .map_or_else(Vec::new, Vec::from);
    turns.push((hand, (turn * hand_frame.rotation).normalize()));
    let turns = match aim.stow.filter(|stow| stow.share > 0.0) {
        Some(stow) => {
            let holstered = stowed_turns(globals, ([upper, fore, hand], weapon), aim, stow);
            [upper, fore, hand]
                .into_iter()
                .map(|bone| {
                    let of = |turns: &[(usize, Quat)]| {
                        turns
                            .iter()
                            .find(|(at, _)| *at == bone)
                            .map_or(globals[bone].rotation, |&(_, rotation)| rotation)
                    };
                    let (aimed, held) = (of(&turns), of(&holstered));
                    (bone, aimed.slerp(held, stow.share).normalize())
                })
                .collect()
        }
        None => turns,
    };
    (turns, unkicked)
}

/// How far out to its side from straight down the trigger elbow of a gun
/// carried in both hands swings (degrees), and how far back it swings, as a
/// share of that way's length. The carry is the low ready of a body seen
/// from outside (`Ease`). The swing is about the line from the shoulder to
/// the wrist, so the hand keeps its place. The sides are the body's own:
/// out along the line through its two shoulders, and back square to it.
///
/// Without this swing, the elbow keeps the side the aimed pose left it on,
/// turned as the hand moves to the carry. On guns whose grip stands far
/// along them from their seat, the elbow then hangs straight under the
/// shoulder, and the forearm runs through the belly to the hand. The forearm
/// of the blaster carbine with the scope then goes 6.7 cm into Carth's body,
/// and the bowcaster's 7.0 cm. With these numbers the forearm of every K1
/// gun held in both hands goes 3.9 cm into the body at most. The blaster
/// rifle's elbow moves 3.9 cm, and its hand keeps its place.
const CARRY_ELBOW_OUT_DEG: f32 = 37.0;
const CARRY_ELBOW_BACK: f32 = 1.1;

/// The nearest (metres, along the barrel from the grip) the support hand
/// comes to the grip of a gun carried in both hands, when its arm does not
/// reach the place it holds the gun at (`carried_support`).
const CARRIED_SUPPORT_NEAREST: f32 = 0.12;

/// How far back along its barrel (metres, toward the grip) the support
/// hand of a gun carried by a body seen from outside (`Aim::ease`) would
/// have to hold it so that its arm reaches: the least way back from the
/// place `Aim::support` names, and no nearer the grip than
/// `CARRIED_SUPPORT_NEAREST`. None for a gun that is not carried so, which
/// is held at the place named.
///
/// A carried gun is not drawn in toward the chest to meet the support hand,
/// as a gun looked through the own eyes is (`reach_shift`). Drawn in, a
/// long gun at the low ready would come up to 12 cm nearer the chest, and
/// its trigger hand would stand against the belly with the forearm through
/// the body. The carried gun keeps its place, and the support hand comes
/// back along it instead.
///
/// The middle of the palm comes no further from the shoulder than the arm
/// is long (upper arm and forearm). The wrist then stands about 3 cm
/// nearer, and the elbow stays bent by about 35°. Before, the palm reached
/// 4.5 cm further (`PALM_REACH_M`), and the arm stood dead straight under a
/// ready rifle.
fn carried_back(
    globals: &[Frame],
    arms: &AimArms,
    left: [usize; 3],
    (aim, support): (&Aim, Vec3),
) -> Option<f32> {
    aim.ease
        .filter(|ease| ease.share > 0.0 && aim.view.is_none())?;
    let barrel = aim.barrel.try_normalize()?;
    let most = (support.dot(barrel) - CARRIED_SUPPORT_NEAREST).max(0.0);
    if most <= 0.0 {
        return Some(0.0);
    }
    let (shoulder, reach) = arm_reach(globals, left);
    let gun = globals[arms.weapon];
    // Closed-form ray-sphere intersection along `p(t) = gun.point(support) - dir * t`
    // for `t` in `[0, most]`: exact O(1) and finds interior reachable intervals too.
    let p0 = gun.point(support);
    let dir = (gun.rotation * barrel).normalize_or_zero();
    let d = p0 - shoulder;
    let c = d.length_squared() - reach * reach;
    if c <= 0.0 {
        return Some(0.0);
    }
    let b = d.dot(dir);
    let disc = b * b - c;
    let back = if disc >= 0.0 {
        let root = disc.sqrt();
        let lo = b - root;
        let hi = b + root;
        if lo <= most && hi >= 0.0 {
            lo.clamp(0.0, most)
        } else {
            b.clamp(0.0, most)
        }
    } else {
        b.clamp(0.0, most)
    };
    Some(back)
}

/// Where the support hand holds a gun (its own space): the place
/// `Aim::support` names, moved `back` metres along the barrel toward the
/// grip, as far as the gun is carried (`Ease::share`). So the place does
/// not jump as the gun goes down to the carry.
fn carried_support((aim, support): (&Aim, Vec3), back: f32) -> Vec3 {
    let share = aim.ease.map_or(0.0, |ease| ease.share.clamp(0.0, 1.0));
    match aim.barrel.try_normalize() {
        Some(barrel) if aim.view.is_none() => support - barrel * (back * share),
        _ => support,
    }
}

/// How long (seconds, the time constants) the support hand's place on a
/// carried gun takes to move toward the grip, and away from it
/// (`SupportPlace`). It moves toward the grip quickly, since the arm does
/// not reach the gun otherwise. It moves away from the grip only while no
/// shot's kick moves the gun, and gently.
const SUPPORT_PLACE_S: (f32, f32) = (0.05, 0.3);

/// The support hand's place on a carried gun over time (`carried_back`):
/// how far back along the barrel it holds the gun (metres), as of when
/// (ms).
///
/// The hand keeps this place through a shot and moves with the gun. If the
/// place were found anew every frame for the gun as the shot's kick had
/// moved it, an arm at the end of its reach would hold the same place in
/// the air while the gun slid back and forth through the hand. On a rifle
/// fired without [Aim] held, the gun and the trigger hand would kick while
/// the support hand stood still.
#[derive(Debug, Clone, Copy, Default)]
struct SupportPlace {
    back: f32,
    ms: Option<f32>,
}

impl SupportPlace {
    /// Followed toward `wanted` at `ms`: how far back the hand holds the
    /// gun now. None for `wanted` forgets the place. While a shot's kick
    /// moves the gun (`kicked`), the place does not move away from the
    /// grip, so the hand stays where it is on the gun. The first pose, and
    /// one after a gap or back in time, takes `wanted` whole.
    fn follow(&mut self, wanted: Option<f32>, kicked: bool, ms: f32) -> f32 {
        let Some(wanted) = wanted else {
            *self = SupportPlace::default();
            return 0.0;
        };
        let seconds = self.ms.map(|was| (ms - was) / 1000.0);
        self.ms = Some(ms);
        match seconds {
            Some(seconds) if (0.0..=HIP_GAP_S).contains(&seconds) => {
                let over = if wanted > self.back {
                    Some(SUPPORT_PLACE_S.0)
                } else {
                    (!kicked).then_some(SUPPORT_PLACE_S.1)
                };
                if let Some(over) = over {
                    self.back += (wanted - self.back) * (1.0 - (-seconds / over).exp());
                }
            }
            _ => self.back = wanted,
        }
        self.back
    }
}

/// How near its full reach an arm may be asked to stretch before the gun it
/// holds is drawn in toward the chest (`reach_shift`), as a share of the
/// reach.
const REACH_KEEP: f32 = 0.999;
/// How far a support hand reaches past its wrist to the middle of its palm,
/// which holds the gun (metres): half the way to the knuckles and a little
/// out toward the palm's face (`PALM`).
const PALM_REACH_M: f32 = 0.045;
/// The farthest a gun is drawn in toward the chest so that the arms reach
/// it (metres).
const REACH_SHIFT_MOST_M: f32 = 0.3;

/// Where an arm's shoulder stands, and how far its wrist reaches from it:
/// the upper arm's length and the forearm's (metres).
fn arm_reach(globals: &[Frame], [upper, fore, hand]: [usize; 3]) -> (Vec3, f32) {
    let (shoulder, elbow, wrist) = (
        globals[upper].position,
        globals[fore].position,
        globals[hand].position,
    );
    (shoulder, shoulder.distance(elbow) + elbow.distance(wrist))
}

/// How far to move a gun held up so that its arms reach it (metres, model
/// space). The gun's hand goes to `wrist`, turned by `turn` from where it
/// stands (`at`). The support hand holds the gun at `Aim::support`, if the
/// gun has one and the hand has not let go of it. Where either arm would
/// have to stretch past its reach, the gun is drawn in toward the middle
/// between the shoulders, as far as that arm needs and at most
/// `REACH_SHIFT_MOST_M`. A gun both arms reach is not moved.
///
/// Without this move, a support hand that cannot reach would hang beside the
/// gun. Looking steeply up, the left hand would then float beside a
/// bowcaster or a light repeater, and the left gun of a pair would hang
/// lower than the right one.
fn reach_shift(
    globals: &[Frame],
    arms: &AimArms,
    aim: &Aim,
    (wrist, turn, at): (Vec3, Quat, Vec3),
    (arm, weapon): ([usize; 3], usize),
) -> Vec3 {
    if audit_off("shift") {
        return Vec3::ZERO;
    }
    let (shoulder, reach) = arm_reach(globals, arm);
    let solve = |support: Option<(Vec3, Vec3, f32)>| -> Vec3 {
        let reached = |by: Vec3| {
            (wrist + by).distance(shoulder) <= reach * REACH_KEEP
                && support.is_none_or(|(held, shoulder, reach)| {
                    (held + by).distance(shoulder) <= reach * REACH_KEEP
                })
        };
        if reached(Vec3::ZERO) {
            return Vec3::ZERO;
        }
        let middle = support.map_or(shoulder, |(_, left, _)| (shoulder + left) / 2.0);
        let Some(way) = (middle - wrist).try_normalize() else {
            return Vec3::ZERO;
        };
        // Exact O(1) ray-sphere entry along `way` for each constrained arm.
        let entry = |p: Vec3, center: Vec3, r: f32| -> Option<(f32, f32)> {
            let d = p - center;
            let r = r * REACH_KEEP;
            let c = d.length_squared() - r * r;
            let b = d.dot(way);
            let disc = b * b - c;
            if disc < 0.0 {
                return None;
            }
            let root = disc.sqrt();
            Some(((-b - root).max(0.0), (-b + root).max(0.0)))
        };
        let t = match (
            entry(wrist, shoulder, reach),
            support.map(|(held, sh, r)| entry(held, sh, r)),
        ) {
            (Some((lo, hi)), None) if lo <= hi => lo.min(REACH_SHIFT_MOST_M),
            (Some((lo1, hi1)), Some(Some((lo2, hi2)))) => {
                let lo = lo1.max(lo2);
                let hi = hi1.min(hi2);
                if lo <= hi {
                    lo.min(REACH_SHIFT_MOST_M)
                } else {
                    REACH_SHIFT_MOST_M
                }
            }
            _ => REACH_SHIFT_MOST_M,
        };
        way * t
    };
    let gun_only = solve(None);
    // Only a gun looked through the own eyes is drawn in for its support
    // hand. A gun carried by a body seen from outside keeps its place, and
    // the support hand comes back along it instead (`carried_support`).
    let keeps = 1.0 - aim.support_free.clamp(0.0, 1.0);
    let support = aim
        .support
        .filter(|_| aim.side == Side::Right && keeps > 0.0 && aim.view.is_some())
        .zip(arms.left)
        .map(|(support, (left, _))| {
            let (shoulder, reach) = arm_reach(globals, left);
            let held = wrist + turn * (globals[weapon].point(support) - at);
            (held, shoulder, reach + PALM_REACH_M)
        });
    match support {
        Some(sup) if keeps < 1.0 => gun_only.lerp(solve(Some(sup)), keeps),
        Some(sup) => solve(Some(sup)),
        None => gun_only,
    }
}

/// How far (radians) the collar of an arm that holds a gun up before the
/// eyes may turn toward a hold the arm cannot reach (`hold_collars`).
const HOLD_COLLAR_MOST: f32 = 40.0 * std::f32::consts::PI / 180.0;

/// The collars' global turns that bring the shoulders toward a gun held up
/// before the eyes it is looked through (`Aim::hold` with `Aim::view`),
/// where an arm falls short of it: the gun hand's collar toward its wrist's
/// place, and the support hand's toward the place it holds the gun at
/// (`Aim::support`). Each turns as far as its arm falls short, at most
/// `HOLD_COLLAR_MOST`, and by the hold's weight. An arm that reaches its
/// place turns nothing.
///
/// Looking up, the gun follows the look, but the shoulders stay with the
/// chest, which leans back only half as far (`angles::player_angles`). Past
/// about 45° up, the support arm cannot reach a gun held in both hands, and
/// the left arm cannot reach the left pistol of a pair. Drawn in toward the
/// chest alone (`reach_shift`), the gun would then come right before the eye
/// and cover the screen. So the shoulders shrug toward the gun first.
///
/// The places are the ones `aim_turns` reaches for, without the shot's
/// kick, so a shot does not move the collars.
fn hold_collars(
    globals: &[Frame],
    arms: &AimArms,
    aim: &Aim,
    wrist: Vec3,
    limits: CollarLimits,
) -> [Option<(usize, Quat)>; 2] {
    let (Some(hold), Some(_)) = (aim.hold, aim.view) else {
        return [None; 2];
    };
    let stow_keep = 1.0 - aim.stow.map_or(0.0, |stow| stow.share.clamp(0.0, 1.0));
    let most = limits.hold_most_rad * aim.weight.clamp(0.0, 1.0) * stow_keep;
    if most <= 0.0 {
        return [None; 2];
    }
    let (arm, weapon, collar) = match aim.side {
        Side::Right => (arms.right, arms.weapon, arms.collars[0]),
        Side::Left => match (arms.left, arms.left_weapon) {
            (Some((left, _)), Some(weapon)) => (left, weapon, arms.collars[1]),
            _ => return [None; 2],
        },
    };
    let [upper, fore, hand] = arm;
    let gun = globals[weapon].rotation;
    let muzzle = globals[weapon].point(aim.muzzle);
    let from = muzzle.lerp(hold, aim.weight);
    let direction = (aim.target - from).normalize_or_zero();
    let (Some(now), Some(wanted)) = (
        basis(gun * aim.barrel, gun * aim.up),
        basis(direction, aim.upright),
    ) else {
        return [None; 2];
    };
    let turn = Quat::IDENTITY.slerp(wanted * now.inverse(), aim.weight);
    let at = globals[hand].position;
    let placed = wrist.lerp(hold - turn * (muzzle - at), aim.weight);
    let mut turns = [None; 2];
    if let Some(collar) = collar {
        turns[0] = collar_toward(
            globals,
            [collar, upper, fore, hand],
            placed,
            most,
            limits.most_rise_m,
        );
    }
    // The support hand holds the gun with its palm, which reaches
    // `PALM_REACH_M` past its wrist.
    let support = aim
        .support
        .filter(|_| aim.side == Side::Right && aim.support_free < 1.0)
        .zip(arms.left)
        .zip(arms.collars[1]);
    if let Some(((support, (left, _)), collar)) = support {
        let held = placed + turn * (globals[weapon].point(support) - at);
        let shoulder = globals[left[0]].position;
        let wrist = held - (held - shoulder).normalize_or_zero() * PALM_REACH_M;
        let most = most * (1.0 - aim.support_free.clamp(0.0, 1.0));
        turns[1] = collar_toward(
            globals,
            [collar, left[0], left[1], left[2]],
            wrist,
            most,
            limits.most_rise_m,
        );
    }
    turns
}

/// The turns (globals) of an arm whose hand holds its gun where it sits in
/// its holster (`Stowed`): the hand turned so the gun in it lies as the
/// holstered one does, the arm bent to carry the muzzle onto its muzzle.
fn stowed_turns(
    globals: &[Frame],
    ([upper, fore, hand], weapon): ([usize; 3], usize),
    aim: &Aim,
    stow: Stowed,
) -> Vec<(usize, Quat)> {
    let (rotation, position) = stow.place;
    let holster = globals[stow.node].then(Frame { rotation, position });
    let gun = globals[weapon].rotation;
    let (Some(now), Some(wanted)) = (
        basis(gun * aim.barrel, gun * aim.up),
        basis(holster.rotation * aim.barrel, holster.rotation * aim.up),
    ) else {
        return Vec::new();
    };
    let turn = wanted * now.inverse();
    let wrist = globals[hand].position;
    let carried = turn * (globals[weapon].point(aim.muzzle) - wrist);
    let reach = holster.point(aim.muzzle) - carried;
    let mut turns = bend(globals, [upper, fore], wrist, reach).map_or_else(Vec::new, Vec::from);
    turns.push((hand, (turn * globals[hand].rotation).normalize()));
    turns
}

/// `point` mirrored across the upright plane along `way` (the aim) through
/// the middle between the shoulders (`AimArms`' upper arms): the guns side
/// by side along the aim, however JA's one-handed stance turns the chest.
fn mirrored(globals: &[Frame], arms: &AimArms, (point, way): (Vec3, Vec3)) -> Option<Vec3> {
    let (right, left) = (
        globals[arms.right[0]].position,
        globals[arms.left?.0[0]].position,
    );
    let across = way.cross(Vec3::Z).try_normalize()?;
    let middle = (left + right) / 2.0;
    Some(point - across * 2.0 * (point - middle).dot(across))
}

/// Where the palm's middle lies: a share of the way from the wrist to the
/// knuckles, and out from the bones toward the palm's face (metres).
const PALM: (f32, f32) = (0.5, 0.02);
/// The least finger curl (metres, tips off the line of the hand) that shows
/// which way the palm faces.
const CURL: f32 = 0.005;
/// The steepest a kick takes a barrel (radians from level).
const STEEPEST: f32 = 85.0 * std::f32::consts::PI / 180.0;

/// The left arm's turns (globals) holding the gun at `support` (`Aim`) the
/// way `Aim::support_way` says: under a rifle, the palm against it from
/// below and the fingers across it and a little forward, round its far
/// side; beside a pistol's grip, the palm against the grip's left side and
/// the fingers round its front. The fingers curl from straight, as the pose
/// has them, when `curl` says so, and the arm is bent to carry the wrist
/// there.
fn support_turns(
    globals: &[Frame],
    arms: &AimArms,
    (left, fingers): ([usize; 3], [[usize; 2]; 4]),
    (aim, support): (&Aim, Vec3),
    curl: bool,
) -> Vec<(usize, Quat)> {
    let [upper, fore, hand] = left;
    let gun = globals[arms.weapon];
    let (barrel, up) = (gun.rotation * aim.barrel, gun.rotation * aim.up);
    // The hand as the pose has it: along it to the knuckles, and the side
    // its fingers curl to, the palm's face.
    let mean = |end: usize| {
        fingers
            .iter()
            .map(|f| globals[f[end]].position)
            .sum::<Vec3>()
            / 4.0
    };
    let (knuckles, tips) = (mean(0), mean(1));
    let wrist = globals[hand].position;
    let along = knuckles - wrist;
    let square = |v: Vec3| v - along.normalize_or_zero() * v.dot(along.normalize_or_zero());
    // The palm's face, square to the row of knuckles from the index finger
    // (the one nearest the thumb) to the little finger. A left palm faces
    // the way that row crossed with the hand's length points. Without a
    // thumb, the way the fingers curl shows it, and fingers too straight
    // to show it leave the palm facing the gun's up.
    let base = |finger: [usize; 2]| globals[finger[0]].position;
    let row = arms.left_thumb.map(|thumb| {
        let thumb = globals[thumb].position;
        let by_thumb = |a: &&[usize; 2], b: &&[usize; 2]| {
            base(**a)
                .distance(thumb)
                .total_cmp(&base(**b).distance(thumb))
        };
        let (index, little) = (
            fingers.iter().min_by(by_thumb),
            fingers.iter().max_by(by_thumb),
        );
        index.zip(little).map(|(i, l)| base(*l) - base(*i))
    });
    let face = row
        .flatten()
        .map(|row| square(row.cross(along)))
        .filter(|face| face.length() > 1e-4)
        .or_else(|| Some(square(tips - knuckles)).filter(|face| face.length() > CURL))
        .unwrap_or_else(|| square(up));
    let (way, facing) = aim.support_way.hand(barrel, up);
    let Some(now) = basis(along, face) else {
        return Vec::new();
    };
    let palm = along * PALM.0 + face.normalize_or_zero() * PALM.1;
    // The hand's turn and its wrist's place for a hand that runs along
    // `way` with its palm facing `facing`.
    let held = |way: Vec3| {
        let wanted = basis(way, facing)?;
        let turn = Quat::IDENTITY.slerp(wanted * now.inverse(), aim.weight);
        Some((turn, gun.point(support) - turn * palm))
    };
    // Before the own eyes the elbow hangs toward the arms' down, and a
    // steep look swings it there (`ViewFrame`).
    let (hang, pole) = match aim.view {
        Some(view) => {
            let steep = view.elbow_way(Side::Left);
            (view.down(), Some((steep, view.steep() * aim.weight)))
        }
        // Seen from outside, a pistol held in both hands swings the support
        // arm's elbow the way the gun arm's is swung (`Aim::elbow`),
        // mirrored to the left: down, out to the left side and a little
        // back. Without such a way, the support arm would keep the side its
        // elbow had in the body's own pose. A body that stood with its left
        // arm hanging behind its hip would then reach the pistol with the
        // elbow behind its back and the forearm through its trunk. A rifle's fore-end is held under the gun, and the carry
        // places that arm's elbow already.
        None => {
            let pole = (aim.support_way == SupportWay::Beside)
                .then_some(aim.elbow)
                .flatten()
                .map(|(angle, share)| {
                    let level = (barrel * Vec3::new(1.0, 1.0, 0.0)).normalize_or(Vec3::Y);
                    let out = -level.cross(Vec3::Z);
                    let way =
                        out * angle.sin() + Vec3::NEG_Z * angle.cos() - level * aim.elbow_back;
                    (way, share.clamp(0.0, 1.0) * aim.weight)
                });
            (Vec3::NEG_Z, pole)
        }
    };
    // Seen from outside, a pistol's support hand does not bend at the wrist
    // by more than `SUPPORT_WRIST_MOST_DEG`. The hand's way is given
    // against the gun, and the forearm comes from wherever the elbow
    // stands. Where the two would meet at a sharper angle, the hand turns
    // toward the forearm's line until they do not. Its fingers then run
    // across the front of the other hand's fingers, as a shooter's do.
    //
    // Before the own eyes the hand runs forward along the gun and 37° down.
    // On a body seen from outside the forearm comes up to the grip from the
    // elbow below and to the left. The same hand way would bend that wrist
    // by 62° to 69°, which looks like a broken wrist.
    let way = match (aim.view, aim.support_way, held(way)) {
        (None, SupportWay::Beside, Some((_, at))) => {
            let shoulder = globals[upper].position;
            let lengths = (
                globals[fore].position.distance(shoulder),
                wrist.distance(globals[fore].position),
            );
            let toward = pole.map_or(hang, |(way, _)| way);
            let elbow = elbow_place(shoulder, at, lengths, toward);
            let forearm = (at - elbow).normalize_or(way);
            let given = way.normalize_or(forearm);
            let bend = given.angle_between(forearm);
            let most = SUPPORT_WRIST_MOST_DEG.to_radians();
            if bend > most {
                let share = (1.0 - most / bend) * aim.weight.clamp(0.0, 1.0);
                given.lerp(forearm, share).normalize_or(given)
            } else {
                given
            }
        }
        _ => way,
    };
    let Some((turn, target)) = held(way) else {
        return Vec::new();
    };
    let moved = wrist.lerp(target, aim.weight);
    let mut turns = bend_toward(globals, [upper, fore], (wrist, moved), (hang, pole))
        .map_or_else(Vec::new, Vec::from);
    turns.push((hand, (turn * globals[hand].rotation).normalize()));
    // The fingers close round the gun: each turns toward the palm about
    // the hand's width, its last joint further. Fingers already closed
    // turn with the hand.
    let (length, palm) = (turn * along, turn * face);
    if !curl {
        for node in fingers.iter().flatten() {
            turns.push((*node, (turn * globals[*node].rotation).normalize()));
        }
    } else if let Some(axis) = length.cross(palm).try_normalize() {
        let [first, last] =
            FINGER_CURL.map(|deg| Quat::from_axis_angle(axis, deg.to_radians() * aim.weight));
        for [root, tip] in fingers {
            turns.push((root, (first * turn * globals[root].rotation).normalize()));
            let tip_turn = last * first * turn * globals[tip].rotation;
            turns.push((tip, tip_turn.normalize()));
        }
    }
    turns
}

/// The most a pistol's support hand bends at the wrist on a body seen from
/// outside (degrees between the forearm's line and the hand's,
/// `support_turns`). A shooter's support wrist is canted about this far.
const SUPPORT_WRIST_MOST_DEG: f32 = 35.0;

/// Where the elbow of an arm stands whose shoulder is at `shoulder` and
/// whose wrist is at `wrist`: on the side of the line between them that
/// `toward` points to. `lengths` are the upper arm's and the forearm's
/// (metres). An arm too short to reach is taken as straight.
fn elbow_place(shoulder: Vec3, wrist: Vec3, (upper, fore): (f32, f32), toward: Vec3) -> Vec3 {
    let reach = wrist - shoulder;
    let Some(along) = reach.try_normalize() else {
        return shoulder;
    };
    let far = reach.length().min((upper + fore) * 0.9999).max(1e-4);
    let ahead = ((upper * upper - fore * fore + far * far) / (2.0 * far)).clamp(-upper, upper);
    let out = (upper * upper - ahead * ahead).max(0.0).sqrt();
    let side = (toward - along * toward.dot(along)).normalize_or_zero();
    shoulder + along * ahead + side * out
}
/// How far (degrees) the support hand's fingers bend round a gun: at the
/// knuckles, and at the last joint on top of that.
const FINGER_CURL: [f32; 2] = [45.0, 55.0];

/// How far apart (metres) JA's hands are when both hold one hilt (its
/// two-handed saber stance has them 0.12 apart), and from how far apart
/// the left has let go (a one-handed swing spreads them 0.2 to 0.8): the
/// grip eases over the stretch between, so the hand leaves the hilt as
/// smoothly as JA's leaves the other.
const TWO_HANDED: (f32, f32) = (0.14, 0.3);
/// How far below the right hand's grip the left one holds a hilt both
/// hold (metres along it): a fist's width at least, as far as the pose
/// has it below that, at most `LOWEST`.
const FIST: f32 = 0.085;
const LOWEST: f32 = 0.12;
/// The left hand takes the hilt only from below the right's grip (metres
/// along it: from none at the first to all at the second), its own hilt
/// running the same way (the cosine between them: none to all), so it is
/// never pulled across the right fist nor turned over onto it (a staff's
/// far end, a reversed hand).
const BELOW: (f32, f32) = (0.0, -0.04);
const SAME_WAY: (f32, f32) = (0.3, 0.7);
/// How far (metres) the hilt may be from where the pose has the left hand
/// for it to take it fully, and from how far it does not.
const IN_REACH: (f32, f32) = (0.08, 0.15);
/// How near (metres) JA's left hand bolt may be to the line of the right
/// hand's hilt for JA's left fist to hold it fully, and from how far it
/// does not (`Retargeter::ja_hold`). Movie Duels' two-handed stances put it
/// 1 to 4.5 cm off the line, its one-handed ones 0.4 to 0.75 m.
const ON_HILT: (f32, f32) = (0.05, 0.1);
/// How near (metres) JA's left hand bolt is to the line of the hilt in the
/// right hand when the left hand holds it too, and from how far it does not
/// (`Retargeter::ja_second`). The same for the way along a short hilt and
/// along a staff's, and the cosine between both hands' hilts.
const HOLDS: (f32, f32) = (0.045, 0.085);
const HOLDS_BY: [(f32, f32); 2] = [(0.18, 0.26), (0.45, 0.55)];
const HOLDS_WAY: (f32, f32) = (0.1, 0.4);
/// From which cosine between a hilt hung on JA's left bolt and the right
/// hand's hilt JA's left fist starts to hold the hilt, and from which it
/// holds it fully: none at a right angle, all from 66 degrees in. Rey's
/// stance cups the right fist with the left at 57 degrees.
const ALONG_HILT: (f32, f32) = (0.0, 0.4);
/// From how far (metres) JA's tag bone has carried the hilt off its hand
/// the hilt starts to leave the KOTOR hand, and by how far it has wholly:
/// JA's dual and staff swings shift it 5 to 15 cm, which KOTOR's own grip
/// keeps in the hand; its throws and orbits carry it 0.6 to 2.7 m.
const DEPART: (f32, f32) = (0.12, 0.35);
/// Seconds the left hand takes to take a hilt or let it go.
const OFF_HAND_S: f32 = 0.15;
/// The fastest that taking a hilt turns the left arm of a body with fingers
/// where its clip is slower (radians each second).
const ARM_FOLLOWS: f32 = 11.0;
/// How much faster it may go for each second that the hand has held a hilt
/// wholly (radians each second), so that it follows every swing.
const ARM_FIRMER: f32 = 150.0;
/// How far JA's tag bone turns the blade from where JA's hand would carry
/// it before the hilt starts to turn in the KOTOR fist, and by how far the
/// hilt has turned round wholly (`Grip::fist`). Both are cosines of the
/// angle, which is 60 and 120 degrees. A hilt lies along the fist's line
/// either way round, so the nearer way is taken from a quarter turn on.
const REVERSED: (f32, f32) = (0.5, -0.5);

/// 0 at `from`, 1 at `to`, eased between (either way round).
fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The KOTOR node a player body's head hangs on. The head's middle is
/// `HEAD_ABOVE_HOOK` above it (metres).
const HEAD_HOOK: &str = "headhook";
const HEAD_ABOVE_HOOK: f32 = 0.12;
/// How near (metres) the head's middle a reach that carries the left hand
/// may bring its blade (`Reach::carries`): a head's radius of 0.11 m and a
/// hand's breadth more.
const HEAD_CLEAR: f32 = 0.2;
/// How much of a blade from its hilt (metres) is kept clear of the head.
const CLEAR_LENGTH: f32 = 1.0;
/// How many halvings find how far such a reach may go.
const CLEAR_STEPS: usize = 8;

/// How near the head's middle (node `head`, `HEAD_ABOVE_HOOK` above it)
/// the blades of the reaches that carry the left hand come in `globals`,
/// over their first `CLEAR_LENGTH`. None without a head node or such a
/// reach.
fn head_clearance(
    globals: &[Frame],
    head: Option<usize>,
    grips: &[&Grip],
    reach: &[Reach],
) -> Option<f32> {
    let middle = globals[head?].position + Vec3::Z * HEAD_ABOVE_HOOK;
    reach
        .iter()
        .filter(|reach| reach.carries && !reach.eye)
        .filter_map(|reach| {
            let weapon = globals[grips.get(reach.grip)?.weapon];
            let start = weapon.point(reach.origin);
            let end = start + (weapon.rotation * reach.along).normalize_or_zero() * CLEAR_LENGTH;
            Some(from_segment(middle, start, end))
        })
        .reduce(f32::min)
}

/// How far `point` is from the segment `a` to `b`.
fn from_segment(point: Vec3, a: Vec3, b: Vec3) -> f32 {
    let along = b - a;
    let t = (point - a).dot(along) / along.length_squared().max(f32::EPSILON);
    point.distance(a + along * t.clamp(0.0, 1.0))
}

/// How much (0 to 1) and where the left hand holds the right hand's hilt
/// (`grip`): as far as JA's hands are together (`near`,
/// `Retargeter::off_hand`), the hand is below the grip and the same way
/// round (`BELOW`, `SAME_WAY`), and the hilt is in reach of where the pose
/// has the hand, moved by `carried`, the right hand's reach (`IN_REACH`).
/// Where: the left hand's weapon node (`lhand`, where it would hold a hilt
/// of its own) on the hilt's axis, `FIST` to
/// `LOWEST` below the right's grip, and turned so its own hilt would run
/// along this one, rolled as the pose before the right hand's reach had
/// it (`as_ja`); given as the hand bone's frame. K1's hilts run up their
/// weapon node's +Z.
///
/// `ja`, JA's own pose's say (`Retargeter::ja_hold`), takes the place of
/// the three tests on the KOTOR pose when it is given: in a Movie Duels
/// stance the KOTOR left hand can come out level with the right fist or
/// above it, beside the blade, while JA's holds the hilt.
///
/// With a `shoulder` (the left shoulder's place, `Reach::both`), the hand
/// is turned about the hilt's axis so its wrist lies on the side of the
/// hilt toward that shoulder. Its turn round the hilt otherwise comes from
/// JA's pose, which with the hands apart says nothing about how a hand on
/// the hilt would hold it.
fn off_hand_hold(
    (as_ja, globals): (&[Frame], &[Frame]),
    grip: &Grip,
    ([_, _, hand], weapon): ([usize; 3], usize),
    (near, carried, ja): (f32, Vec3, Option<f32>),
    shoulder: Option<Vec3>,
) -> Option<(f32, Frame)> {
    let (was, hilt) = (as_ja[grip.weapon], globals[grip.weapon]);
    // The left weapon node in the hilt's space, as the pose has it.
    let posed = was.inverse().then(as_ja[weapon]);
    let way = posed.rotation * Vec3::Z;
    let along = Quat::from_rotation_arc(way, Vec3::Z);
    let held = hilt.then(Frame {
        rotation: (along * posed.rotation).normalize(),
        position: Vec3::Z * posed.position.z.clamp(-LOWEST, -FIST),
    });
    // The hand that puts its weapon node there.
    let palm = globals[hand].inverse().then(globals[weapon]);
    let mut wanted = held.then(palm.inverse());
    if let Some(shoulder) = shoulder
        && let Some(axis) = (hilt.rotation * Vec3::Z).try_normalize()
    {
        let flat = |v: Vec3| v - axis * v.dot(axis);
        let (wrist, toward) = (
            flat(wanted.position - held.position),
            flat(shoulder - held.position),
        );
        let fade = smooth(0.02, 0.08, toward.length());
        if fade > 0.0
            && let (Some(wrist), Some(toward)) = (wrist.try_normalize(), toward.try_normalize())
        {
            let angle = wrist.cross(toward).dot(axis).atan2(wrist.dot(toward)) * fade;
            let roll = Quat::from_axis_angle(axis, angle);
            wanted = Frame {
                rotation: (roll * wanted.rotation).normalize(),
                position: held.position + roll * (wanted.position - held.position),
            };
        }
    }
    let reach = wanted.position.distance(globals[hand].position + carried);
    let fit = near
        * ja.unwrap_or_else(|| {
            smooth(BELOW.0, BELOW.1, posed.position.z)
                * smooth(SAME_WAY.0, SAME_WAY.1, way.z)
                * smooth(IN_REACH.1, IN_REACH.0, reach)
        });
    fit.is_finite().then_some((fit, wanted))
}

/// How far apart (metres) JA's hands are when both hold its staff (0.35
/// to 0.43 in its attacks), and from how far apart the left has let go (its
/// one-handed stance and spins hold them 1 to 1.2 m apart).
const STAFF_HANDS: (f32, f32) = (0.45, 0.6);
/// How far along a K1 double-bladed hilt from its middle (metres) the left
/// fist may sit: the blades start 18.5 cm out, and a fist is `FIST` wide.
const STAFF_SPAN: (f32, f32) = (FIST, 0.185 - FIST / 2.0);
/// How far off the staff's line (metres) the pose may have the left hand
/// for it to take the staff fully, and from how far it does not.
const STAFF_LINE: (f32, f32) = (0.15, 0.3);

/// `off_hand_hold` for a double-bladed hilt held by its middle: K1's is
/// shorter than JA's (its blades start 0.37 m apart, JA's 0.58), so where
/// JA's hands hold JA's 35 to 43 cm apart the left hand takes K1's on the
/// same side of the right fist, as near the far blade as a fist goes
/// (`STAFF_SPAN`), as far as JA's hands are together (`near`) and the pose
/// has the left hand along the staff's line (`STAFF_LINE`); turned with
/// its own hilt along the staff, the way round nearer the pose's.
fn staff_hold(
    (as_ja, globals): (&[Frame], &[Frame]),
    grip: &Grip,
    ([_, _, hand], weapon): ([usize; 3], usize),
    near: f32,
) -> Option<(f32, Frame)> {
    let (was, hilt) = (as_ja[grip.weapon], globals[grip.weapon]);
    let posed = was.inverse().then(as_ja[weapon]);
    let way = posed.rotation * Vec3::Z;
    let along = Quat::from_rotation_arc(way, Vec3::Z * way.z.signum());
    let side = posed.position.z.signum();
    let at = posed.position.z.abs().clamp(STAFF_SPAN.0, STAFF_SPAN.1) * side;
    let held = hilt.then(Frame {
        rotation: (along * posed.rotation).normalize(),
        position: Vec3::Z * at,
    });
    let palm = globals[hand].inverse().then(globals[weapon]);
    let wanted = held.then(palm.inverse());
    let off_line = posed.position.truncate().length();
    let fit = near * smooth(STAFF_LINE.1, STAFF_LINE.0, off_line);
    fit.is_finite().then_some((fit, wanted))
}

/// Where the hand is that has its weapon node where the hand at `wanted` has
/// it, and that is turned as in the pose.
fn as_turned(globals: &[Frame], (hand, weapon): (usize, usize), wanted: Frame) -> Frame {
    let now = globals[hand];
    let palm = now.inverse().then(globals[weapon]).position;
    Frame {
        rotation: now.rotation,
        position: wanted.point(palm) - now.rotation * palm,
    }
}

/// The left arm's turns (globals) taking the hand `share` of the way from
/// the pose to `wanted` (its frame): the hand turned, the arm bent to carry
/// the wrist.
fn hold_turns(
    globals: &[Frame],
    [upper, fore, hand]: [usize; 3],
    wanted: Frame,
    share: f32,
) -> Option<Vec<(usize, Quat)>> {
    let wrist = globals[hand].position;
    let moved = wrist.lerp(wanted.position, share);
    let mut turns = bend(globals, [upper, fore], wrist, moved)?.to_vec();
    let turn = globals[hand].rotation.slerp(wanted.rotation, share);
    turns.push((hand, turn.normalize()));
    Some(turns)
}

/// What a body's poses ease over time (`Retargeter::pose`): its left hand
/// on a lone hilt, a woman's hips and elbows, a man's square stance and its
/// support hand's place on a carried gun.
#[derive(Debug, Clone, Copy, Default)]
pub struct Eased {
    off_hand: OffHand,
    hips: Followed,
    /// The turns that tuck a woman's right and left elbow in (radians).
    tuck: [Followed; 2],
    /// Each gripping hand's blade before the eyes through a change of gait
    /// (`GaitHand`), by the grip's place.
    gait: [GaitHand; 2],
    square: Square,
    /// Where the support hand holds a carried gun (`SupportPlace`).
    support: SupportPlace,
}

/// How a man stands over his feet while he stands square
/// (`Eased::stand`). A man who holds a gun ready leans into it a little
/// and bends his knees, as a trained shooter stands. JA's standing pose is
/// upright with the legs nearly straight.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Posture {
    /// How far the trunk leans forward (radians), about the line across
    /// the hips.
    pub lean: f32,
    /// How far the hips sink as the knees bend (metres). The feet stay
    /// where they stand. The hips also go back as they sink (`SIT_BACK`).
    pub sink: f32,
}

impl Posture {
    /// Upright with the legs nearly straight, as JA's standing pose is.
    pub const UPRIGHT: Posture = Posture {
        lean: 0.0,
        sink: 0.0,
    };
}

/// How far a man's hips go back for each metre they sink (`Posture::sink`).
/// A person who bends the knees with the feet in place sits back a little
/// and leans the chest forward to keep the balance. Without this the knees
/// went forward under hips that stayed in place, and the man looked as if
/// he leant back.
const SIT_BACK: f32 = 1.2;

impl Eased {
    /// Asks a man's body to stand square from the next pose on, or to go
    /// back to JA's pose (`Retargeter::squared`). The change eases in over
    /// `SQUARE_S`. A woman's body ignores it.
    pub fn stand_square(&mut self, wanted: bool) {
        self.stand(wanted.then_some(Posture::UPRIGHT));
    }

    /// Asks a man's body to stand square in `posture` from the next pose
    /// on, or with none to go back to JA's pose. The square stance eases in
    /// and out over `SQUARE_S`, and the posture follows over `POSTURE_S`.
    pub fn stand(&mut self, posture: Option<Posture>) {
        self.square.wanted = posture.is_some();
        self.square.posture = posture.unwrap_or(Posture::UPRIGHT);
    }
}

/// How long (seconds, the time constant) a man's lean and his knees take
/// to follow a new posture (`Posture`).
const POSTURE_S: f32 = 0.12;

/// A man's square stance over time (`Retargeter::squared`): how much of it
/// shows (0 to 1), whether the caller wants it, the posture asked for, the
/// lean and the sink shown now, and as of when (ms).
#[derive(Debug, Clone, Copy, Default)]
struct Square {
    share: f32,
    wanted: bool,
    posture: Posture,
    shown: Posture,
    ms: Option<f32>,
}

impl Square {
    /// The share shown at `ms`, and the lean (radians) and the sink
    /// (metres) shown with it. The share goes the whole way in `SQUARE_S`,
    /// evenly, and is smoothed at both ends. The lean and the sink follow
    /// the posture asked for, and both are scaled by the share. The first
    /// pose, and one after a gap or back in time, takes what is wanted
    /// whole.
    fn follow(&mut self, ms: f32) -> (f32, f32, f32) {
        let wanted = if self.wanted { 1.0 } else { 0.0 };
        let seconds = self.ms.map(|was| (ms - was) / 1000.0);
        self.ms = Some(ms);
        match seconds {
            Some(seconds) if (0.0..=HIP_GAP_S).contains(&seconds) => {
                let step = seconds / SQUARE_S;
                self.share = if wanted > self.share {
                    (self.share + step).min(wanted)
                } else {
                    (self.share - step).max(wanted)
                };
                let follows = 1.0 - (-seconds / POSTURE_S).exp();
                self.shown.lean += (self.posture.lean - self.shown.lean) * follows;
                self.shown.sink += (self.posture.sink - self.shown.sink) * follows;
            }
            _ => {
                self.share = wanted;
                self.shown = self.posture;
            }
        }
        let share = smooth(0.0, 1.0, self.share);
        (share, self.shown.lean * share, self.shown.sink * share)
    }
}

/// A turn over time, such as a woman's hips' cock (`Retargeter::cocked`):
/// the turn (radians) and how fast it changes, as of when (ms). It follows
/// what each pose wants as a spring without bounce does, so it starts and
/// stops gently however suddenly the weight changes feet.
#[derive(Debug, Clone, Copy, Default)]
struct Followed {
    turn: f32,
    speed: f32,
    ms: Option<f32>,
}

impl Followed {
    /// Followed toward `wanted` at `ms`, `rate` (1/seconds) fast: the turn
    /// now. The first pose, and one after a gap or back in time, takes
    /// `wanted` whole.
    fn follow(&mut self, wanted: f32, ms: f32, rate: f32) -> f32 {
        let seconds = self.ms.map(|was| (ms - was) / 1000.0);
        self.ms = Some(ms);
        match seconds {
            Some(seconds) if (0.0..=HIP_GAP_S).contains(&seconds) => {
                let off = self.turn - wanted;
                let pull = (self.speed + rate * off) * seconds;
                let fade = (-rate * seconds).exp();
                self.turn = wanted + (off + pull) * fade;
                self.speed = (self.speed - rate * pull) * fade;
            }
            _ => (self.turn, self.speed) = (wanted, 0.0),
        }
        self.turn
    }
}

/// A body's left hand on a lone hilt over time (`Retargeter::pose`): how
/// much it holds, as of when (ms). It eases toward what each pose wants at
/// most a whole hold in `OFF_HAND_S`, so a hand never jumps onto the hilt
/// or off it as JA's pose changes from frame to frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct OffHand {
    share: f32,
    ms: Option<f32>,
    /// The upper arm and the forearm, each under the joint above it: as the
    /// clip had them and as they were shown, and when (ms).
    arm: Option<([Quat; 2], [Quat; 2], f32)>,
    /// How long it has held a hilt wholly (seconds).
    firm: f32,
}

impl OffHand {
    /// Eased toward `wanted` at `ms`: the share held now.
    fn ease(&mut self, wanted: f32, ms: f32) -> f32 {
        let step = self
            .ms
            .map_or(1.0, |was| (ms - was).max(0.0) / 1000.0 / OFF_HAND_S);
        self.ms = Some(ms);
        self.share = if self.share < wanted {
            (self.share + step).min(wanted)
        } else {
            (self.share - step).max(wanted)
        };
        self.share
    }
}

/// The global turns that carry a grip's blade to its reach: the hand turned
/// onto the blade's direction, then the upper arm and forearm bent (two
/// bones, in the plane the elbow is in) so the wrist is where that hand
/// puts the blade's start on the muzzle.
fn reach_turns(globals: &[Frame], grip: &Grip, reach: &Reach) -> Vec<(usize, Quat)> {
    let Some([upper, fore]) = grip.arm else {
        return Vec::new();
    };
    let (hand, weapon) = (grip.hand, grip.weapon);
    // The weapon node from the hand, in the hand's space.
    let hand_frame = globals[hand];
    let weapon_local = hand_frame.inverse().then(globals[weapon]);
    let along = (globals[weapon].rotation * reach.along).normalize_or_zero();
    let mut aim = Quat::from_rotation_arc(along, reach.direction.normalize_or_zero());
    // A full turn is the arc itself, untouched by the blend.
    if reach.turn < 1.0 {
        aim = Quat::IDENTITY.slerp(aim, reach.turn.max(0.0));
    }
    let hand_rotation = (aim * hand_frame.rotation).normalize();
    let weapon_frame = Frame {
        rotation: hand_rotation,
        position: Vec3::ZERO,
    }
    .then(weapon_local);
    let wanted = reach.muzzle - weapon_frame.point(reach.origin);
    let wrist = hand_frame.position;
    let wanted = wrist + reach.step(wanted - wrist);
    // One solver, whatever the place: the arm keeps its own plane as the
    // wrist moves (`bend`), so the elbow never jumps between answers.
    let Some(arm) = bend(globals, [upper, fore], wrist, wanted) else {
        return Vec::new();
    };
    let mut turns = arm.to_vec();
    turns.push((hand, hand_rotation));
    turns
}

/// How far (radians) a touching hand's collar may turn toward a place its
/// arm cannot reach (`reach_collar`): the shoulder's shrug forward or up.
const COLLAR_MOST: f32 = 45.0 * std::f32::consts::PI / 180.0;

/// The collar's global turn (`[collar, upper arm, forearm, hand]`) that
/// brings the shoulder toward `wanted`, the wrist's goal, as far as the arm
/// falls short of it, at most `limits.reach_most_rad` (and optional `most_rise_m`);
/// `None` within the arm's reach.
fn reach_collar(
    globals: &[Frame],
    chain: [usize; 4],
    wanted: Vec3,
    limits: CollarLimits,
) -> Option<(usize, Quat)> {
    collar_toward(
        globals,
        chain,
        wanted,
        limits.reach_most_rad,
        limits.most_rise_m,
    )
}

/// The same, the collar turned at most `most` (radians) and optional vertical rise cap (metres).
fn collar_toward(
    globals: &[Frame],
    [collar, upper, fore, hand]: [usize; 4],
    wanted: Vec3,
    most: f32,
    most_rise_m: Option<f32>,
) -> Option<(usize, Quat)> {
    let (pivot, shoulder) = (globals[collar].position, globals[upper].position);
    let reach = globals[fore].position.distance(shoulder)
        + globals[hand].position.distance(globals[fore].position);
    let short = wanted.distance(shoulder) - reach * 0.98;
    if short <= 0.0 {
        return None;
    }
    let from = (shoulder - pivot).try_normalize()?;
    let toward = (wanted - pivot).try_normalize()?;
    let full = Quat::from_rotation_arc(from, toward);
    // As much of the turn as moves the shoulder `short` along, at most
    // `most` (and capped vertically by `most_rise_m` when configured).
    let length = shoulder.distance(pivot).max(1e-3);
    let mut angle = (short / length)
        .min(most)
        .min(full.angle_between(Quat::IDENTITY));
    let full_angle = full.angle_between(Quat::IDENTITY).max(1e-4);
    let mut turn = Quat::IDENTITY.slerp(full, (angle / full_angle).clamp(0.0, 1.0));
    if let Some(cap_z) = most_rise_m {
        let arm_vec = shoulder - pivot;
        let dz = (turn * arm_vec).z - arm_vec.z;
        if dz > cap_z && dz > 1e-5 {
            angle *= (cap_z / dz).clamp(0.0, 1.0);
            turn = Quat::IDENTITY.slerp(full, (angle / full_angle).clamp(0.0, 1.0));
        }
    }
    Some((collar, (turn * globals[collar].rotation).normalize()))
}

/// How strongly a nearly straight arm's elbow side leans down in `bend`
/// (metres: an arm bent by more than this keeps its own side).
const ELBOW_HANG: f32 = 0.02;
/// How near the line from the shoulder to the wrist a way that swings the
/// elbow may run before its swing is gone, and before its swing starts to
/// fade (degrees, `bend_toward`).
const POLE_ALONG_DEG: (f32, f32) = (12.0, 30.0);

/// The upper arm and forearm turned (globals) so the wrist, now at `wrist`,
/// comes to `wanted`: two bones, bending in the plane the elbow is in.
/// `None` for an arm with no length or a place out of reach of numbers.
fn bend(
    globals: &[Frame],
    [upper, fore]: [usize; 2],
    wrist: Vec3,
    wanted: Vec3,
) -> Option<[(usize, Quat); 2]> {
    bend_toward(globals, [upper, fore], (wrist, wanted), (Vec3::NEG_Z, None))
}

/// The same, the elbow hanging toward `hang` (a unit way: straight down
/// but before the own eyes, `ViewFrame::down`) where the arm is nearly
/// straight, and swung `pole.1` (0 to 1) of the way from its own side
/// toward the side `pole.0` points to, about the line from the shoulder to
/// the wrist, so the hand stays where it is.
///
/// A way that runs nearly along that line says little about a side: the
/// part of it across the line is small, and it turns over as the arm moves
/// a little. So the swing fades as the way comes within
/// `POLE_ALONG_DEG.1` of the line, and none is left within
/// `POLE_ALONG_DEG.0`.
fn bend_toward(
    globals: &[Frame],
    [upper, fore]: [usize; 2],
    (wrist, wanted): (Vec3, Vec3),
    (hang, pole): (Vec3, Option<(Vec3, f32)>),
) -> Option<[(usize, Quat); 2]> {
    let (shoulder, elbow) = (globals[upper].position, globals[fore].position);
    let line = (wanted - shoulder).normalize_or_zero();
    let pole = pole.map(|(way, share)| {
        let way = way.normalize_or_zero();
        let across = (way - line * way.dot(line)).length();
        let (least, most) = (
            POLE_ALONG_DEG.0.to_radians().sin(),
            POLE_ALONG_DEG.1.to_radians().sin(),
        );
        (way, share * smooth(least, most, across))
    });
    let [first, second] = two_bone([shoulder, elbow, wrist], wanted, hang * ELBOW_HANG, pole)?;
    Some([
        (upper, (first * globals[upper].rotation).normalize()),
        (fore, (second * first * globals[fore].rotation).normalize()),
    ])
}

/// A two-bone limb (an arm, a leg: its root, middle and end joints, in
/// one space) bent so its end comes to `wanted`, in the plane its middle
/// joint is in: the turns, in that space, of the upper bone (`first`) and
/// of the lower one (`second`, after `first`). The upper bone's new turn
/// is `first` times its old one, the lower's `second * first` times its
/// old one. The middle joint's side is the limb's own plane, turned as the
/// line from the root turns from the end to `wanted`, so it never depends
/// on where the middle happens to sit against the new line (which flips it
/// as the line passes the middle). A nearly straight limb has no plane: its
/// side fades toward `hang` (a way and, by its length, how bent a limb
/// must be to keep its own side: an elbow hangs down, a knee points
/// forward), never jumping. `pole` then swings the middle `pole.1` (0 to 1)
/// of the way toward the side `pole.0` points to, about the line from the
/// root, so the end stays where it is. `None` for a limb with no length or
/// a place out of reach of numbers.
pub fn two_bone(
    [root, middle, end]: [Vec3; 3],
    wanted: Vec3,
    hang: Vec3,
    pole: Option<(Vec3, f32)>,
) -> Option<[Quat; 2]> {
    let (a, b) = (middle.distance(root), end.distance(middle));
    let to = wanted - root;
    if !(a > 1e-3 && b > 1e-3 && to.is_finite()) {
        return None;
    }
    let d = to.length().clamp((a - b).abs() + 1e-4, a + b - 1e-4);
    let u = to.try_normalize()?;
    let turn = Quat::from_rotation_arc((end - root).try_normalize()?, u);
    let turned = turn * (middle - root);
    let square = |v: Vec3| v - u * v.dot(u);
    let v = (square(turned) + square(hang))
        .try_normalize()
        .unwrap_or_else(|| u.any_orthonormal_vector());
    // Swung about the line from the root, the short way round.
    let v = pole
        .and_then(|(way, share)| {
            let p = square(way).try_normalize()?;
            let angle = u.dot(v.cross(p)).atan2(v.dot(p));
            Some(Quat::from_axis_angle(u, angle * share) * v)
        })
        .unwrap_or(v);
    let cos = ((a * a + d * d - b * b) / (2.0 * a * d)).clamp(-1.0, 1.0);
    let new_middle = root + a * (cos * u + (1.0 - cos * cos).sqrt() * v);
    let new_end = root + u * d;
    let first = Quat::from_rotation_arc(
        (middle - root).normalize_or_zero(),
        (new_middle - root).normalize_or_zero(),
    );
    let second = Quat::from_rotation_arc(
        (first * (end - middle)).normalize_or_zero(),
        (new_end - new_middle).normalize_or_zero(),
    );
    Some([first, second])
}

/// Why a hand cannot hold a hilt (`Grip::new`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GripError {
    /// The KOTOR body has no such weapon node, or it hangs on nothing.
    NoWeapon(String),
    /// The hand bolt hangs on a bone the GLA does not have.
    BoltBone { bone: usize, bones: usize },
    /// The blade has no direction.
    NoBlade,
}

impl std::fmt::Display for GripError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            GripError::NoWeapon(node) => write!(f, "{node}: not a weapon node in the body"),
            GripError::BoltBone { bone, bones } => {
                write!(f, "bolt on bone {bone}, past the GLA's {bones} bones")
            }
            GripError::NoBlade => write!(f, "the blade has no direction"),
        }
    }
}

impl std::error::Error for GripError {}

impl Grip {
    /// `bolt` is the JA body's hand bolt (`*r_hand` or `*l_hand`); `blade`
    /// the first blade's direction in the hilt's space; `weapon` KOTOR's
    /// weapon node for that hand (`rhand` or `lhand`).
    pub fn new(
        kotor: &ModelIr,
        gla: &Gla,
        bolt: &Bolt,
        blade: [f32; 3],
        weapon: &str,
    ) -> Result<Grip, GripError> {
        if bolt.bone >= gla.bones.len() {
            return Err(GripError::BoltBone {
                bone: bolt.bone,
                bones: gla.bones.len(),
            });
        }
        let ja = Ja::new(gla);
        let k = Kotor::new(kotor, &ja);
        let no_weapon = || GripError::NoWeapon(weapon.to_string());
        let weapon = k.node(weapon).ok_or_else(no_weapon)?;
        let hand = kotor.nodes[weapon].parent.ok_or_else(no_weapon)?;
        let align = k.mapped.get(&hand).map_or(Quat::IDENTITY, |m| m.1);
        // The weapon node and the JA hilt in JA's base pose.
        let node = align * k.rest[hand].rotation * k.local[weapon].rotation;
        let bolt_rotation = Frame::of(&bolt.matrix).rotation;
        let rough = node.inverse() * TURN * bolt_rotation;
        let blade = Vec3::from_array(blade)
            .try_normalize()
            .ok_or(GripError::NoBlade)?;
        let hilt = (Quat::from_rotation_arc(rough * blade, Vec3::Z) * rough).normalize();
        let side = &kotor.nodes[weapon].name[..1];
        let arm = ["bicep_g", "forearm_g"].map(|part| k.node(&format!("{side}{part}")));
        let ja_hand = ja.bone(&format!("{side}hand"));
        Ok(Grip {
            staff: false,
            ja_hand,
            bolt_at: Frame::of(&bolt.matrix).position,
            hand,
            weapon,
            bone: bolt.bone,
            bolt: bolt_rotation,
            hilt,
            arm: arm[0].zip(arm[1]).map(|(upper, fore)| [upper, fore]),
        })
    }

    /// The grip of a double-bladed hilt, held by its middle.
    pub fn staff(self) -> Grip {
        Grip {
            staff: true,
            ..self
        }
    }

    /// The weapon node's turn (KOTOR model space) that points the hilt as
    /// JA's tag bone points JA's.
    fn held(&self, finals: &[Frame]) -> Quat {
        self.pointed(finals[self.bone])
    }

    /// The weapon node's turn (KOTOR model space) that points the hilt as
    /// `bone`, the final of one of JA's bones, carries JA's hilt from the
    /// base pose.
    fn pointed(&self, bone: Frame) -> Quat {
        (TURN * bone.rotation * self.bolt * self.hilt.inverse()).normalize()
    }

    /// The weapon node's turn that the hand gives a hilt which JA's tag bone
    /// has turned round in JA's hand, so that the hilt turns in the fist and
    /// the wrist does not bend backwards. Movie Duels' reverse grips turn
    /// the tag bone half a turn in the hand, about a line across the blade,
    /// and leave the hand on the arm as it was. `None` while the hand points
    /// the hilt as before (`held`): with no `share` (0 to 1), and while the
    /// blade is less than `REVERSED.0` from where JA's hand would carry it.
    ///
    /// From `REVERSED.1` on, at a whole `share`, the hand is where JA's hand
    /// would carry a hilt, turned the least that lays the fist's line along
    /// the blade with the blade leaving by the little finger. In between,
    /// the hand turns evenly from the one to the other. The weapon node
    /// takes what is left of the tag bone's turn (`Kotor::globals`).
    fn fist(&self, finals: &[Frame], share: f32) -> Option<Quat> {
        if share <= 0.0 {
            return None;
        }
        let carried = self.pointed(finals[self.ja_hand?]);
        let held = self.held(finals);
        let blade = held * Vec3::Z;
        let apart = (carried * Vec3::Z).dot(blade);
        let round = share.min(1.0) * smooth(REVERSED.0, REVERSED.1, apart);
        (round > 0.0).then(|| {
            let onto = Quat::from_rotation_arc(carried * Vec3::NEG_Z, blade);
            (Quat::IDENTITY.slerp(onto, round) * carried.slerp(held, 1.0 - round)).normalize()
        })
    }

    /// The weapon node's turn that the hand gives a hilt on a body whose
    /// fingers follow it. JA's tag bone turns the hilt in JA's hand in most
    /// swings, and the hand stays as the arm has it. Here the hand does the
    /// same, and the weapon node takes the tag bone's turn.
    fn in_hand(&self, finals: &[Frame]) -> Option<Quat> {
        Some(self.pointed(finals[self.ja_hand?]))
    }

    /// How far JA's tag bone has carried the hilt from its hand (KOTOR
    /// model space, JA's metres): the bolt's place against where the hand
    /// would carry it from the base pose. JA's hilts ride their hand but for a few moves that throw
    /// or orbit the saber (`BOTH_VICTORY_STAFF`'s toss,
    /// `BOTH_A6_SABERPROTECT`, the taunts and show-offs); a shift under
    /// `DEPART.0` counts as none.
    fn departure(&self, finals: &[Frame]) -> Vec3 {
        let off = self.off(finals);
        off * smooth(DEPART.0, DEPART.1, off.length())
    }

    /// How far (0 to 1) the hilt has left the hand.
    fn gone(&self, finals: &[Frame]) -> f32 {
        smooth(DEPART.0, DEPART.1, self.off(finals).length())
    }

    /// The bolt's place against where JA's hand would carry it.
    fn off(&self, finals: &[Frame]) -> Vec3 {
        self.ja_hand.map_or(Vec3::ZERO, |hand| {
            TURN * (finals[self.bone].point(self.bolt_at) - finals[hand].point(self.bolt_at))
        })
    }

    /// The hilt model's transform under the weapon node.
    pub fn hilt_local(&self) -> Matrix {
        Frame {
            rotation: self.hilt,
            position: Vec3::ZERO,
        }
        .matrix()
    }
}

/// Where a KOTOR node sits on JA's skeleton for `rebind`: the JA bone its
/// vertices follow, and the points that place it. The node moves by
/// `TURN · mean(JA points) · scale − mean(KOTOR points)` (the points default
/// to the bone and the node themselves). The torso anchors one bone lower
/// than it follows because KOTOR's torso nodes sit lower in the body than
/// JA's namesakes (Carth's `torsoupr_g` at 1.24 m, JA's `thoracic` at
/// 1.39 m once scaled); the pelvis rides on the hip joints (JA's `pelvis` is
/// at hip height, KOTOR's `pelvis_g` 14 cm above its thighs).
struct Seat {
    kotor: &'static str,
    bone: &'static str,
    ja: &'static [&'static str],
    kotor_points: &'static [&'static str],
}

const fn seat(kotor: &'static str, bone: &'static str) -> Seat {
    Seat {
        kotor,
        bone,
        ja: &[],
        kotor_points: &[],
    }
}

const SEATS: &[Seat] = &[
    Seat {
        kotor: "pelvis_g",
        bone: "pelvis",
        ja: &["lfemurYZ", "rfemurYZ"],
        kotor_points: &["lthigh_g", "rthigh_g"],
    },
    seat("torso_g", "lower_lumbar"),
    Seat {
        kotor: "torsoupr_g",
        bone: "thoracic",
        ja: &["upper_lumbar"],
        kotor_points: &[],
    },
    seat("necklwr_g", "cervical"),
    seat("neck_g", "cervical"),
    seat("head_g", "cranium"),
    seat("rcollar_g", "rclavical"),
    seat("rbicep_g", "rhumerus"),
    seat("rforearm_g", "rradius"),
    seat("rhand_g", "rhand"),
    seat("lcollar_g", "lclavical"),
    seat("lbicep_g", "lhumerus"),
    seat("lforearm_g", "lradius"),
    seat("lhand_g", "lhand"),
    seat("rthigh_g", "rfemurYZ"),
    seat("rshin_g", "rtibia"),
    seat("rfoot_g", "rtalus"),
    seat("lthigh_g", "lfemurYZ"),
    seat("lshin_g", "ltibia"),
    seat("lfoot_g", "ltalus"),
];

/// KOTOR models skinned to JA's skeleton at JA's proportions, for a JA body
/// wearing a KOTOR outfit and head. `parts` are the body first, then models
/// hung on it: (model, its root's rest transform in the body's space, the
/// body node it hangs on). Each seated node (`SEATS`) turns as retargeting
/// lines it up (`align`) and moves onto JA's skeleton in its base pose,
/// scaled by `scale`; a model hung on the body moves its nodes as the
/// body's namesakes move. Other nodes ride on their parents. Every vertex is
/// carried by each node it weighs on and follows that node's JA bone (or
/// its nearest seated ancestor's). Returned meshes are in JA model space and
/// units, divided by `scale`, with bone slot `b` driving GLA bone `b` (as
/// `crate::model`'s).
pub fn rebind(gla: &Gla, parts: &[(&ModelIr, Matrix, Option<usize>)], scale: f32) -> Vec<MeshIr> {
    let ja = Ja::new(gla);
    let Some((body, _, _)) = parts.first() else {
        return Vec::new();
    };
    let rig = Kotor::new(body, &ja);
    // Node name → (JA bone, align, move).
    let mut seats: BTreeMap<String, (usize, Quat, Vec3)> = BTreeMap::new();
    for seat in SEATS {
        let (Some(node), Some(bone)) = (rig.node(seat.kotor), ja.bone(seat.bone)) else {
            continue;
        };
        let ja_points = if seat.ja.is_empty() {
            &[seat.bone][..]
        } else {
            seat.ja
        };
        let kotor_points: Option<Vec<Vec3>> = if seat.kotor_points.is_empty() {
            Some(vec![rig.rest[node].position])
        } else {
            seat.kotor_points
                .iter()
                .map(|name| rig.node(name).map(|n| rig.rest[n].position))
                .collect()
        };
        let (Some(target), Some(kotor_points)) = (ja.base_mean(ja_points), kotor_points) else {
            continue;
        };
        let from = kotor_points.iter().sum::<Vec3>() / kotor_points.len() as f32;
        let align = rig.mapped.get(&node).map_or(Quat::IDENTITY, |m| m.1);
        seats.insert(
            seat.kotor.to_ascii_lowercase(),
            (bone, align, TURN * target * scale - from),
        );
    }
    let posed = |ir: &ModelIr, root_rest: Frame, root_pose: Frame| {
        let mut rest: Vec<Frame> = Vec::with_capacity(ir.nodes.len());
        let mut pose: Vec<Frame> = Vec::with_capacity(ir.nodes.len());
        for node in &ir.nodes {
            let [x, y, z, w] = node.rotation;
            let local = Frame {
                rotation: Quat::from_xyzw(x, y, z, w).normalize(),
                position: Vec3::from_array(node.translation),
            };
            let (parent_rest, parent_pose) = node
                .parent
                .map_or((root_rest, root_pose), |p| (rest[p], pose[p]));
            let node_rest = parent_rest.then(local);
            let node_pose = match seats.get(&node.name.to_ascii_lowercase()) {
                Some(&(_, align, moved)) => Frame {
                    rotation: (align * node_rest.rotation).normalize(),
                    position: node_rest.position + moved,
                },
                None => parent_pose.then(local),
            };
            rest.push(node_rest);
            pose.push(node_pose);
        }
        (rest, pose)
    };
    let (body_rest, body_pose) = posed(body, Frame::IDENTITY, Frame::IDENTITY);
    let bones = gla.bones.len();
    let mut meshes = Vec::new();
    for (index, (ir, root, hook)) in parts.iter().enumerate() {
        let (rest, pose) = if index == 0 {
            (body_rest.clone(), body_pose.clone())
        } else {
            let root = Frame::of(root);
            let root_pose = hook.map_or(root, |h| {
                body_pose[h].then(body_rest[h].inverse().then(root))
            });
            posed(ir, root, root_pose)
        };
        // A node's JA bone: its own seat's, or its nearest seated ancestor's.
        let bone_of = |mut node: usize| loop {
            if let Some(&(bone, _, _)) = seats.get(&ir.nodes[node].name.to_ascii_lowercase()) {
                return Some(bone);
            }
            node = ir.nodes[node].parent?;
        };
        for mesh in &ir.meshes {
            let mesh_rest = rest[mesh.node];
            let mut positions = Vec::with_capacity(mesh.positions.len());
            let mut normals = Vec::with_capacity(mesh.positions.len());
            let mut vertex_joints = Vec::with_capacity(mesh.positions.len());
            let mut vertex_weights = Vec::with_capacity(mesh.positions.len());
            for (v, p) in mesh.positions.iter().enumerate() {
                let influences: Vec<(usize, f32)> = match &mesh.skin {
                    Some(skin) => (0..4)
                        .filter_map(|i| {
                            let weight = skin.vertex_weights.get(v)?[i];
                            let slot = usize::from(skin.vertex_joints.get(v)?[i]);
                            let joint = *skin.joints.get(slot)?;
                            (weight > 0.0).then_some((joint, weight))
                        })
                        .collect(),
                    None => vec![(mesh.node, 1.0)],
                };
                let total: f32 = influences.iter().map(|i| i.1).sum();
                let world = mesh_rest.point(Vec3::from_array(*p));
                let normal = mesh
                    .normals
                    .get(v)
                    .map_or(Vec3::Z, |n| mesh_rest.rotation * Vec3::from_array(*n));
                let (mut placed, mut turned) = (world, normal);
                let mut weights: BTreeMap<usize, f32> = BTreeMap::new();
                if total > 0.0 {
                    (placed, turned) = (Vec3::ZERO, Vec3::ZERO);
                    for &(node, weight) in &influences {
                        let share = weight / total;
                        let carry = pose[node].then(rest[node].inverse());
                        placed += carry.point(world) * share;
                        turned += carry.rotation * normal * share;
                        if let Some(bone) = bone_of(node) {
                            *weights.entry(bone).or_insert(0.0) += share;
                        }
                    }
                }
                positions.push((TURN.inverse() * placed / scale).to_array());
                normals.push((TURN.inverse() * turned).normalize_or(Vec3::Z).to_array());
                let mut strongest: Vec<(usize, f32)> = weights.into_iter().collect();
                strongest.sort_by(|a, b| b.1.total_cmp(&a.1));
                strongest.truncate(4);
                let sum: f32 = strongest.iter().map(|s| s.1).sum();
                let mut joints = [0u16; 4];
                let mut shares = [0f32; 4];
                for (i, &(bone, weight)) in strongest.iter().enumerate() {
                    joints[i] = bone as u16;
                    shares[i] = if sum > 0.0 { weight / sum } else { 0.0 };
                }
                vertex_joints.push(joints);
                vertex_weights.push(shares);
            }
            meshes.push(MeshIr {
                node: 0,
                positions,
                normals,
                skinned: true,
                shadow: false,
                skin: Some(SkinIr {
                    joints: (1..=bones).collect(),
                    inverse_binds: vec![IDENTITY; bones],
                    rest_inverse_binds: vec![IDENTITY; bones],
                    vertex_joints,
                    vertex_weights,
                }),
                ..mesh.clone()
            });
        }
    }
    meshes
}

/// World positions (model space, metres) of named nodes of a KOTOR model
/// playing `clip`, at each of the clip's key times, posed as the scene's
/// animator poses them (rest translation plus `animation scale × key`, the
/// key's rotation). Unknown names are skipped.
pub fn trace(model: &ModelIr, clip: &AnimationIr, names: &[&str]) -> Vec<(f32, Vec<Vec3>)> {
    let nodes: Vec<usize> = names
        .iter()
        .filter_map(|name| {
            model
                .nodes
                .iter()
                .position(|node| node.name.eq_ignore_ascii_case(name))
        })
        .collect();
    let track_of: Vec<Option<&NodeTrack>> = model
        .nodes
        .iter()
        .map(|node| {
            clip.tracks
                .iter()
                .find(|t| t.node.eq_ignore_ascii_case(&node.name))
        })
        .collect();
    let mut times: Vec<f32> = clip
        .tracks
        .iter()
        .flat_map(|t| {
            t.orientations
                .iter()
                .map(|k| k.0)
                .chain(t.positions.iter().map(|k| k.0))
        })
        .collect();
    times.sort_by(f32::total_cmp);
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-5);
    times
        .into_iter()
        .map(|time| {
            let mut globals: Vec<Frame> = Vec::with_capacity(model.nodes.len());
            for (index, node) in model.nodes.iter().enumerate() {
                let [x, y, z, w] = node.rotation;
                let mut local = Frame {
                    rotation: Quat::from_xyzw(x, y, z, w).normalize(),
                    position: Vec3::from_array(node.translation),
                };
                if let Some(track) = track_of[index].filter(|_| node.animated) {
                    if let Some(p) = asset_odyssey::anim::sample_position(&track.positions, time) {
                        local.position += Vec3::from_array(p) * model.animation_scale;
                    }
                    if let Some([x, y, z, w]) =
                        asset_odyssey::anim::sample_orientation(&track.orientations, time)
                    {
                        local.rotation = Quat::from_xyzw(x, y, z, w);
                    }
                }
                let parent = node.parent.map_or(Frame::IDENTITY, |p| globals[p]);
                globals.push(parent.then(local));
            }
            (time, nodes.iter().map(|&n| globals[n].position).collect())
        })
        .collect()
}

/// Where JA's bones `names` stand (JA model space, metres, on JA's floor)
/// at each key of `clip` (a `crate::combo` clip), as JA's own skeleton
/// poses them: each bone's final applied to its base pose
/// (`Ja::finals`). Unknown names are skipped. `trace` reads KOTOR nodes;
/// this reads JA's own bones, where it gives nonsense.
pub fn ja_points(gla: &Gla, clip: &AnimationIr, names: &[&str]) -> Vec<(f32, Vec<Vec3>)> {
    let ja = Ja::new(gla);
    let bones: Vec<usize> = names.iter().filter_map(|name| ja.bone(name)).collect();
    let floor = Vec3::Z * crate::ORIGIN_HEIGHT;
    let times = clip.tracks.first().map_or_else(Vec::new, |track| {
        track
            .orientations
            .iter()
            .map(|key| key.0)
            .collect::<Vec<f32>>()
    });
    times
        .into_iter()
        .enumerate()
        .map(|(key, time)| {
            let finals = ja.finals(clip, key);
            let points = bones
                .iter()
                .map(|&b| finals[b].point(ja.base(b)) + floor)
                .collect();
            (time, points)
        })
        .collect()
}

/// Every node's world transform (model space) of a KOTOR model playing
/// `clip` at `time` seconds, posed as the scene's animator poses it.
pub fn pose_at(model: &ModelIr, clip: &AnimationIr, time: f32) -> Vec<Matrix> {
    let mut globals: Vec<Frame> = Vec::with_capacity(model.nodes.len());
    for node in &model.nodes {
        let [x, y, z, w] = node.rotation;
        let mut local = Frame {
            rotation: Quat::from_xyzw(x, y, z, w).normalize(),
            position: Vec3::from_array(node.translation),
        };
        let track = clip
            .tracks
            .iter()
            .find(|t| t.node.eq_ignore_ascii_case(&node.name));
        if let Some(track) = track.filter(|_| node.animated) {
            if let Some(p) = asset_odyssey::anim::sample_position(&track.positions, time) {
                local.position += Vec3::from_array(p) * model.animation_scale;
            }
            if let Some([x, y, z, w]) =
                asset_odyssey::anim::sample_orientation(&track.orientations, time)
            {
                local.rotation = Quat::from_xyzw(x, y, z, w);
            }
        }
        let parent = node.parent.map_or(Frame::IDENTITY, |p| globals[p]);
        globals.push(parent.then(local));
    }
    globals.into_iter().map(Frame::matrix).collect()
}
