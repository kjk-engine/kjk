//! Animation clips as keyframe tracks per node, read the way reone reads
//! them:
//!
//! - Position keys (controller 8) are offsets: the runtime adds
//!   `animation scale × key` to the node's rest position. xoreos adds the rest
//!   position first and scales the sum; the two agree when the scale is 1.
//! - Orientation keys (controller 20): two columns is one packed word per
//!   row (x, y, z in 11, 11 and 10 bits as `1 − v / 1023` (or 511), w the
//!   negative root of the rest, or 0 with x, y, z normalised when they
//!   already reach length 1); four columns are x, y, z, w.
//! - Bézier rows keep only their value (the first of three).
//! - Every other controller (an emitter's birth rate or colours, a light's
//!   colour) is kept as its first row, by node: what a pose clip sets
//!   (`charrec_light`'s alignment backdrops are clips of length 0).

use fmt_odyssey::DetFloat as _;
use fmt_odyssey::mdl::{self, Controller, Node};

use crate::model::{Matrix, ModelIr};

use mdl::{CONTROLLER_ORIENTATION as ORIENTATION, CONTROLLER_POSITION as POSITION};

/// How far from its rest place (metres) a clip keys a node it throws out of
/// sight (`AnimationIr::thrown`). In both games' death clips, the longest
/// real movement of a node is 11.3 m, by the krayt dragon, and the shortest
/// throw is 30 m, by the defense turrets.
const THROWN_M: f32 = 20.0;

#[derive(Debug, Clone)]
pub struct NodeTrack {
    pub node: String,
    /// (time, offset from the rest position).
    pub positions: Vec<(f32, [f32; 3])>,
    /// (time, rotation as x, y, z, w).
    pub orientations: Vec<(f32, [f32; 4])>,
}

/// A node's controllers other than position and orientation, at their
/// first row: (controller number, values).
#[derive(Debug, Clone)]
pub struct NodeSettings {
    pub node: String,
    pub keys: Vec<(u32, Vec<f32>)>,
}

#[derive(Debug, Clone)]
pub struct AnimationIr {
    pub name: String,
    pub length: f32,
    pub transition: f32,
    /// The node the clip applies under; `None` when it is the model itself
    /// (reone keeps the root only when it differs from the model name).
    pub root: Option<String>,
    pub tracks: Vec<NodeTrack>,
    pub settings: Vec<NodeSettings>,
    pub events: Vec<(f32, String)>,
}

fn rows(controller: &Controller) -> impl Iterator<Item = (f32, &[f32])> {
    let columns = usize::from(controller.columns);
    let stride = if controller.bezier {
        columns * 3
    } else {
        columns
    };
    controller
        .times
        .iter()
        .enumerate()
        .filter_map(move |(row, &time)| {
            let at = row * stride;
            controller
                .values
                .get(at..at + columns)
                .map(|values| (time, values))
        })
}

fn track(node: &Node) -> Option<NodeTrack> {
    let mut positions = Vec::new();
    let mut orientations = Vec::new();
    for controller in &node.controllers {
        match (controller.kind, controller.columns) {
            (POSITION, 3) => {
                positions.extend(rows(controller).map(|(t, v)| (t, [v[0], v[1], v[2]])));
            }
            (ORIENTATION, 2) => {
                // One packed word per row, kept in the float's bits.
                orientations.extend(
                    controller
                        .times
                        .iter()
                        .zip(&controller.values)
                        .map(|(&t, v)| (t, mdl::unpack_quaternion(v.to_bits()))),
                );
            }
            (ORIENTATION, 4) => {
                orientations.extend(rows(controller).map(|(t, v)| (t, [v[0], v[1], v[2], v[3]])));
            }
            _ => {}
        }
    }
    (!positions.is_empty() || !orientations.is_empty()).then(|| NodeTrack {
        node: node.name.clone(),
        positions,
        orientations,
    })
}

