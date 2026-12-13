//! Clean-room glTF 2.0 (`.glb` and `.gltf`) humanoid animation importer and
//! KOTOR skeleton retargeter.
//!
//! - **Zero extra dependencies:** parses standard glTF 2.0 binary (`.glb`) and
//!   JSON (`.gltf` with external `.bin` or base64 data URIs) directly using
//!   `serde_json` and `glam`.
//! - **Universal humanoid bone mapping:** recognizes Mixamo, UE5 Mannequin /
//!   MetaHuman, Blender Rigify, Unity/VRM, and native KOTOR bone naming,
//!   stripping common prefixes (`mixamorig:`, `DEF-`, `Bip01_`, etc.) and
//!   collapsing multi-bone source spines (`spine_01..05`, `Spine`/`Spine1`/`Spine2`)
//!   cleanly across KOTOR's two spine nodes (`torso_g`, `torsoupr_g`).
//! - **Coordinate & rest-pose alignment:** converts standard glTF 2.0 Y-up /
//!   +Z-forward (proper SO(3) rotation, det = +1) or already-Z-up rigs into
//!   KOTOR's Z-up / +Y-forward / +X-right model space, aligns limb rest axes
//!   (handling A-pose vs T-pose), and keeps female off-spine collars unshifted
//!   so shoulders never shrug into the neck (`docs/SKELETON.md`).
//! - **Output:** bakes directly into `asset_odyssey::anim::AnimationIr`, ready
//!   for `scene::Animator` and `dir_loco::DirLoco`.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};
use std::path::Path;

use asset_odyssey::anim::{AnimationIr, NodeTrack};
use asset_odyssey::model::ModelIr;
use glam::{Mat3, Mat4, Quat, Vec3};
use serde_json::Value;

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLB_CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const GLB_CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

/// Standard glTF 2.0 (Y-up, +Z-forward, +X-left) to KOTOR (Z-up, +Y-forward, +X-right).
/// Proper rotation matrix (det = +1): X -> -X, Y -> +Z, Z -> +Y.
fn gltf_to_kotor_quat() -> Quat {
    Quat::from_mat3(&Mat3::from_cols(Vec3::NEG_X, Vec3::Z, Vec3::Y)).normalize()
}

/// Canonical humanoid bone slots mapped onto KOTOR's skeleton.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    Pelvis,
    SpineLower,
    SpineUpper,
    Neck,
    Head,
    CollarL,
    UpperArmL,
    ForearmL,
    HandL,
    CollarR,
    UpperArmR,
    ForearmR,
    HandR,
    ThighL,
    ShinL,
    FootL,
    ThighR,
    ShinR,
    FootR,
}

impl Slot {
    pub const ALL: &'static [Slot] = &[
        Slot::Pelvis,
        Slot::SpineLower,
        Slot::SpineUpper,
        Slot::Neck,
        Slot::Head,
        Slot::CollarL,
        Slot::UpperArmL,
        Slot::ForearmL,
        Slot::HandL,
        Slot::CollarR,
        Slot::UpperArmR,
        Slot::ForearmR,
        Slot::HandR,
        Slot::ThighL,
        Slot::ShinL,
        Slot::FootL,
        Slot::ThighR,
        Slot::ShinR,
        Slot::FootR,
    ];

    /// Target KOTOR humanoid node name for this slot.
    pub fn kotor_name(self) -> &'static str {
        match self {
            Slot::Pelvis => "pelvis_g",
            Slot::SpineLower => "torso_g",
            Slot::SpineUpper => "torsoupr_g",
            Slot::Neck => "neck_g",
            Slot::Head => "head_g",
            Slot::CollarL => "lcollar_g",
            Slot::UpperArmL => "lbicep_g",
            Slot::ForearmL => "lforearm_g",
            Slot::HandL => "lhand_g",
            Slot::CollarR => "rcollar_g",
            Slot::UpperArmR => "rbicep_g",
            Slot::ForearmR => "rforearm_g",
            Slot::HandR => "rhand_g",
            Slot::ThighL => "lthigh_g",
            Slot::ShinL => "lshin_g",
            Slot::FootL => "lfoot_g",
            Slot::ThighR => "rthigh_g",
            Slot::ShinR => "rshin_g",
            Slot::FootR => "rfoot_g",
        }
    }

    /// Child slot used to measure the limb's rest direction for A/T-pose alignment.
    fn aim_child(self) -> Option<Slot> {
        match self {
            Slot::CollarL => Some(Slot::UpperArmL),
            Slot::UpperArmL => Some(Slot::ForearmL),
            Slot::ForearmL => Some(Slot::HandL),
            Slot::CollarR => Some(Slot::UpperArmR),
            Slot::UpperArmR => Some(Slot::ForearmR),
            Slot::ForearmR => Some(Slot::HandR),
            Slot::ThighL => Some(Slot::ShinL),
            Slot::ShinL => Some(Slot::FootL),
            Slot::ThighR => Some(Slot::ShinR),
            Slot::ShinR => Some(Slot::FootR),
            _ => None,
        }
    }

    fn is_collar(self) -> bool {
        matches!(self, Slot::CollarL | Slot::CollarR)
    }

    fn is_lower_body(self) -> bool {
        matches!(
            self,
            Slot::Pelvis
                | Slot::ThighL
                | Slot::ShinL
                | Slot::FootL
                | Slot::ThighR
                | Slot::ShinR
                | Slot::FootR
        )
    }
}

/// Normalizes a bone name by lowercasing and stripping common rig namespaces/prefixes.
fn normalize_bone_name(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    if let Some((_, tail)) = s.rsplit_once(':') {
        s = tail.to_string();
    }
    for prefix in [
        "mixamorig_",
        "mixamorig",
        "valvebiped.bip01_",
        "bip01_",
        "bip001_",
        "cc_base_",
        "j_bip_c_",
        "j_bip_",
        "def-",
        "def_",
        "org-",
        "org_",
        "mch-",
    ] {
        if let Some(rest) = s.strip_prefix(prefix)
            && !rest.is_empty()
        {
            s = rest.to_string();
            break;
        }
    }
    s.replace([' ', '-', '.'], "_")
}

/// Classifies a source glTF node name into a canonical humanoid `Slot`.
pub fn classify_bone(name: &str) -> Option<Slot> {
    let n = normalize_bone_name(name);
    // Detect left/right markers cleanly.
    let left = n.starts_with("left")
        || n.starts_with("l_")
        || n.ends_with("_l")
        || n.ends_with("_left")
        || n.starts_with("lthigh")
        || n.starts_with("lshin")
        || n.starts_with("lfoot")
        || n.starts_with("lbicep")
        || n.starts_with("lforearm")
        || n.starts_with("lhand")
        || n.starts_with("lcollar")
        || n.starts_with("lclav");
    let right = !left
        && (n.starts_with("right")
            || n.starts_with("r_")
            || n.ends_with("_r")
            || n.ends_with("_right")
            || n.starts_with("rthigh")
            || n.starts_with("rshin")
            || n.starts_with("rfoot")
            || n.starts_with("rbicep")
            || n.starts_with("rforearm")
            || n.starts_with("rhand")
            || n.starts_with("rcollar")
            || n.starts_with("rclav"));

    if matches!(
        n.as_str(),
        "pelvis" | "pelvis_g" | "hips" | "hip" | "root_hips" | "cog"
    ) {
        return Some(Slot::Pelvis);
    }
    if matches!(
        n.as_str(),
        "torso_g"
            | "spine"
            | "spine_01"
            | "spine1"
            | "spine_1"
            | "abdomen"
            | "waist"
            | "lower_lumbar"
    ) {
        return Some(Slot::SpineLower);
    }
    if matches!(
        n.as_str(),
        "torsoupr_g"
            | "chest"
            | "upperchest"
            | "upper_chest"
            | "spine2"
            | "spine_2"
            | "spine_02"
            | "spine_03"
            | "spine_04"
            | "spine_05"
            | "spine3"
            | "spine_002"
            | "spine_003"
            | "thoracic"
    ) {
        return Some(Slot::SpineUpper);
    }
    if matches!(
        n.as_str(),
        "neck" | "neck_g" | "neck_01" | "neck_02" | "cervical"
    ) {
        return Some(Slot::Neck);
    }
    if matches!(n.as_str(), "head" | "head_g" | "cranium") {
        return Some(Slot::Head);
    }

    // Ignore twist / roll / IK helper bones so they never steal primary limb slots.
    if n.contains("twist") || n.contains("roll") || n.contains("ik") || n.contains("toe") {
        return None;
    }

    if left {
        if n.contains("collar") || n.contains("clav") || n.contains("shoulder") {
            return Some(Slot::CollarL);
        }
        if n.contains("upperarm")
            || n.contains("upper_arm")
            || n.contains("bicep")
            || n.contains("humerus")
            || n.ends_with("arm") && !n.contains("fore") && !n.contains("lower")
        {
            return Some(Slot::UpperArmL);
        }
        if n.contains("forearm")
            || n.contains("lowerarm")
            || n.contains("lower_arm")
            || n.contains("elbow")
            || n.contains("radius")
        {
            return Some(Slot::ForearmL);
        }
        if n.contains("hand") || n.contains("wrist") {
            return Some(Slot::HandL);
        }
        if n.contains("thigh") || n.contains("upleg") || n.contains("up_leg") || n.contains("femur")
        {
            return Some(Slot::ThighL);
        }
        if n.contains("shin")
            || n.contains("calf")
            || n.contains("tibia")
            || n.contains("knee")
            || (n.contains("leg") && !n.contains("up"))
        {
            return Some(Slot::ShinL);
        }
        if n.contains("foot") || n.contains("ankle") || n.contains("talus") {
            return Some(Slot::FootL);
        }
    } else if right {
        if n.contains("collar") || n.contains("clav") || n.contains("shoulder") {
            return Some(Slot::CollarR);
        }
        if n.contains("upperarm")
            || n.contains("upper_arm")
            || n.contains("bicep")
            || n.contains("humerus")
            || n.ends_with("arm") && !n.contains("fore") && !n.contains("lower")
        {
            return Some(Slot::UpperArmR);
        }
        if n.contains("forearm")
            || n.contains("lowerarm")
            || n.contains("lower_arm")
            || n.contains("elbow")
            || n.contains("radius")
        {
            return Some(Slot::ForearmR);
        }
        if n.contains("hand") || n.contains("wrist") {
            return Some(Slot::HandR);
        }
        if n.contains("thigh") || n.contains("upleg") || n.contains("up_leg") || n.contains("femur")
        {
            return Some(Slot::ThighR);
        }
        if n.contains("shin")
            || n.contains("calf")
            || n.contains("tibia")
            || n.contains("knee")
            || (n.contains("leg") && !n.contains("up"))
        {
            return Some(Slot::ShinR);
        }
        if n.contains("foot") || n.contains("ankle") || n.contains("talus") {
            return Some(Slot::FootR);
        }
    }
    None
}

