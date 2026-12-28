//! Where a body's belt is and how wide its hips, thighs and shins are, for
//! hanging a hilt clear of them (`HipRig`).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Mutex;

use asset_odyssey::hooks;
use asset_odyssey::model::{MeshIr, ModelIr};
use glam::{Quat, Vec3};

use super::skin::{BodySkin, Surface, top_joint};
use super::{HiltKind, Tapered, percentile};
use crate::skin::{rest_of, skeleton};

/// The right and the left thigh's node.
const THIGHS: [&str; 2] = ["rthigh_g", "lthigh_g"];
/// The right and the left shin's node.
const SHINS: [&str; 2] = ["rshin_g", "lshin_g"];
/// The right and the left foot's node.
const FEET: [&str; 2] = ["rfoot_g", "lfoot_g"];
/// The upper arms' nodes. The arms hang beside the hips in the rest pose,
/// and their vertices are left out of the belt's width.
const ARMS: [&str; 2] = ["rbicep_g", "lbicep_g"];

/// The belt sits this far (metres) above the middle of the two hip joints.
const BELT_ABOVE_HIPS: f32 = 0.03;

/// The band of the body the belt's width is measured in: from this far
/// below the hip joints to this far above them (metres), and at most this
/// far in front of or behind them.
const BELT_BAND: (f32, f32, f32) = (0.02, 0.08, 0.14);

/// The share of the belt band's vertices on a side that lie within the
/// belt's width.
const OUTER_SHARE: f32 = 0.98;

/// The belt loop hangs this far (metres) outside the measured width.
const BELT_CLEARANCE: f32 = 0.01;

/// The nearest and farthest a belt loop is from the body's middle (metres).
const BELT_WIDTH: (f32, f32) = (0.135, 0.22);

/// How far (metres) in front of the hip joint the loop of a single, short
/// or crossguard hilt hangs, and the loop of a double-bladed one. The staff
/// hangs further back so that it leans behind the thigh and the knee.
const BELT_FORWARD: (f32, f32) = (0.015, -0.010);

/// A thigh's or shin's vertex counts toward its capsule only on the outer
/// side of the limb, where the hilt hangs: when the way from the bone to
/// it is within 45 degrees of straight outward (this is the cosine). The
/// capsule then measures how far the limb reaches out sideways, and the
/// limb's greater depth from front to back does not widen it.
const OUTER_SIDE: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The bones of a TSL robe's or an armour's skirt have this in their names
/// (`rrobe1_g`, `lrobe1_g`, `mrobe1_g`, `frobe1_g`, hung from the torso).
const ROBE: &str = "robe";

/// A skinned mesh belongs to a robe when robe bones move at least this
/// share of its vertices. A loincloth over the thighs, of which they move
/// a tenth, stays part of the body.
const ROBE_SHARE: f32 = 0.25;

/// A vertex the pelvis moves and that lies more than this far (metres)
/// below the hip joints belongs to a K1 robe's skirt, and counts toward the
/// thigh's capsule on its side.
const SKIRT_BELOW_HIPS: f32 = 0.05;

/// The smallest and largest radius (metres) a hip, thigh or shin capsule
/// is given.
const LIMB_RADIUS: (f32, f32) = (0.04, 0.22);

/// The skin kept for fitting a hilt reaches from this far (metres) below
/// the pelvis to this far above it, and this far across the floor from it:
/// the body's own skin, and its arms', which hang further out.
const SKIN_BAND: (f32, f32) = (0.9, 0.3);
const SKIN_REACH: (f32, f32) = (0.3, 0.6);