fn settings(node: &Node) -> Option<NodeSettings> {
    let keys: Vec<(u32, Vec<f32>)> = node
        .controllers
        .iter()
        .filter(|controller| !matches!(controller.kind, POSITION | ORIENTATION))
        .filter_map(|controller| Some((controller.kind, rows(controller).next()?.1.to_vec())))
        .collect();
    (!keys.is_empty()).then(|| NodeSettings {
        node: node.name.to_ascii_lowercase(),
        keys,
    })
}

fn collect(node: &Node, tracks: &mut Vec<NodeTrack>, set: &mut Vec<NodeSettings>) {
    tracks.extend(track(node));
    set.extend(settings(node));
    for child in &node.children {
        collect(child, tracks, set);
    }
}

impl AnimationIr {
    pub fn from_animation(animation: &mdl::Animation, model_name: &str) -> AnimationIr {
        let (mut tracks, mut settings) = (Vec::new(), Vec::new());
        collect(&animation.root, &mut tracks, &mut settings);
        let root = animation.root_name.trim().to_ascii_lowercase();
        AnimationIr {
            name: animation.name.to_ascii_lowercase(),
            length: animation.length,
            transition: animation.transition,
            root: (!root.is_empty() && !root.eq_ignore_ascii_case(model_name)).then_some(root),
            tracks,
            settings,
            events: animation.events.clone(),
        }
    }
}

impl AnimationIr {
    /// The track posing each of `model`'s nodes (by the model's node
    /// index): a track names its node without case, and takes it only where
    /// the model marks the node animated and it is at or under the clip's
    /// root. A root the model has no node by is the model itself: TSL's
    /// `p_kreiastunt` names its clips' root `p_kreiastunt01`, and Kreia
    /// gets up from the morgue's slab on them (`101kreia`).
    pub fn bind(&self, model: &ModelIr) -> Vec<Option<usize>> {
        self.bind_under(model, None)
    }

    /// Like [`Self::bind`], but restricts binding to nodes at or under
    /// `root_override` when provided (falling back to `self.root`), avoiding a
    /// full `AnimationIr` clone when binding upper-body variants.
    pub fn bind_under(&self, model: &ModelIr, root_override: Option<&str>) -> Vec<Option<usize>> {
        let n_nodes = model.nodes.len();
        let mut bound = vec![None; n_nodes];
        if self.tracks.is_empty() || n_nodes == 0 {
            return bound;
        }
        let ascii_hash = |s: &str| -> u32 {
            let mut h = 0x811c_9dc5u32;
            for b in s.bytes() {
                h ^= u32::from(b.to_ascii_lowercase());
                h = h.wrapping_mul(0x0100_0193);
            }
            h
        };
        let root = root_override
            .or(self.root.as_deref())
            .filter(|r| model.node_index(r).is_some());
        let table = (self.tracks.len().saturating_mul(n_nodes) > 128
            && n_nodes <= (u16::MAX as usize))
            .then(|| {
                let cap = (n_nodes * 2).next_power_of_two().max(16);
                let mask = cap - 1;
                let mut table = vec![u16::MAX; cap];
                for (idx, node) in model.nodes.iter().enumerate() {
                    let mut slot = (ascii_hash(&node.name) as usize) & mask;
                    loop {
                        let cur = table[slot];
                        if cur == u16::MAX {
                            table[slot] = idx as u16;
                            break;
                        }
                        // Keep the first node with a given case-insensitive name, matching `position`.
                        if model.nodes[cur as usize]
                            .name
                            .eq_ignore_ascii_case(&node.name)
                        {
                            break;
                        }
                        slot = (slot + 1) & mask;
                    }
                }
                (table, mask)
            });
        for (track, keys) in self.tracks.iter().enumerate() {
            let found = if let Some((ref table, mask)) = table {
                let mut slot = (ascii_hash(&keys.node) as usize) & mask;
                loop {
                    let cur = table[slot];
                    if cur == u16::MAX {
                        break None;
                    }
                    let idx = cur as usize;
                    if model.nodes[idx].name.eq_ignore_ascii_case(&keys.node) {
                        break Some(idx);
                    }
                    slot = (slot + 1) & mask;
                }
            } else {
                model.node_index(&keys.node)
            };
            let Some(node) = found else {
                continue;
            };
            if model.nodes[node].animated && root.is_none_or(|r| model.under(node, r)) {
                bound[node] = Some(track);
            }
        }
        bound
    }