/// A parsed glTF 2.0 node in its local rest pose.
#[derive(Debug, Clone)]
pub struct GltfNode {
    pub name: String,
    pub parent: Option<usize>,
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interp {
    Linear,
    Step,
    CubicSpline,
}

/// One animation track targeting a single glTF node.
#[derive(Debug, Clone)]
pub struct GltfTrack {
    pub node: usize,
    pub times: Vec<f32>,
    pub interp: Interp,
    pub values: TrackValues,
}

#[derive(Debug, Clone)]
pub enum TrackValues {
    Translation(Vec<Vec3>),
    Rotation(Vec<Quat>),
}

/// A parsed glTF 2.0 animation clip.
#[derive(Debug, Clone)]
pub struct GltfClip {
    pub name: String,
    pub length: f32,
    pub tracks: Vec<GltfTrack>,
}

/// Parsed glTF 2.0 skeleton + animation document.
#[derive(Debug, Clone)]
pub struct GltfDocument {
    pub nodes: Vec<GltfNode>,
    pub clips: Vec<GltfClip>,
}

impl GltfDocument {
    /// Loads a `.glb` or `.gltf` file from disk.
    pub fn from_path(path: &Path) -> Result<GltfDocument, String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("{}: failed to read: {e}", path.display()))?;
        let base_dir = path.parent();
        Self::from_bytes(&bytes, base_dir)
    }

    /// Parses `.glb` or `.gltf` bytes (resolving external `.bin` buffers from `base_dir` if given).
    pub fn from_bytes(bytes: &[u8], base_dir: Option<&Path>) -> Result<GltfDocument, String> {
        let (json, bin_chunk) = if bytes.len() >= 12
            && u32::from_le_bytes(bytes[0..4].try_into().unwrap()) == GLB_MAGIC
        {
            parse_glb(bytes)?
        } else {
            let v: Value =
                serde_json::from_slice(bytes).map_err(|e| format!("glTF JSON parse error: {e}"))?;
            (v, None)
        };

        let buffers = load_buffers(&json, bin_chunk, base_dir)?;
        let nodes = parse_nodes(&json)?;
        let clips = parse_animations(&json, &buffers, nodes.len())?;
        Ok(GltfDocument { nodes, clips })
    }

    /// Evaluates local TRS for every node at time `t` in `clip`.
    fn pose_at(&self, clip: &GltfClip, t: f32) -> Vec<(Vec3, Quat)> {
        let mut locals: Vec<(Vec3, Quat)> = self
            .nodes
            .iter()
            .map(|n| (n.translation, n.rotation))
            .collect();
        for track in &clip.tracks {
            if track.node >= locals.len() || track.times.is_empty() {
                continue;
            }
            match &track.values {
                TrackValues::Translation(vals) => {
                    if let Some(v) = sample_vec3(&track.times, vals, track.interp, t) {
                        locals[track.node].0 = v;
                    }
                }
                TrackValues::Rotation(vals) => {
                    if let Some(q) = sample_quat(&track.times, vals, track.interp, t) {
                        locals[track.node].1 = q;
                    }
                }
            }
        }
        locals
    }

    /// Computes world `(pos, rot)` for every node from local `(t, r)` arrays.
    fn globals(&self, locals: &[(Vec3, Quat)]) -> Vec<(Vec3, Quat)> {
        let mut out: Vec<Option<(Vec3, Quat)>> = vec![None; self.nodes.len()];
        fn resolve(
            idx: usize,
            nodes: &[GltfNode],
            locals: &[(Vec3, Quat)],
            out: &mut [Option<(Vec3, Quat)>],
            depth: usize,
        ) -> (Vec3, Quat) {
            if let Some(cached) = out[idx] {
                return cached;
            }
            if depth > nodes.len() {
                return (Vec3::ZERO, Quat::IDENTITY);
            }
            let (lt, lr) = locals[idx];
            let res = match nodes[idx].parent {
                Some(p) if p < nodes.len() => {
                    let (pt, pr) = resolve(p, nodes, locals, out, depth + 1);
                    let scale = nodes[p].scale;
                    let t = pt + pr * (lt * scale);
                    let r = (pr * lr).normalize();
                    (t, r)
                }
                _ => (lt, lr.normalize()),
            };
            out[idx] = Some(res);
            res
        }
        for i in 0..self.nodes.len() {
            resolve(i, &self.nodes, locals, &mut out, 0);
        }
        out.into_iter()
            .map(|v| v.unwrap_or((Vec3::ZERO, Quat::IDENTITY)))
            .collect()
    }
}

/// Retargeting options for converting a glTF humanoid clip onto a KOTOR body.
#[derive(Debug, Clone, Copy)]
pub struct RetargetOptions {
    /// Sample rate (Hz) baked into `AnimationIr`.
    pub sample_hz: f32,
    /// Strip horizontal (XY) pelvis root motion so loops stay in-place.
    pub in_place: bool,
    /// Emit only lower-body tracks (pelvis + legs) when true.
    pub legs_only: bool,
}

impl Default for RetargetOptions {
    fn default() -> Self {
        RetargetOptions {
            sample_hz: 30.0,
            in_place: true,
            legs_only: false,
        }
    }
}