/// Where a body's belt is and the capsules its hips, thighs and shins are
/// fitted with, measured once from its model in the rest pose. Distances
/// are in metres, in the hip frame: the pelvis node's space turned so that
/// in the rest pose +X runs to the body's right, +Y forward and +Z up.
#[derive(Debug, Clone, PartialEq)]
pub struct HipRig {
    /// The body's nodes: the pelvis, the thighs and the shins (right,
    /// left).
    pub pelvis: usize,
    pub thighs: [usize; 2],
    pub shins: [usize; 2],
    /// The turn that takes the hip frame into the pelvis node's own space.
    pub turn: Quat,
    /// Which way is outward on each side along the hip frame's X: 1 on the
    /// right, −1 on the left.
    pub out: [f32; 2],
    /// Each side's belt loop at the hip joint's fore and aft place
    /// (`belt` adds the hilt's own offset).
    pub belt: [Vec3; 2],
    /// The capsule across the hips, in the hip frame.
    pub hips: Tapered,
    /// Each thigh's capsule, from the hip joint to the knee, in its thigh
    /// node's space. It is fitted to the outer side of the thigh and to a
    /// K1 robe's skirt over it.
    pub thigh: [Tapered; 2],
    /// Each shin's capsule, from the knee to the ankle, in its shin node's
    /// space.
    pub shin: [Tapered; 2],
    /// Each side's thigh and shin capsule in the rest pose, in the hip
    /// frame.
    pub rest_legs: [[Tapered; 2]; 2],
    /// The body's skin about the hips in the rest pose, in the hip frame:
    /// all but its arms (`cloth`), and its arms alone (`arms`). A hilt's
    /// belt loop and resting lean are fitted to them (`fit`).
    pub cloth: Surface,
    pub arms: Surface,
}

/// The rigs measured so far, by body model name and vertex count (K1 and
/// TSL share some body names), `None` for a body without hips and legs.
/// A rig is kept for as long as the game runs, as few bodies exist.
type Measured = BTreeMap<(String, usize), Option<&'static HipRig>>;

static MEASURED: Mutex<Measured> = Mutex::new(BTreeMap::new());

impl HipRig {
    /// The rig of body model `ir`, measured once.
    pub fn cached(ir: &ModelIr) -> Option<&'static HipRig> {
        let vertices = ir.meshes.iter().map(|mesh| mesh.positions.len()).sum();
        let key = (ir.name.to_ascii_lowercase(), vertices);
        let measured = || {
            MEASURED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        let known = measured().get(&key).copied();
        // Other threads can look up their bodies while this one is measured.
        known.unwrap_or_else(|| {
            let rig = HipRig::of(ir).map(|rig| &*Box::leak(Box::new(rig)));
            *measured().entry(key).or_insert(rig)
        })
    }