    /// Which of `model`'s nodes the clip throws out of sight: those it
    /// keys further than `THROWN_M` from their rest place, with its
    /// position keys times `scale`. KOTOR's droids and turrets hide a part
    /// this way when their death blows it up. One clip throws a battle
    /// droid's upper body 100 m away, and another throws an assassin
    /// droid's body 10 km away.
    pub fn thrown(&self, model: &ModelIr, scale: f32) -> Vec<bool> {
        let far = |key: &[f32; 3]| {
            let [x, y, z] = key.map(|v| v * scale);
            x * x + y * y + z * z > THROWN_M * THROWN_M
        };
        self.bind(model)
            .into_iter()
            .map(|track| {
                track
                    .and_then(|track| self.tracks.get(track))
                    .is_some_and(|track| track.positions.iter().any(|(_, key)| far(key)))
            })
            .collect()
    }

    /// A node's place and turn relative to its parent `at` seconds in,
    /// as track `track` keys it: its rest place plus `scale` times the
    /// position key, the orientation key's turn; what the track does not
    /// key stays at rest.
    pub fn local(
        &self,
        track: Option<usize>,
        (rest_place, rest_turn): ([f32; 3], [f32; 4]),
        scale: f32,
        at: f32,
    ) -> ([f32; 3], [f32; 4]) {
        let track = track.and_then(|track| self.tracks.get(track));
        let place = track
            .and_then(|track| sample_position(&track.positions, at))
            .map_or(rest_place, |key| {
                [0, 1, 2].map(|i| rest_place[i] + scale * key[i])
            });
        let turn = track
            .and_then(|track| sample_orientation(&track.orientations, at))
            .unwrap_or(rest_turn);
        (place, turn)
    }
}

/// Node `node` of `model` in the model's space as `clip` (its `bind` of
/// the model, `bound`) poses it `at` seconds in: each node from the root
/// down at its `local` pose.
pub fn posed(
    model: &ModelIr,
    (clip, bound): (&AnimationIr, &[Option<usize>]),
    scale: f32,
    node: usize,
    at: f32,
) -> Matrix {
    let mut chain = vec![node];
    while let Some(parent) = chain.last().and_then(|&n| model.nodes.get(n)?.parent) {
        chain.push(parent);
    }
    chain
        .iter()
        .rev()
        .fold(crate::model::IDENTITY, |placed, &n| {
            let (place, turn) = clip.local(
                bound.get(n).copied().flatten(),
                (model.nodes[n].translation, model.nodes[n].rotation),
                scale,
                at,
            );
            crate::model::multiply(&placed, &crate::model::matrix(place, normalised(turn)))
        })
}

/// Every node of `model` in the model's space as `clip` poses it `at`
/// seconds in (`posed`, for all nodes at once: a node follows its parent,
/// which `ModelIr` lists before it).
pub fn pose(model: &ModelIr, clip: &AnimationIr, scale: f32, at: f32) -> Vec<Matrix> {
    let bound = clip.bind(model);
    let mut worlds: Vec<Matrix> = Vec::with_capacity(model.nodes.len());
    for (n, node) in model.nodes.iter().enumerate() {
        let (place, turn) = clip.local(bound[n], (node.translation, node.rotation), scale, at);
        let local = crate::model::matrix(place, normalised(turn));
        let parent = node.parent.map_or(crate::model::IDENTITY, |p| worlds[p]);
        worlds.push(crate::model::multiply(&parent, &local));
    }
    worlds
}

fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

fn quat_abs_dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    let a = normalised(a);
    let b = normalised(b);
    (a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3])
        .abs()
        .clamp(0.0, 1.0)
}