/// Retargets `clip` from `doc` onto KOTOR model `target`, returning a ready-to-bind
/// `AnimationIr`.
pub fn retarget_clip(
    doc: &GltfDocument,
    clip: &GltfClip,
    target: &ModelIr,
    options: RetargetOptions,
) -> Result<AnimationIr, String> {
    if doc.nodes.is_empty() {
        return Err(format!("{}: glTF document has no nodes", clip.name));
    }
    let slot_map = build_slot_map(doc);
    let Some(&src_pelvis) = slot_map.get(&Slot::Pelvis) else {
        return Err(format!(
            "{}: could not identify a humanoid pelvis/hips bone in glTF",
            clip.name
        ));
    };

    // Rest globals in source space.
    let src_rest_locals: Vec<(Vec3, Quat)> = doc
        .nodes
        .iter()
        .map(|n| (n.translation, n.rotation))
        .collect();
    let src_rest_raw = doc.globals(&src_rest_locals);

    // Auto-detect source up axis (standard glTF Y-up vs Z-up exports).
    let basis = detect_basis_to_kotor(&slot_map, &src_rest_raw);
    let to_kotor = |g: (Vec3, Quat)| -> (Vec3, Quat) { (basis * g.0, (basis * g.1).normalize()) };
    let src_rest: Vec<(Vec3, Quat)> = src_rest_raw.iter().copied().map(to_kotor).collect();

    // Compute KOTOR target rest globals and lookup by slot.
    // Note: on separate-head KOTOR bodies (`pmbcm`, `pmbnm` Jedi robe),
    // `headhook` rides on `torsoupr_g` and `neck_g` lives in the head model;
    // never key `necklwr_g` so the body/head collar seam stays airtight.
    let kotor_rest = kotor_rest_globals(target);
    let mut kotor_slots: BTreeMap<Slot, usize> = BTreeMap::new();
    for &slot in Slot::ALL {
        if let Some(idx) = target.node_index(slot.kotor_name()) {
            kotor_slots.insert(slot, idx);
        }
    }
    let body_lacks_neck = !kotor_slots.contains_key(&Slot::Neck);
    let Some(&k_pelvis) = kotor_slots.get(&Slot::Pelvis) else {
        return Err(format!(
            "{}: target KOTOR model '{}' lacks pelvis_g",
            clip.name, target.name
        ));
    };

    // Precompute rest-pose 3D orthonormal alignment quaternion per slot.
    // - Collars always keep `IDENTITY` so source clavicle rest offsets (e.g. UE5
    //   clavicles angled 40° backward) never pinch KOTOR's shoulder sockets.
    // - Limbs align both bone direction and anatomical forward plane (`+Y`) so
    //   T-pose ↔ A-pose conversion introduces zero spurious elbow/knee twist.
    // - Hands/feet inherit their parent forearm/shin rest alignment so wrists and
    //   ankles never inherit a 45° rest-pose kink.
    let mut align: BTreeMap<Slot, Quat> = BTreeMap::new();
    for &slot in Slot::ALL {
        let Some(&s_idx) = slot_map.get(&slot) else {
            continue;
        };
        let Some(&k_idx) = kotor_slots.get(&slot) else {
            continue;
        };
        if slot.is_collar() {
            align.insert(slot, Quat::IDENTITY);
            continue;
        }
        let q = slot
            .aim_child()
            .and_then(|child| {
                let &sc = slot_map.get(&child)?;
                let &kc = kotor_slots.get(&child)?;
                let s_dir = (src_rest[sc].0 - src_rest[s_idx].0).normalize_or_zero();
                let k_dir = (kotor_rest[kc].0 - kotor_rest[k_idx].0).normalize_or_zero();
                (s_dir.length_squared() > 0.5 && k_dir.length_squared() > 0.5)
                    .then(|| align_limb_frame(k_dir, s_dir, Vec3::Y))
            })
            .unwrap_or(Quat::IDENTITY);
        align.insert(slot, q);
    }
    if let Some(&q) = align.get(&Slot::ForearmL) {
        align.insert(Slot::HandL, q);
    }
    if let Some(&q) = align.get(&Slot::ForearmR) {
        align.insert(Slot::HandR, q);
    }
    // Keep FootL/FootR at Quat::IDENTITY: both KOTOR (`lfoot_g`/`rfoot_g`) and
    // glTF ankles already rest horizontal on the floor, whereas KOTOR's rest
    // shin angles backward ~12–18° from knee to heel. Copying `align[ShinL/R]`
    // onto the feet permanently tilted both boots toe-up (heel-walking).

    // Rest spine chord (pelvis -> neck/chest) for hunch-free spine curve transfer.
    let src_spine_top = slot_map
        .get(&Slot::Neck)
        .or_else(|| slot_map.get(&Slot::SpineUpper))
        .copied();
    let src_chord_rest = src_spine_top
        .map(|top| (src_rest[top].0 - src_rest[src_pelvis].0).normalize_or_zero())
        .filter(|v| v.length_squared() > 0.5);

    // Height ratio for pelvis travel scaling.
    let src_foot_z = [Slot::FootL, Slot::FootR]
        .iter()
        .filter_map(|s| slot_map.get(s).map(|&i| src_rest[i].0.z))
        .fold(f32::INFINITY, f32::min);
    let src_pelvis_h = if src_foot_z.is_finite() {
        (src_rest[src_pelvis].0.z - src_foot_z).max(0.2)
    } else {
        src_rest[src_pelvis].0.z.abs().max(0.2)
    };
    let k_foot_z = [Slot::FootL, Slot::FootR]
        .iter()
        .filter_map(|s| kotor_slots.get(s).map(|&i| kotor_rest[i].0.z))
        .fold(f32::INFINITY, f32::min);
    let k_pelvis_h = if k_foot_z.is_finite() {
        (kotor_rest[k_pelvis].0.z - k_foot_z).max(0.2)
    } else {
        kotor_rest[k_pelvis].0.z.abs().max(0.2)
    };
    let height_scale = (k_pelvis_h / src_pelvis_h).clamp(0.25, 4.0);
    let anim_scale = if target.animation_scale.abs() > 1e-4 {
        target.animation_scale
    } else {
        1.0
    };

    // Order target KOTOR nodes top-down so parents are always solved before children.
    let mut active_slots: Vec<(Slot, usize, usize)> = Slot::ALL
        .iter()
        .filter(|&&slot| !options.legs_only || slot.is_lower_body())
        .filter_map(|&slot| Some((slot, *slot_map.get(&slot)?, *kotor_slots.get(&slot)?)))
        .collect();
    active_slots.sort_by_key(|&(_, _, k_idx)| node_depth(target, k_idx));

    // Auto-trim 2-cycle locomotion clips (e.g. a 4-step jog) to 1 clean 2-step
    // cycle so phase-locked blending across clips stays 1:1 synchronized.
    let length = if options.in_place {
        detect_single_cycle_length(doc, clip)
    } else {
        clip.length.max(0.0)
    };
    let hz = options.sample_hz.clamp(10.0, 120.0);
    let steps = if length <= 1e-4 {
        1
    } else {
        ((length * hz).ceil() as usize).max(2)
    };

    let mut per_node_ori: BTreeMap<usize, Vec<(f32, [f32; 4])>> = BTreeMap::new();
    // Apply vertical/root travel on the lowest common ancestor of `pelvis_g` and
    // `torso_g` (`rootdummy` on real KOTOR rigs, same node `asset_ja::rig` moves)
    // so lower body and upper body move together as one connected skeleton.
    let k_travel = travel_root(target, k_pelvis);
    let k_torso = kotor_slots.get(&Slot::SpineLower).copied();
    let travel_animated = target.nodes[k_travel].animated;
    let k_travel_parent_rot = target.nodes[k_travel]
        .parent
        .map_or(Quat::IDENTITY, |p| kotor_rest[p].1);
    let k_pelvis_parent_rot = target.nodes[k_pelvis]
        .parent
        .map_or(Quat::IDENTITY, |p| kotor_rest[p].1);
    let k_torso_parent_rot = k_torso
        .and_then(|t_idx| target.nodes[t_idx].parent)
        .map_or(Quat::IDENTITY, |p| kotor_rest[p].1);

    let mut travel_pos: Vec<(f32, [f32; 3])> = Vec::with_capacity(steps + 1);
    let mut pelvis_pos: Vec<(f32, [f32; 3])> = Vec::with_capacity(steps + 1);
    let mut torso_pos: Vec<(f32, [f32; 3])> = Vec::with_capacity(steps + 1);

    for step in 0..=steps {
        let t = if steps == 1 && length <= 1e-4 {
            0.0
        } else {
            (step as f32 / steps as f32) * length
        };
        let src_locals = doc.pose_at(clip, t);
        let src_anim: Vec<(Vec3, Quat)> =
            doc.globals(&src_locals).into_iter().map(to_kotor).collect();

        // Precompute overall spine chord swing and chest delta for this frame so
        // KOTOR's two spine bones (`torso_g`, `torsoupr_g`) match the source
        // pelvis->neck silhouette without exaggerating upper-spine hunch, and
        // collars follow with gentle damped shoulder shrug.
        let spine_swing = src_chord_rest.and_then(|rest_chord| {
            let top = src_spine_top?;
            let anim_chord = (src_anim[top].0 - src_anim[src_pelvis].0).normalize_or_zero();
            (anim_chord.length_squared() > 0.5)
                .then(|| Quat::from_rotation_arc(rest_chord, anim_chord))
        });
        let raw_chest_delta = slot_map
            .get(&Slot::SpineUpper)
            .map(|&s| (src_anim[s].1 * src_rest[s].1.inverse()).normalize())
            .unwrap_or(Quat::IDENTITY);
        let mut solved_chest_delta = raw_chest_delta;

        // Track solved KOTOR global rotations for mapped nodes this frame.
        let mut solved_slot: BTreeMap<usize, Quat> = BTreeMap::new();

        for &(slot, s_idx, k_idx) in &active_slots {
            // Recompute parent global from any solved ancestors.
            let parent_global = resolve_kotor_parent_rot(target, k_idx, &solved_slot, &kotor_rest);
            let raw_delta = (src_anim[s_idx].1 * src_rest[s_idx].1.inverse()).normalize();
            let delta = match slot {
                Slot::SpineLower => {
                    if let (Some(swing), Some(axis)) = (spine_swing, src_chord_rest) {
                        let twist = twist_about(raw_delta, axis);
                        (Quat::IDENTITY.slerp(swing, 0.45) * twist).normalize()
                    } else {
                        raw_delta
                    }
                }
                Slot::SpineUpper => {
                    let d = if let (Some(swing), Some(axis)) = (spine_swing, src_chord_rest) {
                        // On separate-head KOTOR bodies (`headhook` hanging off
                        // `torsoupr_g` with no body `neck_g`), preserve full
                        // athletic human ribcage counter-rotation up to ±22°
                        // (softly compressing only extreme >22° stylized twists)
                        // so shoulder-driven arm swing reads organically while
                        // `head_look` holds the hung head level on the cursor.
                        let raw_twist = twist_about(raw_delta, axis);
                        let twist = if body_lacks_neck {
                            let (ax, ang) = raw_twist.to_axis_angle();
                            let knee = 22.0_f32.to_radians();
                            let ceil = 26.0_f32.to_radians();
                            let out_ang = if ang <= knee {
                                ang
                            } else {
                                (knee + (ang - knee) * 0.35).min(ceil)
                            };
                            if ang > 1e-4 {
                                Quat::from_axis_angle(ax, out_ang)
                            } else {
                                Quat::IDENTITY
                            }
                        } else {
                            raw_twist
                        };
                        (swing * twist).normalize()
                    } else {
                        raw_delta
                    };
                    solved_chest_delta = d;
                    d
                }
                Slot::Neck => {
                    let yaw_twist = twist_about(raw_delta, Vec3::Z);
                    let pitch_roll = (raw_delta * yaw_twist.inverse()).normalize();
                    (pitch_roll * Quat::IDENTITY.slerp(yaw_twist, 0.55)).normalize()
                }
                Slot::CollarL | Slot::CollarR => {
                    let rel = (raw_chest_delta.inverse() * raw_delta).normalize();
                    (solved_chest_delta * Quat::IDENTITY.slerp(rel, 0.90)).normalize()
                }
                Slot::FootL | Slot::FootR => {
                    // Rigid KOTOR knee-high boots lack a toe/ball hinge, so
                    // barefoot 20–25° heel-strike dorsiflexion reads as stiff
                    // toe-up heel-walking. Softly cap toe-up dorsiflexion at
                    // ~9° while preserving full toe-down push-off plantarflexion.
                    let fwd = (raw_delta * Vec3::Y).normalize_or(Vec3::Y);
                    let pitch = fwd.z.clamp(-1.0, 1.0).asin();
                    let soft_start = 4.5_f32.to_radians();
                    let span = 4.5_f32.to_radians();
                    if pitch > soft_start {
                        let clamped = soft_start + span * ((pitch - soft_start) / span).tanh();
                        let excess = pitch - clamped;
                        let right_axis = fwd.cross(Vec3::Z).normalize_or(Vec3::X);
                        (Quat::from_axis_angle(right_axis, -excess) * raw_delta).normalize()
                    } else {
                        raw_delta
                    }
                }
                _ => raw_delta,
            };
            let al = align.get(&slot).copied().unwrap_or(Quat::IDENTITY);
            let target_global = (delta * al * kotor_rest[k_idx].1).normalize();
            let mut local = (parent_global.inverse() * target_global).normalize();
            // Keep quaternion hemisphere continuous across keys.
            if let Some(prev) = per_node_ori.get(&k_idx).and_then(|v| v.last()) {
                let pq = Quat::from_xyzw(prev.1[0], prev.1[1], prev.1[2], prev.1[3]);
                if pq.dot(local) < 0.0 {
                    local = -local;
                }
            }
            solved_slot.insert(k_idx, target_global);
            per_node_ori
                .entry(k_idx)
                .or_default()
                .push((t, [local.x, local.y, local.z, local.w]));
        }

        // Root translation offset relative to rest.
        let mut disp = (src_anim[src_pelvis].0 - src_rest[src_pelvis].0) * height_scale;
        if options.in_place {
            disp.x = 0.0;
            disp.y = 0.0;
            // Level pitched boots whose ankle is above the floor before
            // computing floor clearance: Mixamo's ankle pitches sharply during
            // toe-off (relying on its separate ToeBase bone), whereas KOTOR's
            // boot is a rigid 17 cm plank. Leveling the foot bone directly
            // prevents retargeting from injecting sharp +5..+8 cm vertical
            // sawtooth spikes into the pelvis on every step.
            for f_idx in [
                kotor_slots.get(&Slot::FootL).copied(),
                kotor_slots.get(&Slot::FootR).copied(),
            ]
            .into_iter()
            .flatten()
            {
                let rest_ankle_z = kotor_rest[f_idx].0.z.max(0.0);
                let rest_rot = kotor_rest[f_idx].1;
                let (posed_pos, posed_rot) =
                    resolve_kotor_node_pose(target, f_idx, k_travel, disp, &solved_slot);
                let delta_rot = (posed_rot * rest_rot.inverse()).normalize();
                let ankle_sole = posed_pos.z - rest_ankle_z;
                let toe_z = posed_pos.z + (delta_rot * Vec3::new(0.0, 0.17, -rest_ankle_z)).z;
                let heel_z = posed_pos.z + (delta_rot * Vec3::new(0.0, -0.07, -rest_ankle_z)).z;
                if ankle_sole >= -0.008 && (toe_z < 0.0 || heel_z < 0.0) {
                    let fwd = (delta_rot * Vec3::Y).normalize_or(Vec3::Y);
                    let right = fwd.cross(Vec3::Z).normalize_or(Vec3::X);
                    let pitch = if toe_z < 0.0 && toe_z <= heel_z {
                        ((-toe_z) / 0.17).clamp(0.0, 0.99).asin() + 0.015
                    } else if heel_z < 0.0 {
                        -(((-heel_z) / 0.07).clamp(0.0, 0.99).asin() + 0.015)
                    } else {
                        0.0
                    };
                    if pitch.abs() > 1e-4 {
                        let new_global =
                            (Quat::from_axis_angle(right, pitch) * posed_rot).normalize();
                        let parent_global =
                            resolve_kotor_parent_rot(target, f_idx, &solved_slot, &kotor_rest);
                        let mut local = (parent_global.inverse() * new_global).normalize();
                        solved_slot.insert(f_idx, new_global);
                        if let Some(track) = per_node_ori.get_mut(&f_idx) {
                            if track.len() >= 2 {
                                let prev = track[track.len() - 2].1;
                                let pq = Quat::from_xyzw(prev[0], prev[1], prev[2], prev[3]);
                                if pq.dot(local) < 0.0 {
                                    local = -local;
                                }
                            }
                            if let Some(last) = track.last_mut() {
                                last.1 = [local.x, local.y, local.z, local.w];
                            }
                        }
                    }
                }
            }
            // Guarantee neither boot clips below the target KOTOR rig's floor
            // plane (`z = 0`) after foot-pitch leveling.
            let min_sole = min_kotor_sole_z(
                target,
                k_travel,
                disp,
                &solved_slot,
                &kotor_rest,
                kotor_slots.get(&Slot::FootL).copied(),
                kotor_slots.get(&Slot::FootR).copied(),
            );
            if min_sole < 0.0 {
                disp.z -= min_sole;
            }
        }
        if travel_animated {
            let local_disp = (k_travel_parent_rot.inverse() * disp) / anim_scale;
            travel_pos.push((t, local_disp.to_array()));
        } else {
            let p_disp = (k_pelvis_parent_rot.inverse() * disp) / anim_scale;
            pelvis_pos.push((t, p_disp.to_array()));
            let t_disp = (k_torso_parent_rot.inverse() * disp) / anim_scale;
            torso_pos.push((t, t_disp.to_array()));
        }
    }

    // Smooth high-frequency vertical root kinks (2-pass cyclic binomial filter)
    // across in-place locomotion loops so step contacts never inject sharp d2z
    // vertical stutters while preserving exact loop continuity (`end == start`).
    if options.in_place && steps >= 6 {
        let smooth_cyclic_pos = |keys: &mut [(f32, [f32; 3])]| {
            let n = keys.len().saturating_sub(1);
            if n < 6 {
                return;
            }
            for _ in 0..2 {
                let src: Vec<[f32; 3]> = keys[..n].iter().map(|k| k.1).collect();
                for i in 0..n {
                    let prev = src[(i + n - 1) % n];
                    let cur = src[i];
                    let next = src[(i + 1) % n];
                    for axis in 0..3 {
                        keys[i].1[axis] = 0.25 * prev[axis] + 0.50 * cur[axis] + 0.25 * next[axis];
                    }
                }
                keys[n].1 = keys[0].1;
            }
        };
        if travel_animated {
            smooth_cyclic_pos(&mut travel_pos);
        } else {
            smooth_cyclic_pos(&mut pelvis_pos);
            smooth_cyclic_pos(&mut torso_pos);
        }
    }

    let mut tracks = Vec::with_capacity(per_node_ori.len() + 1);
    let mut travel_emitted = false;
    for (k_idx, orientations) in per_node_ori {
        let positions = if travel_animated && k_idx == k_travel {
            travel_emitted = true;
            travel_pos.clone()
        } else if !travel_animated && k_idx == k_pelvis {
            pelvis_pos.clone()
        } else if !travel_animated && Some(k_idx) == k_torso {
            torso_pos.clone()
        } else {
            Vec::new()
        };
        tracks.push(NodeTrack {
            node: target.nodes[k_idx].name.clone(),
            positions,
            orientations,
        });
    }
    if travel_animated && !travel_emitted && !travel_pos.is_empty() {
        tracks.push(NodeTrack {
            node: target.nodes[k_travel].name.clone(),
            positions: travel_pos,
            orientations: Vec::new(),
        });
    }

    Ok(AnimationIr {
        name: clip.name.to_ascii_lowercase(),
        length,
        transition: 0.2,
        root: None,
        tracks,
        settings: Vec::new(),
        events: Vec::new(),
    })
}

/// Builds a 3D orthonormal rest-pose alignment rotation taking KOTOR bone axis
/// `k_dir` + forward reference plane `ref_fwd` onto source bone axis `s_dir` +
/// `ref_fwd`, preventing T-pose ↔ A-pose roll twist on elbows and knees.
fn align_limb_frame(k_dir: Vec3, s_dir: Vec3, ref_fwd: Vec3) -> Quat {
    let basis = |d: Vec3| -> Mat3 {
        let e1 = d.normalize();
        let mut e2 = e1.cross(ref_fwd);
        if e2.length_squared() < 1e-4 {
            e2 = e1.cross(Vec3::X);
        }
        e2 = e2.normalize();
        let e3 = e1.cross(e2).normalize();
        Mat3::from_cols(e1, e2, e3)
    };
    let bk = basis(k_dir);
    let bs = basis(s_dir);
    Quat::from_mat3(&(bs * bk.transpose())).normalize()
}