    /// The rig of body model `ir`, or `None` for a body without a pelvis,
    /// thighs and shins, each thigh hung from the pelvis and each shin from
    /// its thigh. It is measured on the body under its robe
    /// (`without_robe`).
    pub fn of(ir: &ModelIr) -> Option<HipRig> {
        let ir = &without_robe(ir);
        let pelvis = ir.node_index(hooks::PELVIS)?;
        let thighs = THIGHS.map(|name| ir.node_index(name));
        let shins = SHINS.map(|name| ir.node_index(name));
        let [Some(rt), Some(lt)] = thighs else {
            return None;
        };
        let [Some(rs), Some(ls)] = shins else {
            return None;
        };
        let (thighs, shins) = ([rt, lt], [rs, ls]);
        let parent = |node: usize| ir.nodes[node].parent;
        if thighs.iter().any(|&thigh| parent(thigh) != Some(pelvis))
            || (0..2).any(|side| parent(shins[side]) != Some(thighs[side]))
        {
            return None;
        }
        let (nodes, skin) = skeleton(ir, &rest_of(ir));
        let rest = |node: usize| nodes[node].rest;
        let pelvis_rest = rest(pelvis);
        // The hip frame: the pelvis's place in the rest pose, the model's
        // axes.
        let hip_frame = ragdoll::Frame::new(pelvis_rest.translation, Quat::IDENTITY);
        let to_hip = hip_frame.inverse();
        let at_hip = |p: Vec3| to_hip.point(p);
        let joint = |node: usize| at_hip(rest(node).translation);
        let hips_at = thighs.map(joint);
        let knees = shins.map(joint);
        let ankles = std::array::from_fn::<_, 2, _>(|side| {
            let foot = ir
                .node_index(FEET[side])
                .filter(|&foot| parent(foot) == Some(shins[side]));
            foot.map_or_else(|| knees[side] + (knees[side] - hips_at[side]), &joint)
        });
        let out = hips_at.map(|hip| if hip.x >= 0.0 { 1.0 } else { -1.0 });
        if out[0] == out[1] {
            return None;
        }
        let under = |node: usize, top: usize| {
            let mut at = Some(node);
            while let Some(n) = at {
                if n == top {
                    return true;
                }
                at = parent(n);
            }
            false
        };
        let arms: Vec<usize> = ARMS.iter().filter_map(|name| ir.node_index(name)).collect();
        let in_arm = |node: usize| arms.iter().any(|&arm| under(node, arm));
        let hip_z = (hips_at[0].z + hips_at[1].z) / 2.0;
        // The belt loop's width on each side.
        let (below, above, depth) = BELT_BAND;
        let belt = std::array::from_fn(|side| {
            let mut widths: Vec<f32> = (skin.iter())
                .filter(|vertex| !in_arm(vertex.node))
                .map(|vertex| at_hip(vertex.at))
                .filter(|p| p.z >= hip_z - below && p.z <= hip_z + above && p.y.abs() < depth)
                .map(|p| p.x * out[side])
                .filter(|&x| x > 0.0)
                .collect();
            let width = percentile(&mut widths, OUTER_SHARE).unwrap_or(BELT_WIDTH.0);
            let width = (width + BELT_CLEARANCE).clamp(BELT_WIDTH.0, BELT_WIDTH.1);
            Vec3::new(width * out[side], hips_at[side].y, hip_z + BELT_ABOVE_HIPS)
        });
        // No capsule reaches out past the belt loop at the hip joint, so the
        // loop always hangs outside the body: on `side`, the largest radius
        // a capsule about the hip joint may have.
        let reach = |side: usize| {
            (belt[side].x.abs() - hips_at[side].x.abs() - BELT_CLEARANCE).max(LIMB_RADIUS.0)
        };
        let reach_both = reach(0).min(reach(1));
        // The capsule across the hips: about the line between the hip
        // joints, fitted to the vertices the pelvis moves in the belt band.
        let mut across: Vec<f32> = (skin.iter())
            .filter(|vertex| vertex.node == pelvis)
            .map(|vertex| at_hip(vertex.at))
            .filter(|p| p.z >= hip_z - below && p.z <= hip_z + above)
            .map(|p| distance_to_segment(p, hips_at[0], hips_at[1]))
            .collect();
        let hip_radius = fitted(&mut across).min(reach_both);
        let hips = Tapered {
            ends: hips_at,
            radii: [hip_radius; 2],
        };
        // A limb's capsule from `from` to `to` (hip frame), fitted to the
        // vertices `moves` takes, on the outer side of `side`, and given in
        // the space of node `node`.
        let limb = |side: usize,
                    (from, to): (Vec3, Vec3),
                    node: usize,
                    moves: &dyn Fn(usize, Vec3) -> bool| {
            let along = to - from;
            let (mut upper, mut lower) = (Vec::new(), Vec::new());
            for vertex in &skin {
                let p = at_hip(vertex.at);
                if !moves(vertex.node, p) {
                    continue;
                }
                let t = (p - from).dot(along) / along.length_squared().max(1e-6);
                if !(0.0..=1.0).contains(&t) {
                    continue;
                }
                let foot = from + along * t;
                let gap = p.distance(foot);
                if (p.x - foot.x) * out[side] < OUTER_SIDE * gap {
                    continue;
                }
                if t < 0.5 {
                    upper.push(gap)
                } else {
                    lower.push(gap)
                }
            }
            let into = rest(node).inverse();
            let from_model = |p: Vec3| into.point(hip_frame.point(p));
            Tapered {
                ends: [from_model(from), from_model(to)],
                radii: [fitted(&mut upper), fitted(&mut lower)],
            }
        };
        let thigh = std::array::from_fn(|side| {
            // The thigh, and the part of the pelvis's skin below the hip
            // joints (`SKIRT_BELOW_HIPS`). Only the vertices on this side's
            // outer side count (`OUTER_SIDE`).
            let moves = |node: usize, p: Vec3| {
                (under(node, thighs[side]) && !under(node, shins[side]))
                    || (node == pelvis && p.z < hip_z - SKIRT_BELOW_HIPS)
            };
            let mut thigh = limb(side, (hips_at[side], knees[side]), thighs[side], &moves);
            thigh.radii[0] = thigh.radii[0].min(reach(side));
            thigh
        });
        let shin = std::array::from_fn(|side| {
            let foot = ir.node_index(FEET[side]);
            let moves = |node: usize, _: Vec3| {
                under(node, shins[side]) && foot.is_none_or(|foot| !under(node, foot))
            };
            limb(side, (knees[side], ankles[side]), shins[side], &moves)
        });
        let rest_legs = std::array::from_fn(|side| {
            let straight = |(from, to): (Vec3, Vec3), radii: [f32; 2]| Tapered {
                ends: [from, to],
                radii,
            };
            [
                straight((hips_at[side], knees[side]), thigh[side].radii),
                straight((knees[side], ankles[side]), shin[side].radii),
            ]
        });
        let worlds: Vec<asset_odyssey::model::Matrix> =
            ir.nodes.iter().map(|node| node.world).collect();
        let middle = pelvis_rest.translation;
        let band = (middle.z - SKIN_BAND.0, middle.z + SKIN_BAND.1);
        let about = |skin: BodySkin, reach: f32| {
            skin.surface(&worlds)
                .near(band, middle, reach)
                .moved(-middle)
        };
        let cloth = about(BodySkin::new(ir), SKIN_REACH.0);
        let arms = about(BodySkin::arms(ir), SKIN_REACH.1);
        Some(HipRig {
            rest_legs,
            cloth,
            arms,
            pelvis,
            thighs,
            shins,
            turn: pelvis_rest.rotation.inverse(),
            out,
            belt,
            hips,
            thigh,
            shin,
        })
    }