/// Flags for each node of `model` that is animated, carries a rigid
/// (unskinned) mesh of its own, and has no animated children.
///
/// Only leaf rigid attachments (such as teeth, eyes, and eyelids) can hold the
/// target model's own rest orientation under a borrowed supermodel clip.
/// Interior skeletal joints with animated children (such as the shoulders,
/// hips, and thighs of `l_drdprot` under `c_drdprot`, whose local rest
/// rotations cancel out down the limb chain) must play the supermodel's keys
/// together. Holding an interior joint at rest freezes its limb or twists its
/// children out of alignment.
fn leaf_rigid_flags(model: &ModelIr) -> Vec<bool> {
    let mut leaf_rigid = vec![false; model.nodes.len()];
    for mesh in model.meshes.iter().filter(|mesh| !mesh.skinned) {
        if let Some(flag) = leaf_rigid.get_mut(mesh.node) {
            *flag = true;
        }
    }
    for node in &model.nodes {
        if node.animated
            && let Some(parent) = node.parent
            && let Some(flag) = leaf_rigid.get_mut(parent)
        {
            *flag = false;
        }
    }
    for (flag, node) in leaf_rigid.iter_mut().zip(&model.nodes) {
        if !node.animated {
            *flag = false;
        }
    }
    leaf_rigid
}

fn world_rotation(model: &ModelIr, node: usize) -> [f32; 4] {
    let mut chain = Vec::new();
    let mut cur = Some(node);
    while let Some(idx) = cur {
        chain.push(idx);
        cur = model.nodes[idx].parent;
    }
    chain
        .into_iter()
        .rev()
        .fold([0.0, 0.0, 0.0, 1.0], |acc, idx| {
            normalised(quat_mul(acc, normalised(model.nodes[idx].rotation)))
        })
}

/// Cosine of half the maximum rest-pose orientation difference (`cos(60° / 2) =
/// cos(30°) = sqrt(3) / 2`) tolerated on an animated leaf rigid-mesh node
/// before a borrowed supermodel clip is rejected or stripped (avoiding
/// platform `libm` `acos`, as `REST_COS` does).
///
/// Full-install census across both KOTOR 1 and KOTOR 2 shows that every broken
/// rigid attachment is a leaf rigid mesh diverging by 90° to 180° (`n_rakata`
/// and `l_rakata` eyes on stalks, heads with flipped `teethUa` or `teethLa`,
/// `pmbtest` eyelids, and `l_drdprot02` thumbs). Articulated interior joints
/// with animated children (`l_drdprot` and `l_drdprot02` shoulders, hips, and
/// thighs) cancel out down their limb chains and must play the supermodel's
/// keys together.
pub const RIGID_REST_TURN_LIMIT_COS: f32 = 0.866_025_4;

/// Animated leaf node names (lowercase) of `target` that carry a rigid
/// (unskinned) mesh of their own, have no animated children, and whose rest
/// coordinate frame diverges from `parent`'s matching node by more than 60°
/// (`RIGID_REST_TURN_LIMIT_COS`, either in local rotation or, when parent
/// names differ, in parent world rotation).
pub fn unsafe_rigid_nodes(target: &ModelIr, parent: &ModelIr) -> std::collections::HashSet<String> {
    let leaf_rigid = leaf_rigid_flags(target);
    let mut unsafe_nodes = std::collections::HashSet::new();
    for (idx, own) in target.nodes.iter().enumerate() {
        if !leaf_rigid[idx] {
            continue;
        }
        let Some(shared_idx) = parent.node_index(&own.name) else {
            continue;
        };
        let shared = &parent.nodes[shared_idx];
        let local_mismatch =
            quat_abs_dot(own.rotation, shared.rotation) < RIGID_REST_TURN_LIMIT_COS;
        let parent_mismatch = match (own.parent, shared.parent) {
            (Some(0), Some(0)) | (None, None) => false,
            (Some(bp), Some(sp))
                if target.nodes[bp]
                    .name
                    .eq_ignore_ascii_case(&parent.nodes[sp].name) =>
            {
                false
            }
            (bp, sp) => {
                let bw = bp.map_or([0.0, 0.0, 0.0, 1.0], |p| world_rotation(target, p));
                let sw = sp.map_or([0.0, 0.0, 0.0, 1.0], |p| world_rotation(parent, p));
                quat_abs_dot(bw, sw) < RIGID_REST_TURN_LIMIT_COS
            }
        };
        if local_mismatch || parent_mismatch {
            unsafe_nodes.insert(own.name.to_ascii_lowercase());
        }
    }
    unsafe_nodes
}