/// Extracts the axial twist component of rotation `q` about unit `axis`.
fn twist_about(q: Quat, axis: Vec3) -> Quat {
    let a = axis.normalize_or_zero();
    if a.length_squared() < 0.5 {
        return Quat::IDENTITY;
    }
    let proj = a * q.xyz().dot(a);
    let t = Quat::from_xyzw(proj.x, proj.y, proj.z, q.w);
    if t.length_squared() > 1e-8 {
        t.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// Detects whether a looping locomotion clip contains 2 full 2-step cycles
/// (4 steps, e.g. a 1.17 s jog) by half-period autocorrelation on the
/// mean-centered horizontal foot separation vector, returning 1 clean cycle
/// length (`length / 2`) when repeated.
pub fn detect_single_cycle_length(doc: &GltfDocument, clip: &GltfClip) -> f32 {
    let len = clip.length.max(0.0);
    if len < 0.70 {
        return len;
    }
    let slot_map = build_slot_map(doc);
    let (Some(&fl), Some(&fr)) = (slot_map.get(&Slot::FootL), slot_map.get(&Slot::FootR)) else {
        return len;
    };
    let src_rest_locals: Vec<(Vec3, Quat)> = doc
        .nodes
        .iter()
        .map(|n| (n.translation, n.rotation))
        .collect();
    let src_rest_raw = doc.globals(&src_rest_locals);
    let basis = detect_basis_to_kotor(&slot_map, &src_rest_raw);

    const N: usize = 64;
    let mut sep = Vec::with_capacity(N);
    let mut mean = Vec3::ZERO;
    for i in 0..N {
        let t = (i as f32 / N as f32) * len;
        let locals = doc.pose_at(clip, t);
        let g = doc.globals(&locals);
        let mut d = basis * (g[fl].0 - g[fr].0);
        d.z = 0.0;
        mean += d;
        sep.push(d);
    }
    mean /= N as f32;
    let mut energy = 0.0f32;
    let mut half_dot = 0.0f32;
    for i in 0..N {
        let a = sep[i] - mean;
        let b = sep[(i + N / 2) % N] - mean;
        energy += a.length_squared();
        half_dot += a.dot(b);
    }
    // Need significant foot oscillation (ignore stationary idles) AND strong
    // positive half-period repetition (r > 0.65 => 2 full cycles in the clip).
    if energy / N as f32 > 0.008 && (half_dot / energy) > 0.65 {
        len * 0.5
    } else {
        len
    }
}

/// Evaluates the source glTF skeleton's canonical `Slot` world positions and
/// rotations in KOTOR model space (`Z-up, +Y-fwd, +X-right`) at time `t`, for
/// ground-truth keyframe comparison probes.
pub fn evaluate_source_slots(
    doc: &GltfDocument,
    clip: &GltfClip,
    t: f32,
) -> BTreeMap<Slot, (Vec3, Quat)> {
    let slot_map = build_slot_map(doc);
    let rest_locals: Vec<(Vec3, Quat)> = doc
        .nodes
        .iter()
        .map(|n| (n.translation, n.rotation))
        .collect();
    let rest_raw = doc.globals(&rest_locals);
    let basis = detect_basis_to_kotor(&slot_map, &rest_raw);
    let anim_locals = doc.pose_at(clip, t);
    let anim_raw = doc.globals(&anim_locals);
    slot_map
        .into_iter()
        .map(|(slot, idx)| {
            let (p, q) = anim_raw[idx];
            (slot, (basis * p, (basis * q).normalize()))
        })
        .collect()
}

/// Physical stance-foot locomotion kinematics measured directly from a baked
/// KOTOR `AnimationIr` clip (`measure_clip_motion`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ClipMotion {
    /// Implied ground speed (m/s) at 1.0× clip playback (`|-mean(v_stance_foot)|`).
    pub authored_speed_mps: f32,
    /// Implied body travel direction in body frame (radians: `0` = F/+Y,
    /// `+PI/2` = L/-X, `-PI/2` = R/+X, `PI` = B/-Y).
    pub implied_dir_rad: f32,
    /// Implied ground distance (metres) covered per full clip cycle.
    pub stride_m: f32,
    /// Number of stance foot samples used to estimate `authored_speed_mps`.
    pub stance_samples: usize,
}

/// Measures a baked KOTOR locomotion clip's true physical ground speed and
/// travel direction from its stance-phase foot sweep (when either boot sits
/// within 2.5 cm of the floor). Used to prevent playing backwards/swapped clips
/// (moonwalking) or fast-forwarding slow walk clips at sprint speed.
pub fn measure_clip_motion(model: &ModelIr, clip: &AnimationIr) -> ClipMotion {
    let len = clip.length;
    if len <= 1e-3 {
        return ClipMotion::default();
    }
    let (Some(fl), Some(fr)) = (model.node_index("lfoot_g"), model.node_index("rfoot_g")) else {
        return ClipMotion::default();
    };
    let k_pelvis = model.node_index("pelvis_g");
    let bound = clip.bind(model);
    let scale = if model.animation_scale.abs() > 1e-4 {
        model.animation_scale
    } else {
        1.0
    };
    const N: usize = 64;
    let dt = len / N as f32;
    let mut fls = Vec::with_capacity(N + 1);
    let mut frs = Vec::with_capacity(N + 1);
    let mut min_z = f32::INFINITY;

    let resolve_pos = |at: f32| -> (Vec3, Vec3) {
        let locals: Vec<(Vec3, Quat)> = model
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let (p, q) = clip.local(bound[i], (n.translation, n.rotation), scale, at);
                (
                    Vec3::from_array(p),
                    Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize(),
                )
            })
            .collect();
        let node_pos = |start: usize| -> Vec3 {
            let mut chain = vec![start];
            let mut cur = start;
            while let Some(p) = model.nodes[cur].parent {
                chain.push(p);
                cur = p;
                if chain.len() > model.nodes.len() {
                    break;
                }
            }
            let mut pos = Vec3::ZERO;
            let mut rot = Quat::IDENTITY;
            for n in chain.into_iter().rev() {
                pos += rot * locals[n].0;
                rot = (rot * locals[n].1).normalize();
            }
            pos
        };
        let pel_xy = k_pelvis.map_or(Vec3::ZERO, |p| {
            let v = node_pos(p);
            Vec3::new(v.x, v.y, 0.0)
        });
        (node_pos(fl) - pel_xy, node_pos(fr) - pel_xy)
    };

    for i in 0..=N {
        let (l, r) = resolve_pos(i as f32 * dt);
        min_z = min_z.min(l.z).min(r.z);
        fls.push(l);
        frs.push(r);
    }

    let mut sum_vel = Vec3::ZERO;
    let mut count = 0usize;
    let thresh = min_z + 0.025;
    for arr in [&fls, &frs] {
        for i in 0..N {
            if arr[i].z <= thresh && arr[i + 1].z <= thresh {
                let dv = (arr[i + 1] - arr[i]) / dt;
                sum_vel += Vec3::new(dv.x, dv.y, 0.0);
                count += 1;
            }
        }
    }
    if count == 0 {
        return ClipMotion::default();
    }
    // Body moves opposite the planted stance foot's relative sweep.
    let implied_vel = -(sum_vel / count as f32);
    let speed = implied_vel.x.hypot(implied_vel.y);
    let dir = (-implied_vel.x).atan2(implied_vel.y);
    ClipMotion {
        authored_speed_mps: speed,
        implied_dir_rad: dir,
        stride_m: speed * len,
        stance_samples: count,
    }
}

/// Maps humanoid `Slot`s to node indices in `doc`, picking the highest spine bone
/// in multi-bone spine chains for `SpineUpper` so chest turns carry the full upper back.
fn build_slot_map(doc: &GltfDocument) -> BTreeMap<Slot, usize> {
    let mut map = BTreeMap::new();
    let mut spine_candidates = Vec::new();
    for (idx, node) in doc.nodes.iter().enumerate() {
        let Some(slot) = classify_bone(&node.name) else {
            continue;
        };
        if matches!(slot, Slot::SpineLower | Slot::SpineUpper) {
            spine_candidates.push((idx, slot));
        } else {
            map.entry(slot).or_insert(idx);
        }
    }
    if !spine_candidates.is_empty() {
        spine_candidates.sort_by_key(|&(idx, _)| gltf_depth(doc, idx));
        if spine_candidates.len() == 1 {
            let (idx, slot) = spine_candidates[0];
            map.insert(slot, idx);
        } else {
            map.insert(Slot::SpineLower, spine_candidates[0].0);
            map.insert(
                Slot::SpineUpper,
                spine_candidates[spine_candidates.len() - 1].0,
            );
        }
    }
    map
}

fn gltf_depth(doc: &GltfDocument, mut idx: usize) -> usize {
    let mut depth = 0;
    while let Some(p) = doc.nodes.get(idx).and_then(|n| n.parent) {
        depth += 1;
        idx = p;
        if depth > doc.nodes.len() {
            break;
        }
    }
    depth
}

fn node_depth(model: &ModelIr, mut idx: usize) -> usize {
    let mut depth = 0;
    while let Some(p) = model.nodes.get(idx).and_then(|n| n.parent) {
        depth += 1;
        idx = p;
        if depth > model.nodes.len() {
            break;
        }
    }
    depth
}

/// Detects whether a source rig is Y-up (standard glTF 2.0) or already Z-up.
fn detect_basis_to_kotor(slot_map: &BTreeMap<Slot, usize>, rest: &[(Vec3, Quat)]) -> Quat {
    let pelvis = slot_map.get(&Slot::Pelvis).map(|&i| rest[i].0);
    let top = slot_map
        .get(&Slot::Head)
        .or_else(|| slot_map.get(&Slot::Neck))
        .or_else(|| slot_map.get(&Slot::SpineUpper))
        .map(|&i| rest[i].0);
    if let (Some(p), Some(t)) = (pelvis, top) {
        let up = (t - p).normalize_or_zero();
        if up.z.abs() > up.y.abs() {
            // Already Z-up; check left-to-right axis to orient +X right / +Y forward.
            let lr = slot_map.get(&Slot::UpperArmR).and_then(|&r| {
                slot_map
                    .get(&Slot::UpperArmL)
                    .map(|&l| rest[r].0 - rest[l].0)
            });
            if let Some(right) = lr {
                if right.x < -0.1 {
                    return Quat::from_rotation_z(PI);
                }
            }
            return Quat::IDENTITY;
        }
    }
    gltf_to_kotor_quat()
}

fn kotor_rest_globals(model: &ModelIr) -> Vec<(Vec3, Quat)> {
    let mut out: Vec<Option<(Vec3, Quat)>> = vec![None; model.nodes.len()];
    fn resolve(
        idx: usize,
        model: &ModelIr,
        out: &mut [Option<(Vec3, Quat)>],
        depth: usize,
    ) -> (Vec3, Quat) {
        if let Some(cached) = out[idx] {
            return cached;
        }
        if depth > model.nodes.len() {
            return (Vec3::ZERO, Quat::IDENTITY);
        }
        let n = &model.nodes[idx];
        let lt = Vec3::from_array(n.translation);
        let [x, y, z, w] = n.rotation;
        let lr = Quat::from_xyzw(x, y, z, w).normalize();
        let res = match n.parent {
            Some(p) if p < model.nodes.len() => {
                let (pt, pr) = resolve(p, model, out, depth + 1);
                (pt + pr * lt, (pr * lr).normalize())
            }
            _ => (lt, lr),
        };
        out[idx] = Some(res);
        res
    }
    for i in 0..model.nodes.len() {
        resolve(i, model, &mut out, 0);
    }
    out.into_iter()
        .map(|v| v.unwrap_or((Vec3::ZERO, Quat::IDENTITY)))
        .collect()
}

fn resolve_kotor_parent_rot(
    model: &ModelIr,
    idx: usize,
    solved: &BTreeMap<usize, Quat>,
    rest: &[(Vec3, Quat)],
) -> Quat {
    let Some(parent) = model.nodes[idx].parent else {
        return Quat::IDENTITY;
    };
    if let Some(&rot) = solved.get(&parent) {
        return rot;
    }
    // Walk up through any unmapped intermediate KOTOR nodes (e.g. rootdummy).
    let mut chain = vec![parent];
    let mut cur = parent;
    while let Some(p) = model.nodes[cur].parent {
        if let Some(&rot) = solved.get(&p) {
            return chain.into_iter().rev().fold(rot, |acc, node| {
                let [x, y, z, w] = model.nodes[node].rotation;
                (acc * Quat::from_xyzw(x, y, z, w)).normalize()
            });
        }
        chain.push(p);
        cur = p;
    }
    rest[parent].1
}

/// Lowest common ancestor of `pelvis_g` and `torso_g` — the root node that
/// translates lower body and upper body together as one connected skeleton
/// (`rootdummy` on real KOTOR humanoids, matching `asset_ja::rig::root`).
pub(crate) fn travel_root(model: &ModelIr, k_pelvis: usize) -> usize {
    let Some(k_torso) = model.node_index("torso_g") else {
        return model.nodes[k_pelvis].parent.unwrap_or(k_pelvis);
    };
    let mut pel_anc = Vec::new();
    let mut cur = Some(k_pelvis);
    while let Some(i) = cur {
        pel_anc.push(i);
        cur = model.nodes[i].parent;
        if pel_anc.len() > model.nodes.len() {
            break;
        }
    }
    let mut t = Some(k_torso);
    let mut guard = 0;
    while let Some(i) = t {
        if pel_anc.contains(&i) {
            return i;
        }
        t = model.nodes[i].parent;
        guard += 1;
        if guard > model.nodes.len() {
            break;
        }
    }
    model.nodes[k_pelvis].parent.unwrap_or(k_pelvis)
}

/// Evaluates the posed KOTOR model-space `(pos, rot)` of node `idx` given
/// `solved` global rotations and `pelvis_disp` (model-space offset applied to
/// `k_pelvis`).
fn resolve_kotor_node_pose(
    model: &ModelIr,
    idx: usize,
    k_pelvis: usize,
    pelvis_disp: Vec3,
    solved: &BTreeMap<usize, Quat>,
) -> (Vec3, Quat) {
    let mut chain = vec![idx];
    let mut cur = idx;
    while let Some(p) = model.nodes[cur].parent {
        chain.push(p);
        cur = p;
        if chain.len() > model.nodes.len() {
            break;
        }
    }
    let mut pos = Vec3::ZERO;
    let mut rot = Quat::IDENTITY;
    for node in chain.into_iter().rev() {
        let lt = Vec3::from_array(model.nodes[node].translation);
        pos += rot * lt;
        if node == k_pelvis {
            pos += pelvis_disp;
        }
        rot = if let Some(&g) = solved.get(&node) {
            g
        } else {
            let [x, y, z, w] = model.nodes[node].rotation;
            (rot * Quat::from_xyzw(x, y, z, w).normalize()).normalize()
        };
    }
    (pos, rot)
}