    /// Where the belt loop of a hilt of `kind` hangs on `side` (hip frame).
    pub fn belt(&self, side: usize, kind: HiltKind) -> Vec3 {
        let forward = match kind {
            HiltKind::Double => BELT_FORWARD.1,
            HiltKind::Single | HiltKind::Short | HiltKind::Crossguard => BELT_FORWARD.0,
        };
        self.belt[side] + Vec3::Y * forward
    }
}

/// Body model `ir` without its robe: every mesh on or under a robe bone
/// (`ROBE`), and every skinned mesh of which robe bones move at least
/// `ROBE_SHARE` of the vertices, its upper edge on the torso included.
/// TSL's Jedi robes hang such a coat over the body, open in front, and its
/// armours `pfbmm` and `pmbmm` a skirt behind. The hilt hangs from the belt
/// under them. A body that would be left with no skinned mesh, as a mod
/// that merges body and coat into one mesh would be, keeps them all.
fn without_robe(ir: &ModelIr) -> Cow<'_, ModelIr> {
    let robe_bone = |node: usize| ir.nodes[node].name.to_ascii_lowercase().contains(ROBE);
    let hangs_from_robe = |mesh: &MeshIr| match &mesh.skin {
        Some(skin) => {
            let moved = (0..skin.vertex_joints.len())
                .filter(|&vertex| top_joint(skin, vertex).is_some_and(robe_bone))
                .count();
            moved > 0 && moved as f32 >= ROBE_SHARE * skin.vertex_joints.len() as f32
        }
        None => {
            let mut at = Some(mesh.node);
            while let Some(node) = at {
                if robe_bone(node) {
                    return true;
                }
                at = ir.nodes[node].parent;
            }
            false
        }
    };
    if !ir.meshes.iter().any(hangs_from_robe) {
        return Cow::Borrowed(ir);
    }
    let mut body = ir.clone();
    body.meshes.retain(|mesh| !hangs_from_robe(mesh));
    if !body.meshes.iter().any(|mesh| mesh.skin.is_some()) {
        return Cow::Borrowed(ir);
    }
    Cow::Owned(body)
}

/// The radius that leaves `OUTER_SHARE` of `gaps` within it, clamped to
/// `LIMB_RADIUS`; the smallest radius for none.
fn fitted(gaps: &mut [f32]) -> f32 {
    percentile(gaps, OUTER_SHARE)
        .unwrap_or(LIMB_RADIUS.0)
        .clamp(LIMB_RADIUS.0, LIMB_RADIUS.1)
}

/// How far `p` is from the segment `a`–`b`.
fn distance_to_segment(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let along = b - a;
    let t = ((p - a).dot(along) / along.length_squared().max(1e-6)).clamp(0.0, 1.0);
    p.distance(a + along * t)
}