/// Whether `clip` avoids turning any node in `unsafe_nodes`.
pub fn clip_avoids_nodes(
    clip: &AnimationIr,
    unsafe_nodes: &std::collections::HashSet<String>,
) -> bool {
    !clip.tracks.iter().any(|track| {
        !track.orientations.is_empty() && unsafe_nodes.contains(&track.node.to_ascii_lowercase())
    })
}

/// Returns a copy of `clip` with orientation keys cleared on every track whose
/// node is in `unsafe_nodes`, keeping the `NodeTrack` in place so `bind` and
/// `local` hold those nodes at the target model's own rest orientation
/// (as `clip_holding_rigid_rest` does).
pub fn clip_without_node_orientations(
    clip: &AnimationIr,
    unsafe_nodes: &std::collections::HashSet<String>,
) -> AnimationIr {
    let mut stripped = clip.clone();
    for track in &mut stripped.tracks {
        if !track.orientations.is_empty() && unsafe_nodes.contains(&track.node.to_ascii_lowercase())
        {
            track.orientations.clear();
        }
    }
    stripped
}

/// Whether a clip borrowed from `parent` is safe to play on `target` (a body
/// or hung head): every animated leaf node of `target` that carries a rigid
/// (unskinned) mesh of its own, has no animated children, and is turned by
/// `clip` rests within 60° (`RIGID_REST_TURN_LIMIT_COS`) of `parent`'s
/// matching node.
pub fn clip_fits_model(target: &ModelIr, parent: &ModelIr, clip: &AnimationIr) -> bool {
    let unsafe_nodes = unsafe_rigid_nodes(target, parent);
    unsafe_nodes.is_empty() || clip_avoids_nodes(clip, &unsafe_nodes)
}

/// How near two rotations must be to count as the same rest (their
/// quaternions' dot product): 0.9995, about 1.8°. It allows for the rounding
/// of compressed orientation keys and still tells a real small turn apart.
pub const REST_COS: f32 = 0.999_5;

/// The animated leaf nodes of `target` that carry a rigid (unskinned) mesh of
/// their own, have no animated children, and whose rest is turned from the
/// rest of `parent`'s node of the same name. Each lowercase node name comes
/// with the rest rotation of `parent`'s node, in a list so that rests from
/// several models can be gathered under one name.
///
/// A supermodel can key such a node at its own rest for a whole clip. In
/// both games, `S_Male02` keys `teethUa` and `teethLa` at their rest in every
/// frame. A head hung on a body of that chain, such as `n_admoffh` or
/// `pmhc01`, has teeth meshes of its own that rest turned another way. If
/// those teeth take the supermodel's keys, they stick out of the mouth like
/// prongs (https://github.com/kjk-engine/kjk/issues/1099).
///
/// Skinned bones and interior joints with animated children are left out. A
/// body's arms take the supermodel's keys, as the original game sets them,
/// even when the body's rest pose differs. `N_Sullustan`'s arms rest held
/// out, while `S_Female02`'s rest hanging down
/// (https://github.com/kjk-engine/kjk/issues/1187). `L_DrdProt`'s `Hip` rests
/// turned 180° relative to `C_DrdProt`'s `Hip`, cancelled out by its child
/// thighs; holding `Hip` at rest in `cpause1` while its thighs take the
/// supermodel's keys turns both legs backward.
pub fn rigid_rest_turns(
    target: &ModelIr,
    parent: &ModelIr,
) -> std::collections::HashMap<String, Vec<[f32; 4]>> {
    let leaf_rigid = leaf_rigid_flags(target);
    let mut turns = std::collections::HashMap::new();
    for (index, own) in target.nodes.iter().enumerate() {
        if !leaf_rigid[index] {
            continue;
        }
        let Some(shared) = parent.node_index(&own.name).map(|at| &parent.nodes[at]) else {
            continue;
        };
        if quat_abs_dot(own.rotation, shared.rotation) < REST_COS {
            turns.insert(own.name.to_ascii_lowercase(), vec![shared.rotation]);
        }
    }
    turns
}