/// Computes the lowest point (in KOTOR model-space Z, where `0.0` is the floor
/// plane) across the target model's left and right boots, accounting for ankle
/// height plus pitched toe/heel drop.
fn min_kotor_sole_z(
    model: &ModelIr,
    k_pelvis: usize,
    pelvis_disp: Vec3,
    solved: &BTreeMap<usize, Quat>,
    rest: &[(Vec3, Quat)],
    foot_l: Option<usize>,
    foot_r: Option<usize>,
) -> f32 {
    let mut lowest = f32::INFINITY;
    for f_idx in [foot_l, foot_r].into_iter().flatten() {
        let rest_ankle_z = rest[f_idx].0.z.max(0.0);
        let rest_rot = rest[f_idx].1;
        let (posed_pos, posed_rot) =
            resolve_kotor_node_pose(model, f_idx, k_pelvis, pelvis_disp, solved);
        let delta_rot = (posed_rot * rest_rot.inverse()).normalize();
        // Check ankle projection, toe tip (+17 cm forward along +Y), and heel (-7 cm).
        let ankle_sole = posed_pos.z - rest_ankle_z;
        let toe_z = posed_pos.z + (delta_rot * Vec3::new(0.0, 0.17, -rest_ankle_z)).z;
        let heel_z = posed_pos.z + (delta_rot * Vec3::new(0.0, -0.07, -rest_ankle_z)).z;
        lowest = lowest.min(ankle_sole).min(toe_z).min(heel_z);
    }
    if lowest.is_finite() { lowest } else { 0.0 }
}

// ---------------------------------------------------------------------------
// glTF 2.0 binary/JSON decoding
// ---------------------------------------------------------------------------

fn parse_glb(bytes: &[u8]) -> Result<(Value, Option<&[u8]>), String> {
    if bytes.len() < 20 {
        return Err("GLB too short".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != 2 {
        return Err(format!("unsupported GLB version {version} (expected 2)"));
    }
    let total_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let end = total_len.min(bytes.len());
    let mut offset = 12usize;
    let mut json: Option<Value> = None;
    let mut bin: Option<&[u8]> = None;

    while offset + 8 <= end {
        let chunk_len = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let chunk_type = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap());
        offset += 8;
        if offset + chunk_len > end {
            return Err("GLB chunk extends past file end".into());
        }
        let data = &bytes[offset..offset + chunk_len];
        offset += chunk_len;
        match chunk_type {
            GLB_CHUNK_JSON => {
                json = Some(
                    serde_json::from_slice(data)
                        .map_err(|e| format!("GLB JSON chunk error: {e}"))?,
                );
            }
            GLB_CHUNK_BIN => {
                bin = Some(data);
            }
            _ => {}
        }
    }
    let json = json.ok_or_else(|| "GLB missing JSON chunk".to_string())?;
    Ok((json, bin))
}

fn load_buffers(
    json: &Value,
    bin_chunk: Option<&[u8]>,
    base_dir: Option<&Path>,
) -> Result<Vec<Vec<u8>>, String> {
    let Some(arr) = json.get("buffers").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(arr.len());
    for (idx, buf) in arr.iter().enumerate() {
        if let Some(uri) = buf.get("uri").and_then(Value::as_str) {
            if let Some(b64) = uri.split_once(";base64,").map(|(_, b)| b) {
                out.push(decode_base64(b64)?);
            } else if let Some(dir) = base_dir {
                let p = dir.join(uri);
                let data = std::fs::read(&p)
                    .map_err(|e| format!("{}: failed to read buffer: {e}", p.display()))?;
                out.push(data);
            } else {
                return Err(format!(
                    "glTF buffer {idx} has external URI '{uri}' without base dir"
                ));
            }
        } else if idx == 0
            && let Some(bin) = bin_chunk
        {
            out.push(bin.to_vec());
        } else {
            return Err(format!("glTF buffer {idx} has no URI and no BIN chunk"));
        }
    }
    Ok(out)
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err("invalid base64 character in glTF buffer URI".into()),
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1u32 << bits) - 1;
        }
    }
    Ok(out)
}

fn parse_nodes(json: &Value) -> Result<Vec<GltfNode>, String> {
    let Some(arr) = json.get("nodes").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut nodes: Vec<GltfNode> = arr
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let name = n
                .get("name")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| format!("node_{i}"));
            let (translation, rotation, scale) = if let Some(m) = n
                .get("matrix")
                .and_then(Value::as_array)
                .filter(|a| a.len() == 16)
            {
                let mut cols = [0.0f32; 16];
                for (dst, v) in cols.iter_mut().zip(m) {
                    *dst = v.as_f64().unwrap_or(0.0) as f32;
                }
                let mat = Mat4::from_cols_array(&cols);
                let (s, r, t) = mat.to_scale_rotation_translation();
                (t, r.normalize(), s)
            } else {
                let t = read_vec3_json(n.get("translation"), Vec3::ZERO);
                let r = read_quat_json(n.get("rotation"), Quat::IDENTITY);
                let s = read_vec3_json(n.get("scale"), Vec3::ONE);
                (t, r, s)
            };
            GltfNode {
                name,
                parent: None,
                translation,
                rotation,
                scale,
            }
        })
        .collect();

    for (p_idx, n) in arr.iter().enumerate() {
        if let Some(children) = n.get("children").and_then(Value::as_array) {
            for c in children {
                if let Some(c_idx) = c.as_u64().map(|v| v as usize)
                    && c_idx < nodes.len()
                {
                    nodes[c_idx].parent = Some(p_idx);
                }
            }
        }
    }
    Ok(nodes)
}

fn read_vec3_json(v: Option<&Value>, default: Vec3) -> Vec3 {
    let Some(arr) = v.and_then(Value::as_array).filter(|a| a.len() == 3) else {
        return default;
    };
    Vec3::new(
        arr[0].as_f64().unwrap_or(default.x as f64) as f32,
        arr[1].as_f64().unwrap_or(default.y as f64) as f32,
        arr[2].as_f64().unwrap_or(default.z as f64) as f32,
    )
}

fn read_quat_json(v: Option<&Value>, default: Quat) -> Quat {
    let Some(arr) = v.and_then(Value::as_array).filter(|a| a.len() == 4) else {
        return default;
    };
    Quat::from_xyzw(
        arr[0].as_f64().unwrap_or(0.0) as f32,
        arr[1].as_f64().unwrap_or(0.0) as f32,
        arr[2].as_f64().unwrap_or(0.0) as f32,
        arr[3].as_f64().unwrap_or(1.0) as f32,
    )
    .normalize()
}

fn parse_animations(
    json: &Value,
    buffers: &[Vec<u8>],
    node_count: usize,
) -> Result<Vec<GltfClip>, String> {
    let Some(anims) = json.get("animations").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut clips = Vec::with_capacity(anims.len());
    for (idx, anim) in anims.iter().enumerate() {
        let name = anim
            .get("name")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| format!("anim_{idx}"));
        let samplers = anim
            .get("samplers")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("animation '{name}' missing samplers"))?;
        let channels = anim
            .get("channels")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("animation '{name}' missing channels"))?;

        let mut tracks = Vec::new();
        let mut max_time = 0.0f32;

        for ch in channels {
            let Some(target) = ch.get("target") else {
                continue;
            };
            let Some(node) = target
                .get("node")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
            else {
                continue;
            };
            if node >= node_count {
                continue;
            }
            let path = target.get("path").and_then(Value::as_str).unwrap_or("");
            if path != "translation" && path != "rotation" {
                continue;
            }
            let Some(s_idx) = ch
                .get("sampler")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
            else {
                continue;
            };
            let Some(sampler) = samplers.get(s_idx) else {
                continue;
            };
            let interp = match sampler.get("interpolation").and_then(Value::as_str) {
                Some("STEP") => Interp::Step,
                Some("CUBICSPLINE") => Interp::CubicSpline,
                _ => Interp::Linear,
            };
            let Some(in_acc) = sampler
                .get("input")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
            else {
                continue;
            };
            let Some(out_acc) = sampler
                .get("output")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
            else {
                continue;
            };
            let times = read_accessor_scalars(json, buffers, in_acc)?;
            if let Some(&last) = times.last() {
                max_time = max_time.max(last);
            }
            let values = if path == "translation" {
                let raw = read_accessor_vec3(json, buffers, out_acc)?;
                let vals = unwrap_cubic_vec3(raw, interp, times.len());
                TrackValues::Translation(vals)
            } else {
                let raw = read_accessor_vec4(json, buffers, out_acc)?;
                let vals = unwrap_cubic_quat(raw, interp, times.len());
                TrackValues::Rotation(vals)
            };
            tracks.push(GltfTrack {
                node,
                times,
                interp,
                values,
            });
        }

        clips.push(GltfClip {
            name,
            length: max_time,
            tracks,
        });
    }
    Ok(clips)
}

fn unwrap_cubic_vec3(raw: Vec<Vec3>, interp: Interp, keys: usize) -> Vec<Vec3> {
    if interp == Interp::CubicSpline && raw.len() >= keys * 3 {
        (0..keys).map(|i| raw[i * 3 + 1]).collect()
    } else {
        raw
    }
}

fn unwrap_cubic_quat(raw: Vec<[f32; 4]>, interp: Interp, keys: usize) -> Vec<Quat> {
    let to_q = |a: [f32; 4]| Quat::from_xyzw(a[0], a[1], a[2], a[3]).normalize();
    if interp == Interp::CubicSpline && raw.len() >= keys * 3 {
        (0..keys).map(|i| to_q(raw[i * 3 + 1])).collect()
    } else {
        raw.into_iter().map(to_q).collect()
    }
}

struct AccessorLayout<'a> {
    data: &'a [u8],
    count: usize,
    stride: usize,
    component_type: u32,
    normalized: bool,
}

fn accessor_layout<'a>(
    json: &Value,
    buffers: &'a [Vec<u8>],
    acc_idx: usize,
    expected_comps: usize,
) -> Result<AccessorLayout<'a>, String> {
    let acc = json
        .get("accessors")
        .and_then(Value::as_array)
        .and_then(|a| a.get(acc_idx))
        .ok_or_else(|| format!("glTF accessor {acc_idx} out of range"))?;
    let bv_idx =
        acc.get("bufferView")
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("glTF accessor {acc_idx} missing bufferView"))? as usize;
    let bv = json
        .get("bufferViews")
        .and_then(Value::as_array)
        .and_then(|a| a.get(bv_idx))
        .ok_or_else(|| format!("glTF bufferView {bv_idx} out of range"))?;
    let buf_idx = bv.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize;
    let buf = buffers
        .get(buf_idx)
        .ok_or_else(|| format!("glTF buffer {buf_idx} out of range"))?;
    let bv_offset = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let acc_offset = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
    let component_type = acc
        .get("componentType")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let normalized = acc
        .get("normalized")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let comp_size = component_byte_size(component_type)?;
    let elem_size = comp_size * expected_comps;
    let stride = bv
        .get("byteStride")
        .and_then(Value::as_u64)
        .map(|s| s as usize)
        .unwrap_or(elem_size)
        .max(elem_size);
    let start = bv_offset + acc_offset;
    let needed = if count == 0 {
        0
    } else {
        (count - 1) * stride + elem_size
    };
    if start + needed > buf.len() {
        return Err(format!("glTF accessor {acc_idx} overflows buffer"));
    }
    Ok(AccessorLayout {
        data: &buf[start..],
        count,
        stride,
        component_type,
        normalized,
    })
}

fn component_byte_size(ct: u32) -> Result<usize, String> {
    match ct {
        5120 | 5121 => Ok(1),
        5122 | 5123 => Ok(2),
        5126 => Ok(4),
        _ => Err(format!("unsupported glTF componentType {ct}")),
    }
}

fn read_component(slice: &[u8], ct: u32, normalized: bool) -> f32 {
    match ct {
        5126 => f32::from_le_bytes(slice[0..4].try_into().unwrap()),
        5120 => {
            let v = slice[0] as i8 as f32;
            if normalized { (v / 127.0).max(-1.0) } else { v }
        }
        5121 => {
            let v = slice[0] as f32;
            if normalized { v / 255.0 } else { v }
        }
        5122 => {
            let v = i16::from_le_bytes(slice[0..2].try_into().unwrap()) as f32;
            if normalized {
                (v / 32767.0).max(-1.0)
            } else {
                v
            }
        }
        5123 => {
            let v = u16::from_le_bytes(slice[0..2].try_into().unwrap()) as f32;
            if normalized { v / 65535.0 } else { v }
        }
        _ => 0.0,
    }
}

fn read_accessor_scalars(
    json: &Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
) -> Result<Vec<f32>, String> {
    let l = accessor_layout(json, buffers, acc_idx, 1)?;
    Ok((0..l.count)
        .map(|i| read_component(&l.data[i * l.stride..], l.component_type, l.normalized))
        .collect())
}

fn read_accessor_vec3(
    json: &Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
) -> Result<Vec<Vec3>, String> {
    let l = accessor_layout(json, buffers, acc_idx, 3)?;
    let cs = component_byte_size(l.component_type)?;
    Ok((0..l.count)
        .map(|i| {
            let base = i * l.stride;
            Vec3::new(
                read_component(&l.data[base..], l.component_type, l.normalized),
                read_component(&l.data[base + cs..], l.component_type, l.normalized),
                read_component(&l.data[base + 2 * cs..], l.component_type, l.normalized),
            )
        })
        .collect())
}

fn read_accessor_vec4(
    json: &Value,
    buffers: &[Vec<u8>],
    acc_idx: usize,
) -> Result<Vec<[f32; 4]>, String> {
    let l = accessor_layout(json, buffers, acc_idx, 4)?;
    let cs = component_byte_size(l.component_type)?;
    Ok((0..l.count)
        .map(|i| {
            let base = i * l.stride;
            [
                read_component(&l.data[base..], l.component_type, l.normalized),
                read_component(&l.data[base + cs..], l.component_type, l.normalized),
                read_component(&l.data[base + 2 * cs..], l.component_type, l.normalized),
                read_component(&l.data[base + 3 * cs..], l.component_type, l.normalized),
            ]
        })
        .collect())
}

fn sample_vec3(times: &[f32], vals: &[Vec3], interp: Interp, t: f32) -> Option<Vec3> {
    if vals.is_empty() {
        return None;
    }
    if times.len() == 1 || t <= times[0] {
        return Some(vals[0]);
    }
    let last = times.len().min(vals.len()) - 1;
    if t >= times[last] {
        return Some(vals[last]);
    }
    let hi = times.partition_point(|&k| k <= t).clamp(1, last);
    let lo = hi - 1;
    if interp == Interp::Step {
        return Some(vals[lo]);
    }
    let span = (times[hi] - times[lo]).max(1e-6);
    let frac = ((t - times[lo]) / span).clamp(0.0, 1.0);
    Some(vals[lo].lerp(vals[hi], frac))
}

fn sample_quat(times: &[f32], vals: &[Quat], interp: Interp, t: f32) -> Option<Quat> {
    if vals.is_empty() {
        return None;
    }
    if times.len() == 1 || t <= times[0] {
        return Some(vals[0]);
    }
    let last = times.len().min(vals.len()) - 1;
    if t >= times[last] {
        return Some(vals[last]);
    }
    let hi = times.partition_point(|&k| k <= t).clamp(1, last);
    let lo = hi - 1;
    if interp == Interp::Step {
        return Some(vals[lo]);
    }
    let span = (times[hi] - times[lo]).max(1e-6);
    let frac = ((t - times[lo]) / span).clamp(0.0, 1.0);
    Some(vals[lo].slerp(vals[hi], frac).normalize())
}

// ---------------------------------------------------------------------------
// Clean-room GLB writer + procedural 8-way humanoid locomotion pack builder
// ---------------------------------------------------------------------------

/// Serializes a `GltfDocument` (skeleton + animations) into a spec-compliant
/// glTF 2.0 binary (`.glb`) blob openable in Blender or loaded via `from_bytes`.
pub fn write_glb(doc: &GltfDocument) -> Vec<u8> {
    let mut bin = Vec::new();
    let mut buffer_views = Vec::new();
    let mut accessors = Vec::new();

    let push_f32s = |bin: &mut Vec<u8>,
                     views: &mut Vec<Value>,
                     accs: &mut Vec<Value>,
                     floats: &[f32],
                     ty: &str,
                     count: usize,
                     minmax: Option<(f32, f32)>|
     -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let byte_offset = bin.len();
        for &f in floats {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        let byte_length = bin.len() - byte_offset;
        let bv_idx = views.len();
        views.push(serde_json::json!({
            "buffer": 0,
            "byteOffset": byte_offset,
            "byteLength": byte_length,
        }));
        let acc_idx = accs.len();
        let mut acc = serde_json::json!({
            "bufferView": bv_idx,
            "componentType": 5126,
            "count": count,
            "type": ty,
        });
        if let Some((mn, mx)) = minmax {
            acc["min"] = serde_json::json!([mn]);
            acc["max"] = serde_json::json!([mx]);
        }
        accs.push(acc);
        acc_idx
    };

    let mut children_by_parent: Vec<Vec<usize>> = vec![Vec::new(); doc.nodes.len()];
    let mut roots = Vec::new();
    for (i, n) in doc.nodes.iter().enumerate() {
        match n.parent {
            Some(p) if p < doc.nodes.len() => children_by_parent[p].push(i),
            _ => roots.push(i),
        }
    }

    let nodes_json: Vec<Value> = doc
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let mut obj = serde_json::json!({
                "name": n.name,
                "translation": [n.translation.x, n.translation.y, n.translation.z],
                "rotation": [n.rotation.x, n.rotation.y, n.rotation.z, n.rotation.w],
            });
            if !children_by_parent[i].is_empty() {
                obj["children"] = serde_json::json!(children_by_parent[i]);
            }
            obj
        })
        .collect();

    let mut animations_json = Vec::with_capacity(doc.clips.len());
    for clip in &doc.clips {
        let mut samplers = Vec::new();
        let mut channels = Vec::new();
        for track in &clip.tracks {
            if track.times.is_empty() {
                continue;
            }
            let mn = track.times.iter().copied().fold(f32::INFINITY, f32::min);
            let mx = track
                .times
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            let in_acc = push_f32s(
                &mut bin,
                &mut buffer_views,
                &mut accessors,
                &track.times,
                "SCALAR",
                track.times.len(),
                Some((mn, mx)),
            );
            let (path, out_acc) = match &track.values {
                TrackValues::Translation(vs) => {
                    let mut raw = Vec::with_capacity(vs.len() * 3);
                    for v in vs {
                        raw.extend_from_slice(&[v.x, v.y, v.z]);
                    }
                    let acc = push_f32s(
                        &mut bin,
                        &mut buffer_views,
                        &mut accessors,
                        &raw,
                        "VEC3",
                        vs.len(),
                        None,
                    );
                    ("translation", acc)
                }
                TrackValues::Rotation(qs) => {
                    let mut raw = Vec::with_capacity(qs.len() * 4);
                    for q in qs {
                        raw.extend_from_slice(&[q.x, q.y, q.z, q.w]);
                    }
                    let acc = push_f32s(
                        &mut bin,
                        &mut buffer_views,
                        &mut accessors,
                        &raw,
                        "VEC4",
                        qs.len(),
                        None,
                    );
                    ("rotation", acc)
                }
            };
            let s_idx = samplers.len();
            samplers.push(serde_json::json!({
                "input": in_acc,
                "interpolation": "LINEAR",
                "output": out_acc,
            }));
            channels.push(serde_json::json!({
                "sampler": s_idx,
                "target": {
                    "node": track.node,
                    "path": path,
                },
            }));
        }
        animations_json.push(serde_json::json!({
            "name": clip.name,
            "samplers": samplers,
            "channels": channels,
        }));
    }

    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let root_json = serde_json::json!({
        "asset": { "version": "2.0", "generator": "kjk clean-room humanoid rig" },
        "scene": 0,
        "scenes": [{ "nodes": roots }],
        "nodes": nodes_json,
        "animations": animations_json,
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": buffer_views,
        "accessors": accessors,
    });
    let mut json_bytes = serde_json::to_vec(&root_json).unwrap_or_default();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&GLB_CHUNK_JSON.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&GLB_CHUNK_BIN.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