/// A copy of `clip` without the orientation keys of some tracks. A track
/// loses them when its node is in `turns` (`rigid_rest_turns`) and every key
/// equals one of the rests listed for that node, the rest of the node in
/// the clip's own model. The track itself stays,
/// so `bind` still binds its node and `local` holds the node at the target's
/// own rest. Returns `None` when no track loses its keys, and the clip then
/// plays unchanged.
pub fn clip_holding_rigid_rest(
    clip: &AnimationIr,
    turns: &std::collections::HashMap<String, Vec<[f32; 4]>>,
) -> Option<AnimationIr> {
    let holds = |track: &NodeTrack| {
        let Some((_, rests)) =
            (turns.iter()).find(|(node, _)| node.eq_ignore_ascii_case(&track.node))
        else {
            return false;
        };
        !track.orientations.is_empty()
            && rests.iter().any(|&rest| {
                (track.orientations.iter()).all(|&(_, key)| quat_abs_dot(key, rest) >= REST_COS)
            })
    };
    let at: Vec<usize> = (clip.tracks.iter().enumerate())
        .filter(|(_, track)| holds(track))
        .map(|(at, _)| at)
        .collect();
    if at.is_empty() {
        return None;
    }
    let mut held = clip.clone();
    for at in at {
        held.tracks[at].orientations.clear();
    }
    Some(held)
}

fn normalised(q: [f32; 4]) -> [f32; 4] {
    let length = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if length > f32::EPSILON {
        q.map(|v| v / length)
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

/// Linear sampling between keys, clamped at the ends (xoreos and reone
/// both hold the first and last key).
pub fn sample_position(keys: &[(f32, [f32; 3])], time: f32) -> Option<[f32; 3]> {
    let (first, last) = (keys.first()?, keys.last()?);
    if time <= first.0 {
        return Some(first.1);
    }
    if time >= last.0 {
        return Some(last.1);
    }
    let next = keys.iter().position(|(t, _)| *t > time)?;
    let (a, b) = (keys[next - 1], keys[next]);
    let f = (time - a.0) / (b.0 - a.0).fmax(f32::EPSILON);
    Some([0, 1, 2].map(|i| a.1[i] + (b.1[i] - a.1[i]) * f))
}

/// Normalised linear interpolation along the shorter arc (xoreos flips the
/// second key past 90°; reone slerps); both clamp at the ends.
pub fn sample_orientation(keys: &[(f32, [f32; 4])], time: f32) -> Option<[f32; 4]> {
    let (first, last) = (keys.first()?, keys.last()?);
    if time <= first.0 {
        return Some(first.1);
    }
    if time >= last.0 {
        return Some(last.1);
    }
    let next = keys.iter().position(|(t, _)| *t > time)?;
    let (a, b) = (keys[next - 1], keys[next]);
    let f = (time - a.0) / (b.0 - a.0).fmax(f32::EPSILON);
    let dot: f32 = (0..4).map(|i| a.1[i] * b.1[i]).sum();
    let sign = if dot < 0.0 { -1.0 } else { 1.0 };
    let q = [0, 1, 2, 3].map(|i| a.1[i] * (1.0 - f) + sign * b.1[i] * f);
    let length = q
        .iter()
        .map(|v| v * v)
        .sum::<f32>()
        .sqrt()
        .fmax(f32::EPSILON);
    Some(q.map(|v| v / length))
}