/// Builds a clean-room procedural 19-bone standard glTF 2.0 (Y-up, +Z-forward)
/// humanoid locomotion pack containing `idle`, 8-way `run_*` (`f`, `fl`, `l`,
/// `bl`, `b`, `br`, `r`, `fr`), 8-way `walk_*`, `start_f`, and `stop_f`.
///
/// Authored purely from clean-room gait biomechanics so the glTF importer,
/// retargeter, and 8-way directional blender can be verified end-to-end without
/// any third-party assets.
pub fn clean_room_loco_pack() -> GltfDocument {
    // Standard glTF 2.0 Y-up, +Z-forward, +X-left T/A-pose humanoid skeleton.
    let node = |name: &str, parent: Option<usize>, t: [f32; 3]| GltfNode {
        name: name.to_string(),
        parent,
        translation: Vec3::from_array(t),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let nodes = vec![
        node("pelvis", None, [0.0, 0.96, 0.0]),            // 0
        node("spine_01", Some(0), [0.0, 0.14, 0.0]),       // 1
        node("spine_02", Some(1), [0.0, 0.16, 0.0]),       // 2
        node("spine_03", Some(2), [0.0, 0.16, 0.0]),       // 3
        node("neck_01", Some(3), [0.0, 0.14, 0.0]),        // 4
        node("head", Some(4), [0.0, 0.10, 0.0]),           // 5
        node("clavicle_l", Some(3), [0.06, 0.10, 0.0]),    // 6
        node("upperarm_l", Some(6), [0.12, -0.02, 0.0]),   // 7
        node("lowerarm_l", Some(7), [0.22, -0.18, 0.0]),   // 8
        node("hand_l", Some(8), [0.18, -0.16, 0.0]),       // 9
        node("clavicle_r", Some(3), [-0.06, 0.10, 0.0]),   // 10
        node("upperarm_r", Some(10), [-0.12, -0.02, 0.0]), // 11
        node("lowerarm_r", Some(11), [-0.22, -0.18, 0.0]), // 12
        node("hand_r", Some(12), [-0.18, -0.16, 0.0]),     // 13
        node("thigh_l", Some(0), [0.10, -0.04, 0.0]),      // 14
        node("calf_l", Some(14), [0.0, -0.43, 0.0]),       // 15
        node("foot_l", Some(15), [0.0, -0.41, 0.0]),       // 16
        node("thigh_r", Some(0), [-0.10, -0.04, 0.0]),     // 17
        node("calf_r", Some(17), [0.0, -0.43, 0.0]),       // 18
        node("foot_r", Some(18), [0.0, -0.41, 0.0]),       // 19
    ];

    let mut clips = Vec::new();
    clips.push(synth_idle("idle"));

    let dirs: [(&str, f32); 8] = [
        ("f", 0.0),
        ("fl", 45.0),
        ("l", 90.0),
        ("bl", 135.0),
        ("b", 180.0),
        ("br", -135.0),
        ("r", -90.0),
        ("fr", -45.0),
    ];
    for (tag, deg) in dirs {
        clips.push(synth_loco(&format!("run_{tag}"), deg.to_radians(), true));
        clips.push(synth_loco(&format!("walk_{tag}"), deg.to_radians(), false));
    }
    clips.push(synth_start_stop("start_f", true));
    clips.push(synth_start_stop("stop_f", false));

    GltfDocument { nodes, clips }
}

/// Computes the pelvis Y height in our clean-room glTF skeleton (`+Y` up,
/// `+Z` forward, rest ankle at `y = 0.08`) that smoothly grounds the supporting
/// boot at `clearance_m` above the floor (`y = 0.0`) using a 3 cm soft-min
/// across both feet so weight transfer glides without vertical cusps.
#[allow(clippy::too_many_arguments)]
fn grounded_pelvis_y(
    pelvis_r: Quat,
    thigh_l: Quat,
    calf_l: Quat,
    foot_l: Quat,
    thigh_r: Quat,
    calf_r: Quat,
    foot_r: Quat,
    clearance_m: f32,
) -> f32 {
    const REST_SOLE_BELOW_ANKLE: f32 = 0.08;
    const SOFT_K: f32 = 0.03;
    let leg_min_y = |hip_off: Vec3, thigh_q: Quat, calf_q: Quat, foot_q: Quat| -> f32 {
        let r_thigh = (pelvis_r * thigh_q).normalize();
        let r_calf = (r_thigh * calf_q).normalize();
        let r_foot = (r_calf * foot_q).normalize();
        let ankle = pelvis_r * hip_off
            + r_thigh * Vec3::new(0.0, -0.43, 0.0)
            + r_calf * Vec3::new(0.0, -0.41, 0.0);
        let ankle_sole = ankle.y - REST_SOLE_BELOW_ANKLE;
        let toe = ankle.y + (r_foot * Vec3::new(0.0, -REST_SOLE_BELOW_ANKLE, 0.17)).y;
        let heel = ankle.y + (r_foot * Vec3::new(0.0, -REST_SOLE_BELOW_ANKLE, -0.07)).y;
        ankle_sole.min(toe).min(heel)
    };
    let yl = leg_min_y(Vec3::new(0.10, -0.04, 0.0), thigh_l, calf_l, foot_l);
    let yr = leg_min_y(Vec3::new(-0.10, -0.04, 0.0), thigh_r, calf_r, foot_r);
    let m = yl.min(yr);
    let smooth_min = m - SOFT_K * ((-(yl - m) / SOFT_K).exp() + (-(yr - m) / SOFT_K).exp()).ln();
    let target_rel = (smooth_min * 0.65 + m * 0.35).min(m);
    (-target_rel + clearance_m).clamp(0.76, 1.04)
}

/// Computes an athletic upper-arm + forearm local rotation pair for our clean-room
/// A-pose glTF skeleton (`+Y` up, `+Z` forward, `+X` left).
///
/// In rest pose, `upperarm_l -> lowerarm_l` lies along `(+0.22, -0.18, 0)` (~50.7°
/// from `-Y`). Dropping the arm first into an athletic stance (`abduct_rad` out from
/// `-Y`), then applying sagittal `swing_rad` (`-X` swings forward toward `+Z`), and
/// bending the elbow around the exact perpendicular hinge axis in the A-pose plane
/// keeps the forearm moving purely in the sagittal plane with zero inward groin clip.
fn arm_pose(
    left_side: bool,
    abduct_rad: f32,
    swing_rad: f32,
    elbow_rad: f32,
    carry_in_rad: f32,
) -> (Quat, Quat) {
    // Angle of rest A-pose bone `(0.22, -0.18, 0)` away from `-Y`.
    const REST_FROM_DOWN: f32 = 0.885_066_8;
    let sign = if left_side { 1.0 } else { -1.0 };
    let drop = Quat::from_rotation_z(-sign * (REST_FROM_DOWN - abduct_rad));
    // Slight inward carry as the hand pumps forward across the chest line.
    let carry = Quat::from_rotation_y(-sign * carry_in_rad);
    let upper = (Quat::from_rotation_x(swing_rad) * carry * drop).normalize();

    // Hinge axis perpendicular to rest arm bone `(±0.774, -0.633, 0)` in XY plane:
    // rotating by `-sign * elbow_rad` around `(sign * 0.633, 0.774, 0)` swings the
    // forearm purely toward `+Z` (forward/upward once dropped).
    let hinge = Vec3::new(sign * 0.633_237_8, 0.773_957_3, 0.0);
    let lower = Quat::from_axis_angle(hinge, -sign * elbow_rad).normalize();
    (upper, lower)
}

/// Synthesizes a subtle athletic breathing idle in glTF Y-up / +Z-forward space.
fn synth_idle(name: &str) -> GltfClip {
    let length = 2.4f32;
    let frames = 25usize;
    let times: Vec<f32> = (0..frames)
        .map(|i| i as f32 / (frames - 1) as f32 * length)
        .collect();
    let mut pelvis_t = Vec::with_capacity(frames);
    let mut spine1_r = Vec::with_capacity(frames);
    let mut spine3_r = Vec::with_capacity(frames);
    let mut arm_l_r = Vec::with_capacity(frames);
    let mut arm_r_r = Vec::with_capacity(frames);
    let mut fore_l_r = Vec::with_capacity(frames);
    let mut fore_r_r = Vec::with_capacity(frames);
    let mut thigh_l_r = Vec::with_capacity(frames);
    let mut thigh_r_r = Vec::with_capacity(frames);
    let mut calf_l_r = Vec::with_capacity(frames);
    let mut calf_r_r = Vec::with_capacity(frames);

    for &t in &times {
        let ph = (t / length) * TAU;
        let breath = ph.sin();
        spine1_r.push(Quat::from_rotation_x(0.04 + breath * 0.014));
        spine3_r.push(Quat::from_rotation_x(0.03 - breath * 0.018));
        // Relaxed athletic ready arms hanging cleanly off the ribs.
        let (al, fl) = arm_pose(true, 0.22, -0.06 + breath * 0.02, 0.34, 0.04);
        let (ar, fr) = arm_pose(false, 0.22, -0.06 + breath * 0.02, 0.34, 0.04);
        arm_l_r.push(al);
        arm_r_r.push(ar);
        fore_l_r.push(fl);
        fore_r_r.push(fr);
        // Slightly athletic stance (soft knees, natural hip width).
        let tl = (Quat::from_rotation_x(-0.08) * Quat::from_rotation_z(0.06)).normalize();
        let tr = (Quat::from_rotation_x(-0.08) * Quat::from_rotation_z(-0.06)).normalize();
        let cl = Quat::from_rotation_x(0.16);
        let cr = Quat::from_rotation_x(0.16);
        let pel_y = grounded_pelvis_y(
            Quat::IDENTITY,
            tl,
            cl,
            Quat::IDENTITY,
            tr,
            cr,
            Quat::IDENTITY,
            0.0,
        );
        pelvis_t.push(Vec3::new(0.0, pel_y, 0.0));
        thigh_l_r.push(tl);
        thigh_r_r.push(tr);
        calf_l_r.push(cl);
        calf_r_r.push(cr);
    }

    GltfClip {
        name: name.to_string(),
        length,
        tracks: vec![
            t_track(0, &times, pelvis_t),
            r_track(1, &times, spine1_r),
            r_track(3, &times, spine3_r),
            r_track(7, &times, arm_l_r),
            r_track(11, &times, arm_r_r),
            r_track(8, &times, fore_l_r),
            r_track(12, &times, fore_r_r),
            r_track(14, &times, thigh_l_r),
            r_track(17, &times, thigh_r_r),
            r_track(15, &times, calf_l_r),
            r_track(18, &times, calf_r_r),
        ],
    }
}

/// Builds an orthonormal world rotation in glTF space (`+X` left, `+Y` up,
/// `+Z` forward) whose `-Y` axis points along `bone_dir` and whose `+Z` axis
/// lies in the plane of `fwd_hint` (pure 1-DOF knee hinge, zero twist).
fn bone_frame_neg_y(bone_dir: Vec3, fwd_hint: Vec3) -> Quat {
    let y = (-bone_dir).normalize_or(Vec3::Y);
    let mut x = y.cross(fwd_hint);
    if x.length_squared() < 1e-6 {
        x = y.cross(Vec3::Z);
    }
    x = x.normalize_or(Vec3::X);
    let z = x.cross(y).normalize_or(Vec3::Z);
    Quat::from_mat3(&glam::Mat3::from_cols(x, y, z)).normalize()
}

/// Analytical two-bone leg IK in glTF Y-up / `+Z`-forward / `+X`-left space.
/// Returns pelvis-local `(thigh_rot, calf_rot, foot_rot)` placing the ankle
/// exactly on `ankle_target` with knee bending cleanly toward `knee_hint` and
/// the boot oriented to `(foot_yaw, foot_pitch)` in world space.
#[allow(clippy::too_many_arguments)]
fn solve_gltf_leg(
    pel_pos: Vec3,
    pel_rot: Quat,
    hip_local: Vec3,
    ankle_target: Vec3,
    knee_hint: Vec3,
    foot_yaw: f32,
    foot_pitch: f32,
) -> (Quat, Quat, Quat) {
    const UPPER_LEN: f32 = 0.43;
    const LOWER_LEN: f32 = 0.41;
    const MAX_REACH: f32 = (UPPER_LEN + LOWER_LEN) * 0.992;

    let hip = pel_pos + pel_rot * hip_local;
    let d = ankle_target - hip;
    let dist = d.length().clamp(0.14, MAX_REACH);
    let d_hat = d.normalize_or(Vec3::NEG_Y);

    let cos_a = ((UPPER_LEN * UPPER_LEN + dist * dist - LOWER_LEN * LOWER_LEN)
        / (2.0 * UPPER_LEN * dist))
        .clamp(-1.0, 1.0);
    let alpha = cos_a.acos();

    let mut bend = knee_hint - d_hat * knee_hint.dot(d_hat);
    if bend.length_squared() < 1e-6 {
        bend = Vec3::Z - d_hat * d_hat.z;
    }
    let bend_dir = bend.normalize_or(Vec3::Z);

    let thigh_dir = (d_hat * alpha.cos() + bend_dir * alpha.sin()).normalize_or(Vec3::NEG_Y);
    let knee_pos = hip + thigh_dir * UPPER_LEN;
    let clamped_ankle = hip + d_hat * dist;
    let shin_dir = (clamped_ankle - knee_pos).normalize_or(Vec3::NEG_Y);

    let thigh_world = bone_frame_neg_y(thigh_dir, bend_dir);
    let shin_world = bone_frame_neg_y(shin_dir, bend_dir);
    let foot_world =
        (Quat::from_rotation_y(foot_yaw) * Quat::from_rotation_x(foot_pitch)).normalize();

    let thigh_local = (pel_rot.inverse() * thigh_world).normalize();
    let calf_local = (thigh_world.inverse() * shin_world).normalize();
    let foot_local = (shin_world.inverse() * foot_world).normalize();
    (thigh_local, calf_local, foot_local)
}

/// Synthesizes a phase-locked UE5-GASP-inspired directional walk or run cycle
/// for `dir_rad` (`0` = Forward, `+PI/2` = Strafe Left, `-PI/2` = Strafe Right,
/// `PI` = Backpedal) in glTF 2.0 Y-up / `+Z`-forward / `+X`-left space.
///
/// Key biomechanical properties:
/// - Explicit 3D constant-velocity ground-stance foot trajectories solved with
///   analytical 2-bone leg IK (eliminates moonwalking and floor clipping).
/// - Sideways strafes use genuine crossover-behind ("grapevine") footwork with
///   hips nearly square to target (`±14°`), leading foot tracking in front
///   (`z = +9 cm`) and trailing foot stepping cleanly behind (`z = -20 cm`).
/// - Dedicated high-speed athletic running backpedal (`~3.5 m/s` @ `180°`).
/// - Natural non-gorilla sagittal arm carry and rock-steady head (`0°` yaw).
fn synth_loco(name: &str, dir_rad: f32, run: bool) -> GltfClip {
    let fwd = dir_rad.cos(); // +1 forward, -1 backward
    let left = dir_rad.sin(); // +1 strafe left (+X in glTF), -1 strafe right (-X in glTF)
    let fwd_pos = fwd.max(0.0);
    let back_pos = (-fwd).max(0.0);
    let lat_w = left.abs();
    // Partition-of-unity weights so 45°/135° diagonals interpolate smoothly
    // between cardinal parameters instead of summing to sqrt(2).
    let w_sum = (fwd_pos + back_pos + lat_w).max(1e-6);
    let wf = fwd_pos / w_sum;
    let wb = back_pos / w_sum;
    let wl = lat_w / w_sum;

    let length = if run {
        0.56 * wf + 0.48 * wl + 0.50 * wb
    } else {
        0.86
    };
    let frames = 29usize;
    let times: Vec<f32> = (0..frames)
        .map(|i| i as f32 / (frames - 1) as f32 * length)
        .collect();

    // Keep hips nearly square to aim/target during sideways strafe (±14° max)
    // so the motion reads unmistakably as sideways crossover strafing rather
    // than diagonal running.
    let hip_yaw = left * if run { 0.24 } else { 0.16 };

    // Athletic upright chest posture (gentle forward lean on forward run,
    // tall upright chest on backpedal & crossover strafe).
    let lean_fwd = if run {
        0.11 * wf + 0.04 * wl + 0.04 * wb
    } else {
        0.04 * wf + 0.02 * wl + 0.02 * wb
    };
    let lean_lat = -left * if run { 0.08 } else { 0.03 };

    // Tall, upright athletic pelvis height (never squatting/seated in a chair!)
    // while keeping full stride reach smoothly inside anatomical leg length.
    let base_pel_y = if run {
        0.865 * wf + 0.855 * wl + 0.865 * wb
    } else {
        0.905 * wf + 0.895 * wl + 0.905 * wb
    };
    let bob_amp = if run {
        0.024 * wf + 0.016 * wl + 0.018 * wb
    } else {
        0.014
    };

    let duty = if run {
        0.42 * wf + 0.38 * wl + 0.38 * wb
    } else {
        0.50
    };
    let half_stride = if run {
        0.48 * wf + 0.36 * wl + 0.38 * wb
    } else {
        0.26 * wf + 0.24 * wl + 0.25 * wb
    };
    let max_lift_m = if run {
        0.21 * wf + 0.14 * wl + 0.15 * wb
    } else {
        0.085
    };

    let mut pelvis_t = Vec::with_capacity(frames);
    let mut pelvis_r = Vec::with_capacity(frames);
    let mut spine1_r = Vec::with_capacity(frames);
    let mut spine3_r = Vec::with_capacity(frames);
    let mut neck_r = Vec::with_capacity(frames);
    let mut arm_l_r = Vec::with_capacity(frames);
    let mut arm_r_r = Vec::with_capacity(frames);
    let mut fore_l_r = Vec::with_capacity(frames);
    let mut fore_r_r = Vec::with_capacity(frames);
    let mut thigh_l_r = Vec::with_capacity(frames);
    let mut thigh_r_r = Vec::with_capacity(frames);
    let mut calf_l_r = Vec::with_capacity(frames);
    let mut calf_r_r = Vec::with_capacity(frames);
    let mut foot_l_r = Vec::with_capacity(frames);
    let mut foot_r_r = Vec::with_capacity(frames);

    for &t in &times {
        let u_cycle = (t / length).rem_euclid(1.0);
        let ph = u_cycle * TAU;
        let sway_x = ph.sin() * if run { 0.016 } else { 0.012 };
        let pel_y = base_pel_y - (2.0 * ph).cos() * bob_amp;
        let pel_pos = Vec3::new(sway_x, pel_y, 0.0);

        // Subtle, grounded pelvic counter-twist (calm, never excessive).
        let pel_twist = hip_yaw
            + ph.sin()
                * if run {
                    0.09 * (0.35 + 0.65 * fwd.abs())
                } else {
                    0.045
                };
        let pel_roll = -ph.cos() * if run { 0.022 } else { 0.012 };
        let pel_q =
            (Quat::from_rotation_y(pel_twist) * Quat::from_rotation_z(pel_roll)).normalize();
        pelvis_r.push(pel_q);

        // Calm upper-spine counter-rotation so the torso stays square to target,
        // and neck cancels the exact remaining yaw/pitch so the head stays
        // rock-steady facing straight ahead (0° side-to-side wobble).
        let spine_yaw_total = -hip_yaw * 0.85
            - ph.sin()
                * if run {
                    0.12 * (0.35 + 0.65 * fwd.abs())
                } else {
                    0.055
                };
        let s1 = (Quat::from_rotation_y(spine_yaw_total * 0.45)
            * Quat::from_rotation_x(lean_fwd * 0.5)
            * Quat::from_rotation_z(lean_lat * 0.5))
        .normalize();
        let s3 = (Quat::from_rotation_y(spine_yaw_total * 0.55)
            * Quat::from_rotation_x(lean_fwd * 0.5)
            * Quat::from_rotation_z(lean_lat * 0.5))
        .normalize();
        let chest_world = (pel_q * s1 * s3).normalize();
        // Neck counter-rotates cleanly back to world forward (`Quat::IDENTITY`).
        let nk = chest_world.inverse().normalize();
        spine1_r.push(s1);
        spine3_r.push(s3);
        neck_r.push(nk);

        // Compute explicit 3D ankle target and solve 2-bone leg IK for each foot.
        // `u = 0.0`: touchdown (foot reaches ahead along travel_dir);
        // `u = duty`: toe-off (foot finishes constant-velocity stance sweep).
        let foot_ik = |u_foot: f32, side_sign: f32| -> (Quat, Quat, Quat) {
            let u = u_foot.rem_euclid(1.0);
            let (prog, lift, pitch) = if u < duty {
                let s = u / duty;
                let p = 1.0 - 2.0 * s;
                let fp = if back_pos > 0.5 {
                    0.14 * (1.0 - s).powi(2) - 0.12 * s.powi(3)
                } else if fwd_pos > 0.5 {
                    -0.16 * (1.0 - s).powi(2) + 0.26 * s.powi(3)
                } else {
                    0.0
                };
                (p, 0.0, fp)
            } else {
                let w = (u - duty) / (1.0 - duty);
                let sm = w * w * (3.0 - 2.0 * w);
                let p = -1.0 + 2.0 * sm;
                let lf = (PI * w).sin().powf(0.85);
                let fp = if fwd_pos > 0.5 {
                    0.14 * (1.0 - w) - 0.14 * w
                } else {
                    0.04 * (1.0 - w)
                };
                (p, lf, fp)
            };

            // Crossover-behind strafe lane geometry (matching UE5 GASP 0:07):
            // - Leading leg (`left * side_sign > 0`) tracks slightly in front (`z = +0.08 m`)
            //   and reaches wide into the strafe direction.
            // - Trailing "other side" leg (`left * side_sign < 0`) steps cleanly BEHIND
            //   the leading foot (`z = -0.17 m` stance, `-0.21 m` swing) with zero
            //   shin/boot/robe collision.
            // - On backpedal, shift stance center slightly behind the hips (`-0.05 m`)
            //   so the reaching leg extends behind the torso rather than squatting.
            let is_lead = left * side_sign >= 0.0;
            let z_lane = if is_lead {
                0.08 * lat_w
            } else {
                (-0.17 - 0.04 * lift) * lat_w
            } - (if run { 0.05 } else { 0.025 }) * back_pos;
            let base_x = side_sign * 0.105 + if is_lead { left * 0.045 } else { left * 0.025 };

            let ankle_x = base_x + prog * left * half_stride;
            let ankle_z = z_lane + prog * fwd * half_stride;
            let ankle_y = 0.08 + lift * max_lift_m;

            let knee_hint = Vec3::new(side_sign * 0.20 + left * 0.18, 0.0, 1.0).normalize();
            let foot_yaw = left * 0.22 + side_sign * 0.07;

            solve_gltf_leg(
                pel_pos,
                pel_q,
                Vec3::new(side_sign * 0.10, -0.04, 0.0),
                Vec3::new(ankle_x, ankle_y, ankle_z),
                knee_hint,
                foot_yaw,
                pitch,
            )
        };

        let (tl, cl, fl) = foot_ik(u_cycle, 1.0);
        let (tr, cr, fr) = foot_ik(u_cycle + 0.5, -1.0);

        pelvis_t.push(pel_pos);
        thigh_l_r.push(tl);
        calf_l_r.push(cl);
        foot_l_r.push(fl);
        thigh_r_r.push(tr);
        calf_r_r.push(cr);
        foot_r_r.push(fr);

        // Natural UE5-GASP-inspired arm biomechanics (ZERO gorilla inward curl!):
        // - Forward run: relaxed athletic hang at sides (`abduct ~10°`), elbows
        //   pointing straight back and forearms swinging purely in the sagittal
        //   plane (`carry_in = 0°`, `elbow ~58°–72°`).
        // - Crossover strafe: relaxed, lower balance arms near hips (`elbow ~25°–38°`)
        //   with gentle lateral counterbalance (matching UE5 GASP 0:07).
        // - Backpedal: relaxed, lower athletic counterbalance (`elbow ~35°–48°`).
        let arm_phase = ph + std::f32::consts::FRAC_PI_2;
        let l_drive = (-arm_phase).sin();
        let r_drive = arm_phase.sin();
        let sag_amp = if run {
            0.52 * wf + 0.14 * wl + 0.28 * wb
        } else {
            0.24 * wf + 0.08 * wl + 0.14 * wb
        };
        // Keep upper arms hanging cleanly at the sides (slight +0.04 backward
        // rest on strafe/backpedal so hands stay effortlessly near the waist).
        let base_forward = -0.04 * wf + 0.04 * wl + 0.03 * wb;
        let swing_l = base_forward - l_drive * sag_amp;
        let swing_r = base_forward - r_drive * sag_amp;

        let elbow_base = if run {
            1.00 * wf + 0.50 * wl + 0.60 * wb
        } else {
            0.34 * wf + 0.30 * wl + 0.32 * wb
        };
        let elbow_mod = if run {
            0.18 * wf + 0.08 * wl + 0.10 * wb
        } else {
            0.08 * wf + 0.04 * wl + 0.06 * wb
        };
        let elbow_l = elbow_base + l_drive * elbow_mod;
        let elbow_r = elbow_base + r_drive * elbow_mod;

        // Clean hang outside the robe/hips (`10°–14°`) with zero inward crook.
        let lat_sway = ph.sin() * wl * if run { 0.06 } else { 0.03 };
        let lead_l = left.max(0.0);
        let lead_r = (-left).max(0.0);
        let abduct_l = 0.17 + 0.05 * lead_l + 0.04 * wb + lat_sway;
        let abduct_r = 0.17 + 0.05 * lead_r + 0.04 * wb - lat_sway;

        let (al, fl_arm) = arm_pose(true, abduct_l, swing_l, elbow_l, 0.0);
        let (ar, fr_arm) = arm_pose(false, abduct_r, swing_r, elbow_r, 0.0);
        arm_l_r.push(al);
        arm_r_r.push(ar);
        fore_l_r.push(fl_arm);
        fore_r_r.push(fr_arm);
    }

    GltfClip {
        name: name.to_string(),
        length,
        tracks: vec![
            t_track(0, &times, pelvis_t),
            r_track(0, &times, pelvis_r),
            r_track(1, &times, spine1_r),
            r_track(3, &times, spine3_r),
            r_track(4, &times, neck_r),
            r_track(7, &times, arm_l_r),
            r_track(11, &times, arm_r_r),
            r_track(8, &times, fore_l_r),
            r_track(12, &times, fore_r_r),
            r_track(14, &times, thigh_l_r),
            r_track(17, &times, thigh_r_r),
            r_track(15, &times, calf_l_r),
            r_track(18, &times, calf_r_r),
            r_track(16, &times, foot_l_r),
            r_track(19, &times, foot_r_r),
        ],
    }
}

/// Synthesizes a clean-room `start_f` (athletic push-off) or `stop_f` (plant & brake).
fn synth_start_stop(name: &str, start: bool) -> GltfClip {
    let length = 0.36f32;
    let frames = 13usize;
    let times: Vec<f32> = (0..frames)
        .map(|i| i as f32 / (frames - 1) as f32 * length)
        .collect();
    let mut pelvis_t = Vec::with_capacity(frames);
    let mut spine1_r = Vec::with_capacity(frames);
    let mut spine3_r = Vec::with_capacity(frames);
    let mut arm_l_r = Vec::with_capacity(frames);
    let mut arm_r_r = Vec::with_capacity(frames);
    let mut fore_l_r = Vec::with_capacity(frames);
    let mut fore_r_r = Vec::with_capacity(frames);
    let mut thigh_l_r = Vec::with_capacity(frames);
    let mut thigh_r_r = Vec::with_capacity(frames);
    let mut calf_l_r = Vec::with_capacity(frames);
    let mut calf_r_r = Vec::with_capacity(frames);

    for &t in &times {
        let u = (t / length).clamp(0.0, 1.0);
        let env = (PI * u).sin();
        let pitch = if start { env * 0.24 } else { -env * 0.10 };
        spine1_r.push(Quat::from_rotation_x(pitch * 0.5));
        spine3_r.push(Quat::from_rotation_x(pitch * 0.5));
        let (al, fl) = arm_pose(true, 0.24, -0.18 * env, 0.95 * env + 0.35, 0.08 * env);
        let (ar, fr) = arm_pose(false, 0.24, 0.18 * env, 0.85 * env + 0.35, 0.08 * env);
        arm_l_r.push(al);
        arm_r_r.push(ar);
        fore_l_r.push(fl);
        fore_r_r.push(fr);
        let split = if start { u * 0.42 } else { (1.0 - u) * 0.42 };
        let tl = (Quat::from_rotation_x(-0.14 - split) * Quat::from_rotation_z(0.08)).normalize();
        let tr =
            (Quat::from_rotation_x(-0.14 + split * 0.7) * Quat::from_rotation_z(-0.08)).normalize();
        let cl = Quat::from_rotation_x(0.32 + env * 0.38);
        let cr = Quat::from_rotation_x(0.32 + env * 0.45);
        let pel_y = grounded_pelvis_y(
            Quat::IDENTITY,
            tl,
            cl,
            Quat::IDENTITY,
            tr,
            cr,
            Quat::IDENTITY,
            0.0,
        );
        pelvis_t.push(Vec3::new(0.0, pel_y, 0.0));
        thigh_l_r.push(tl);
        thigh_r_r.push(tr);
        calf_l_r.push(cl);
        calf_r_r.push(cr);
    }

    GltfClip {
        name: name.to_string(),
        length,
        tracks: vec![
            t_track(0, &times, pelvis_t),
            r_track(1, &times, spine1_r),
            r_track(3, &times, spine3_r),
            r_track(7, &times, arm_l_r),
            r_track(11, &times, arm_r_r),
            r_track(8, &times, fore_l_r),
            r_track(12, &times, fore_r_r),
            r_track(14, &times, thigh_l_r),
            r_track(17, &times, thigh_r_r),
            r_track(15, &times, calf_l_r),
            r_track(18, &times, calf_r_r),
        ],
    }
}

fn t_track(node: usize, times: &[f32], vals: Vec<Vec3>) -> GltfTrack {
    GltfTrack {
        node,
        times: times.to_vec(),
        interp: Interp::Linear,
        values: TrackValues::Translation(vals),
    }
}

fn r_track(node: usize, times: &[f32], vals: Vec<Quat>) -> GltfTrack {
    GltfTrack {
        node,
        times: times.to_vec(),
        interp: Interp::Linear,
        values: TrackValues::Rotation(vals),
    }
}
