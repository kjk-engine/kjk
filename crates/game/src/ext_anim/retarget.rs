//! Retargets a [`SourceClip`] (Mixamo, CMU, Bandai Namco CC0, Blender BVH/glTF)
//! onto any KOTOR humanoid [`ModelIr`] (`AnimationIr`).
//!
//! Inherits the KOTOR humanoid skeleton fixes established in
//! `crates/asset_ja/src/rig.rs`:
//! - Automatic orthonormal `SO(3)` coordinate-space alignment into KOTOR space
//!   (`+X` right, `+Y` forward, `+Z` up).
//! - Unit-invariant pelvis-height scaling (handles cm and m mocap seamlessly).
//! - Rest-pose aim alignment (T-pose → KOTOR A-pose) while preserving K1's
//!   female off-spine sloped collars (`rest.x.abs() > 0.03`).
//! - Skinned inverse-bind rotation extraction from `ModelIr::meshes`.
//! - Full-body (`neck_g`/`head_g`) AND type-B (`headhook`) head routing.
//! - Pelvis-about-hips pivot compensation (KOTOR's `pelvis_g` sits 13–19 cm
//!   above the hip joints) + soft-minimum foot grounding.
//! - Optional in-place root clamping and seamless loop-closure blending.

use std::collections::BTreeMap;

use asset_odyssey::anim::{AnimationIr, NodeTrack};
use asset_odyssey::model::ModelIr;
use glam::{Mat3, Quat, Vec3};

use super::{Frame, SourceClip};

/// How far off the spine (metres, across X) a KOTOR collar sits on the female
/// skeleton (`rig.rs::OFF_SPINE`).
const OFF_SPINE: f32 = 0.03;

/// Canonical humanoid bone roles recognized across Mixamo, CMU, Bandai Namco,
/// Unity Humanoid, Unreal, and Blender rigs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BoneRole {
    Hips,
    Spine,
    Spine1,
    Spine2,
    Neck,
    Head,
    LeftShoulder,
    LeftArm,
    LeftForeArm,
    LeftHand,
    RightShoulder,
    RightArm,
    RightForeArm,
    RightHand,
    LeftUpLeg,
    LeftLeg,
    LeftFoot,
    LeftToe,
    RightUpLeg,
    RightLeg,
    RightFoot,
    RightToe,
}

impl BoneRole {
    fn label(self) -> &'static str {
        match self {
            BoneRole::Hips => "Hips",
            BoneRole::Spine => "Spine",
            BoneRole::Spine1 => "Spine1",
            BoneRole::Spine2 => "Spine2",
            BoneRole::Neck => "Neck",
            BoneRole::Head => "Head",
            BoneRole::LeftShoulder => "LeftShoulder",
            BoneRole::LeftArm => "LeftArm",
            BoneRole::LeftForeArm => "LeftForeArm",
            BoneRole::LeftHand => "LeftHand",
            BoneRole::RightShoulder => "RightShoulder",
            BoneRole::RightArm => "RightArm",
            BoneRole::RightForeArm => "RightForeArm",
            BoneRole::RightHand => "RightHand",
            BoneRole::LeftUpLeg => "LeftUpLeg",
            BoneRole::LeftLeg => "LeftLeg",
            BoneRole::LeftFoot => "LeftFoot",
            BoneRole::LeftToe => "LeftToe",
            BoneRole::RightUpLeg => "RightUpLeg",
            BoneRole::RightLeg => "RightLeg",
            BoneRole::RightFoot => "RightFoot",
            BoneRole::RightToe => "RightToe",
        }
    }
}

/// Options controlling retargeting behavior.
#[derive(Debug, Clone)]
pub struct RetargetOptions {
    /// Optional animation name to select inside a multi-animation `.glb`/`.gltf`
    /// file (case-insensitive exact or substring match; defaults to first clip).
    pub clip_name: Option<String>,
    /// Zero horizontal (`X`, `Y`) root translation drift while keeping
    /// vertical bob and pelvis pivot compensation. Useful for in-place
    /// ambient idles and console/tinker loops.
    pub in_place: bool,
    /// If `> 0.0`, smoothly blend the tail `[length - loop_blend, length]`
    /// back into frame 0 for seamless looping clips.
    pub loop_blend_secs: f32,
    /// Optional clip transition time (seconds) stored on `AnimationIr`.
    pub transition_secs: f32,
}

impl Default for RetargetOptions {
    fn default() -> Self {
        Self {
            clip_name: None,
            in_place: false,
            loop_blend_secs: 0.0,
            transition_secs: 0.25,
        }
    }
}

/// Diagnostic summary returned alongside every retargeted clip so both Neon
/// and OpenCode can inspect rig health without guessing.
#[derive(Debug, Clone)]
pub struct RetargetReport {
    pub clip_name: String,
    pub frame_count: usize,
    pub length_secs: f32,
    pub pelvis_scale: f32,
    pub female_collars: bool,
    pub head_via_hook: bool,
    /// `(source_bone_name, kotor_node_name, rest_align_degrees)`.
    pub mapped_pairs: Vec<(String, String, f32)>,
    pub unmapped_roles: Vec<&'static str>,
    /// Lowest ankle Z observed across all frames (metres; ~0.06–0.11 is normal
    /// on standing KOTOR rigs, negative indicates floor sink).
    pub min_ankle_z: f32,
    /// Highest root Z offset observed across all frames.
    pub max_root_dz: f32,
}

impl RetargetReport {
    pub fn summary_line(&self) -> String {
        format!(
            "retarget '{}': {} frames ({:.2}s), {}/19 mapped, scale={:.4}, female_collars={}, headhook={}, min_ankle_z={:.3}m",
            self.clip_name,
            self.frame_count,
            self.length_secs,
            self.mapped_pairs.len(),
            self.pelvis_scale,
            self.female_collars,
            self.head_via_hook,
            self.min_ankle_z,
        )
    }
}

/// Normalizes a bone name (strips namespace/Rigify prefixes like `mixamorig:`,
/// `mixamorig1:`, `Armature|`, `DEF-`, `ORG-`, removes spaces/underscores/dots/
/// hyphens, lowercases).
fn normalize_bone_name(raw: &str) -> String {
    let tail = raw.rsplit_once(':').map_or(raw, |(_, after)| after);
    let tail = tail.rsplit_once('|').map_or(tail, |(_, after)| after);
    let tail = tail
        .strip_prefix("DEF-")
        .or_else(|| tail.strip_prefix("def-"))
        .or_else(|| tail.strip_prefix("ORG-"))
        .or_else(|| tail.strip_prefix("org-"))
        .unwrap_or(tail);
    tail.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Maps a bone name from Mixamo, CMU, Bandai Namco, Unity, Unreal, or Blender
/// Rigify conventions to a canonical [`BoneRole`].
pub fn classify_bone(raw: &str) -> Option<BoneRole> {
    let n = normalize_bone_name(raw);
    match n.as_str() {
        "hips" | "pelvis" | "root" | "hip" => Some(BoneRole::Hips),
        "spine" | "lowerback" | "abdomen" | "waist" | "spine01" | "spine001" => {
            Some(BoneRole::Spine)
        }
        "spine1" | "spine02" | "spine002" | "chest" | "torso" | "midback" | "abdomen2" => {
            Some(BoneRole::Spine1)
        }
        "spine2" | "spine03" | "spine003" | "upperchest" | "upperback" | "chest2" => {
            Some(BoneRole::Spine2)
        }
        "neck" | "neck1" | "neck01" | "cervical" => Some(BoneRole::Neck),
        "head" | "headtop" | "cranium" => Some(BoneRole::Head),

        "leftshoulder" | "lshoulder" | "leftcollar" | "lcollar" | "claviclel" | "leftclavicle"
        | "lclavicle" | "shoulderl" => Some(BoneRole::LeftShoulder),
        "leftarm" | "larm" | "leftupperarm" | "lupperarm" | "upperarml" | "lhumerus"
        | "leftuparm" => Some(BoneRole::LeftArm),
        "leftforearm" | "lforearm" | "leftlowerarm" | "llowerarm" | "lowerarml" | "lradius"
        | "leftelbow" | "forearml" => Some(BoneRole::LeftForeArm),
        "lefthand" | "lhand" | "handl" | "lwrist" | "leftwrist" => Some(BoneRole::LeftHand),

        "rightshoulder" | "rshoulder" | "rightcollar" | "rcollar" | "clavicler"
        | "rightclavicle" | "rclavicle" | "shoulderr" => Some(BoneRole::RightShoulder),
        "rightarm" | "rarm" | "rightupperarm" | "rupperarm" | "upperarmr" | "rhumerus"
        | "rightuparm" => Some(BoneRole::RightArm),
        "rightforearm" | "rforearm" | "rightlowerarm" | "rlowerarm" | "lowerarmr" | "rradius"
        | "rightelbow" | "forearmr" => Some(BoneRole::RightForeArm),
        "righthand" | "rhand" | "handr" | "rwrist" | "rightwrist" => Some(BoneRole::RightHand),

        "leftupleg" | "lupleg" | "leftthigh" | "lthigh" | "thighl" | "lfemur" | "leftupperleg"
        | "leftlegup" | "lhipjoint" => Some(BoneRole::LeftUpLeg),
        "leftleg" | "lleg" | "leftshin" | "lshin" | "calfl" | "ltibia" | "leftlowerleg"
        | "leftknee" | "shinl" => Some(BoneRole::LeftLeg),
        "leftfoot" | "lfoot" | "footl" | "lankle" | "leftankle" => Some(BoneRole::LeftFoot),
        "lefttoebase" | "ltoebase" | "lefttoe" | "ltoe" | "toel" | "balll" | "leftfoottoe" => {
            Some(BoneRole::LeftToe)
        }

        "rightupleg" | "rupleg" | "rightthigh" | "rthigh" | "thighr" | "rfemur"
        | "rightupperleg" | "rightlegup" | "rhipjoint" => Some(BoneRole::RightUpLeg),
        "rightleg" | "rleg" | "rightshin" | "rshin" | "calfr" | "rtibia" | "rightlowerleg"
        | "rightknee" | "shinr" => Some(BoneRole::RightLeg),
        "rightfoot" | "rfoot" | "footr" | "rankle" | "rightankle" => Some(BoneRole::RightFoot),
        "righttoebase" | "rtoebase" | "righttoe" | "rtoe" | "toer" | "ballr" | "rightfoottoe" => {
            Some(BoneRole::RightToe)
        }
        _ => None,
    }
}

/// Resolves canonical bone roles on `source`, preferring more specific matches
/// (e.g., `Hips` over a wrapper `Root` node when both exist).
fn resolve_source_roles(source: &SourceClip) -> BTreeMap<BoneRole, usize> {
    let mut roles = BTreeMap::new();
    for (idx, bone) in source.bones.iter().enumerate() {
        let Some(role) = classify_bone(&bone.name) else {
            continue;
        };
        let norm = normalize_bone_name(&bone.name);
        let replace = match roles.get(&role) {
            None => true,
            Some(&prev_idx) => {
                let prev_idx: usize = prev_idx;
                // Prefer explicit `hips` / `pelvis` over a generic `root` container.
                role == BoneRole::Hips
                    && normalize_bone_name(&source.bones[prev_idx].name) == "root"
                    && norm != "root"
            }
        };
        if replace {
            roles.insert(role, idx);
        }
    }
    roles
}

/// Automatically computes the orthonormal `SO(3)` rotation mapping source
/// model space into KOTOR model space (`+X` right, `+Y` forward, `+Z` up).
fn detect_to_kotor(rest: &[Frame], roles: &BTreeMap<BoneRole, usize>) -> Quat {
    let pos = |role: BoneRole| roles.get(&role).map(|&idx| rest[idx].position);

    // Up: Hips -> Head (fallback Neck -> Spine2 -> Spine1 -> Spine).
    let up = pos(BoneRole::Hips)
        .and_then(|hips| {
            [
                BoneRole::Head,
                BoneRole::Neck,
                BoneRole::Spine2,
                BoneRole::Spine1,
                BoneRole::Spine,
            ]
            .into_iter()
            .find_map(pos)
            .and_then(|top| (top - hips).try_normalize())
        })
        .unwrap_or(Vec3::Y);

    // Right: LeftUpLeg -> RightUpLeg (fallback LeftArm -> RightArm).
    let raw_right = pos(BoneRole::LeftUpLeg)
        .zip(pos(BoneRole::RightUpLeg))
        .and_then(|(l, r)| (r - l).try_normalize())
        .or_else(|| {
            pos(BoneRole::LeftArm)
                .zip(pos(BoneRole::RightArm))
                .and_then(|(l, r)| (r - l).try_normalize())
        })
        .unwrap_or(Vec3::NEG_X);

    let right = (raw_right - up * raw_right.dot(up))
        .try_normalize()
        .unwrap_or_else(|| {
            let fallback = if up.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
            up.cross(fallback).normalize()
        });

    // Right-handed KOTOR basis: right (+X) × forward (+Y) = up (+Z),
    // therefore forward = up × right.
    let forward = up.cross(right).normalize();
    let basis = Mat3::from_cols(right, forward, up);
    Quat::from_mat3(&basis).inverse().normalize()
}

/// Direction of a source bone in KOTOR rest space toward its natural child (or
/// BVH `End Site`), used for rest-pose T-pose → A-pose alignment.
fn source_bone_dir(
    source: &SourceClip,
    rest: &[Frame],
    roles: &BTreeMap<BoneRole, usize>,
    role: BoneRole,
    aim_role: Option<BoneRole>,
    to_kotor: Quat,
) -> Option<Vec3> {
    let &src_idx = roles.get(&role)?;
    let from = rest[src_idx].position;
    let to = aim_role
        .and_then(|r| roles.get(&r).map(|&i| rest[i].position))
        .or_else(|| {
            // Average of direct children in the source skeleton (e.g. finger
            // bones under LeftHand / RightHand in glTF / Mixamo rigs).
            let kids: Vec<Vec3> = source
                .bones
                .iter()
                .enumerate()
                .filter(|(_, b)| b.parent == Some(src_idx))
                .map(|(i, _)| rest[i].position)
                .filter(|p| (*p - from).length_squared() > 1e-6)
                .collect();
            if !kids.is_empty() {
                Some(kids.iter().copied().sum::<Vec3>() / kids.len() as f32)
            } else {
                None
            }
        })
        .or_else(|| {
            source.bones[src_idx]
                .end_offset
                .map(|off| rest[src_idx].position + rest[src_idx].rotation * off)
        });
    let dir = (to? - from).try_normalize()?;
    (to_kotor * dir).try_normalize()
}

/// Extracts KOTOR rest globals, local frames, and skinned bind rotations
/// (mirroring `crates/asset_ja/src/rig.rs::Kotor::new`).
fn kotor_skeleton(ir: &ModelIr) -> (Vec<Frame>, Vec<Frame>, Vec<Quat>) {
    let rest: Vec<Frame> = ir
        .nodes
        .iter()
        .map(|n| Frame::of_matrix(&n.world))
        .collect();
    let local: Vec<Frame> = ir
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| match n.parent {
            Some(p) => rest[p].inverse().then(rest[i]),
            None => rest[i],
        })
        .collect();

    // Weighted average of skinned inverse-bind rotations, just like rig.rs.
    let mut bind_rot: Vec<Quat> = rest.iter().map(|f| f.rotation).collect();
    let mut accum: Vec<Option<(Quat, glam::Vec4)>> = vec![None; ir.nodes.len()];
    for mesh in &ir.meshes {
        let Some(skin) = &mesh.skin else { continue };
        let mut slot_weight = vec![0.0_f32; skin.joints.len()];
        for (joints, weights) in skin.vertex_joints.iter().zip(&skin.vertex_weights) {
            for (&slot, &w) in joints.iter().zip(weights) {
                if let Some(total) = slot_weight.get_mut(usize::from(slot)) {
                    *total += w;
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
            if weight > 1e-4 && joint < accum.len() {
                let inv = asset_odyssey::model::invert_rigid(bind);
                let bind_world = asset_odyssey::model::multiply(mesh_world, &inv);
                let q = Frame::of_matrix(&bind_world).rotation;
                match &mut accum[joint] {
                    None => accum[joint] = Some((q, glam::Vec4::from(q) * weight)),
                    Some((first, sum)) => {
                        let signed = if first.dot(q) < 0.0 { -q } else { q };
                        *sum += glam::Vec4::from(signed) * weight;
                    }
                }
            }
        }
    }
    for (idx, entry) in accum.into_iter().enumerate() {
        if let Some((_, sum)) = entry {
            let q = Quat::from_vec4(sum).normalize();
            let delta = (q * rest[idx].rotation.inverse()).normalize();
            let children_ok = ir.nodes.iter().enumerate().all(|(c, node)| {
                if node.parent != Some(idx) {
                    return true;
                }
                match (rest[c].position - rest[idx].position).try_normalize() {
                    Some(dir) => (delta * dir).dot(dir) > 0.98,
                    None => true,
                }
            });
            if children_ok {
                bind_rot[idx] = q;
            }
        }
    }
    (rest, local, bind_rot)
}

struct MappingSpec {
    kotor: &'static str,
    role: BoneRole,
    aim: Option<(BoneRole, &'static [&'static str])>,
    /// Optional fallback KOTOR node whose rest alignment to inherit if this
    /// bone has no direct aim vector in the source skeleton (e.g., `rhand_g`
    /// inherits `rforearm_g`'s A-pose→T-pose alignment so wrists never kink).
    inherit_align_from: Option<&'static str>,
}

/// Core humanoid mapping table (matching `asset_ja::rig::HUMANOID`).
fn mapping_specs(roles: &BTreeMap<BoneRole, usize>, has_neck_head: bool) -> Vec<MappingSpec> {
    let upper_spine = if roles.contains_key(&BoneRole::Spine2) {
        BoneRole::Spine2
    } else if roles.contains_key(&BoneRole::Spine1) {
        BoneRole::Spine1
    } else {
        BoneRole::Spine
    };

    let mut specs = vec![
        MappingSpec {
            kotor: "pelvis_g",
            role: BoneRole::Hips,
            aim: None,
            inherit_align_from: None,
        },
        MappingSpec {
            kotor: "torso_g",
            role: BoneRole::Spine,
            aim: None,
            inherit_align_from: None,
        },
        MappingSpec {
            kotor: "torsoupr_g",
            role: upper_spine,
            aim: None,
            inherit_align_from: None,
        },
        MappingSpec {
            kotor: "rcollar_g",
            role: BoneRole::RightShoulder,
            aim: Some((BoneRole::RightArm, &["rbicep_g"])),
            inherit_align_from: None,
        },
        MappingSpec {
            kotor: "rbicep_g",
            role: BoneRole::RightArm,
            aim: Some((BoneRole::RightForeArm, &["rforearm_g"])),
            inherit_align_from: None,
        },
        MappingSpec {
            kotor: "rforearm_g",
            role: BoneRole::RightForeArm,
            aim: Some((BoneRole::RightHand, &["rhand_g"])),
            inherit_align_from: Some("rbicep_g"),
        },
        MappingSpec {
            kotor: "rhand_g",
            role: BoneRole::RightHand,
            aim: Some((BoneRole::RightHand, &["rafngrb_g", "rdfngrb_g"])),
            inherit_align_from: Some("rforearm_g"),
        },
        MappingSpec {
            kotor: "lcollar_g",
            role: BoneRole::LeftShoulder,
            aim: Some((BoneRole::LeftArm, &["lbicep_g"])),
            inherit_align_from: None,
        },
        MappingSpec {
            kotor: "lbicep_g",
            role: BoneRole::LeftArm,
            aim: Some((BoneRole::LeftForeArm, &["lforearm_g"])),
            inherit_align_from: None,
        },
        MappingSpec {
            kotor: "lforearm_g",
            role: BoneRole::LeftForeArm,
            aim: Some((BoneRole::LeftHand, &["lhand_g"])),
            inherit_align_from: Some("lbicep_g"),
        },
        MappingSpec {
            kotor: "lhand_g",
            role: BoneRole::LeftHand,
            aim: Some((BoneRole::LeftHand, &["lafngrb_g", "ldfngrb_g"])),
            inherit_align_from: Some("lforearm_g"),
        },
        MappingSpec {
            kotor: "rthigh_g",
            role: BoneRole::RightUpLeg,
            aim: Some((BoneRole::RightLeg, &["rshin_g"])),
            inherit_align_from: None,
        },
        MappingSpec {
            kotor: "rshin_g",
            role: BoneRole::RightLeg,
            aim: Some((BoneRole::RightFoot, &["rfoot_g"])),
            inherit_align_from: Some("rthigh_g"),
        },
        MappingSpec {
            kotor: "rfoot_g",
            role: BoneRole::RightFoot,
            aim: None,
            inherit_align_from: None,
        },
        MappingSpec {
            kotor: "lthigh_g",
            role: BoneRole::LeftUpLeg,
            aim: Some((BoneRole::LeftLeg, &["lshin_g"])),
            inherit_align_from: None,
        },
        MappingSpec {
            kotor: "lshin_g",
            role: BoneRole::LeftLeg,
            aim: Some((BoneRole::LeftFoot, &["lfoot_g"])),
            inherit_align_from: Some("lthigh_g"),
        },
        MappingSpec {
            kotor: "lfoot_g",
            role: BoneRole::LeftFoot,
            aim: None,
            inherit_align_from: None,
        },
    ];

    if has_neck_head {
        specs.push(MappingSpec {
            kotor: "neck_g",
            role: BoneRole::Neck,
            aim: None,
            inherit_align_from: None,
        });
        specs.push(MappingSpec {
            kotor: "head_g",
            role: BoneRole::Head,
            aim: None,
            inherit_align_from: None,
        });
    } else {
        // Type-B KOTOR bodies (`p_carthbb`, `p_bastilabb`, player bodies,
        // commoners) have no `neck_g` or `head_g` on the body; their separate
        // head model rides on `headhook`.
        let head_role = if roles.contains_key(&BoneRole::Head) {
            BoneRole::Head
        } else {
            BoneRole::Neck
        };
        specs.push(MappingSpec {
            kotor: "headhook",
            role: head_role,
            aim: None,
            inherit_align_from: None,
        });
    }
    specs
}

/// Retargets `source` onto the KOTOR humanoid model `kotor`.
pub fn retarget(
    kotor: &ModelIr,
    source: &SourceClip,
    options: &RetargetOptions,
) -> Result<(AnimationIr, RetargetReport), String> {
    if source.frames.is_empty() || source.times.is_empty() {
        return Err("source clip has no frames".into());
    }
    let roles = resolve_source_roles(source);
    let &src_hips = roles
        .get(&BoneRole::Hips)
        .ok_or("source skeleton has no Hips/Pelvis bone")?;

    let src_rest = source.rest_globals();
    let to_kotor = detect_to_kotor(&src_rest, &roles);
    let (k_rest, k_local, k_bind_rot) = kotor_skeleton(kotor);

    let find_k = |name: &str| {
        kotor
            .nodes
            .iter()
            .position(|n| n.name.eq_ignore_ascii_case(name))
    };

    let k_pelvis =
        find_k("pelvis_g").ok_or("target KOTOR model is not a humanoid (missing pelvis_g)")?;
    let k_root = kotor.nodes[k_pelvis].parent;
    let has_neck_head = find_k("neck_g").is_some() && find_k("head_g").is_some();
    let head_via_hook = !has_neck_head && find_k("headhook").is_some();

    let female_collars =
        find_k("lcollar_g").is_some_and(|c| k_rest[c].position.x.abs() > OFF_SPINE);

    // Pelvis height scaling (invariant to cm vs m source units).
    let src_lfoot = roles.get(&BoneRole::LeftFoot).copied();
    let src_rfoot = roles.get(&BoneRole::RightFoot).copied();
    let src_floor_z = [src_lfoot, src_rfoot]
        .into_iter()
        .flatten()
        .map(|f| (to_kotor * src_rest[f].position).z)
        .reduce(f32::min)
        .unwrap_or(0.0);
    let src_pelvis_h = ((to_kotor * src_rest[src_hips].position).z - src_floor_z).max(1e-3);
    let k_pelvis_h = k_rest[k_pelvis].position.z.max(0.1);
    let pelvis_scale = k_pelvis_h / src_pelvis_h;

    let specs = mapping_specs(&roles, has_neck_head);
    let mut mapped: BTreeMap<usize, (usize, Quat)> = BTreeMap::new();
    let mut mapped_pairs: Vec<(String, String, f32)> = Vec::new();
    let mut unmapped_roles: Vec<&'static str> = Vec::new();

    for spec in &specs {
        let Some(k_idx) = find_k(spec.kotor) else {
            continue;
        };
        let Some(&s_idx) = roles.get(&spec.role) else {
            unmapped_roles.push(spec.role.label());
            continue;
        };
        let skip_collar_align =
            spec.kotor.ends_with("collar_g") && k_rest[k_idx].position.x.abs() > OFF_SPINE;
        let align = if skip_collar_align {
            Quat::IDENTITY
        } else {
            let aimed = spec.aim.and_then(|(aim_role, k_aim_names)| {
                let k_pts: Vec<Vec3> = k_aim_names
                    .iter()
                    .filter_map(|name| find_k(name).map(|a| k_rest[a].position))
                    .collect();
                if k_pts.is_empty() {
                    return None;
                }
                let k_target = k_pts.iter().copied().sum::<Vec3>() / k_pts.len() as f32;
                let from = (k_target - k_rest[k_idx].position).try_normalize()?;
                let s_aim_role = (aim_role != spec.role).then_some(aim_role);
                let to =
                    source_bone_dir(source, &src_rest, &roles, spec.role, s_aim_role, to_kotor)?;
                Some(Quat::from_rotation_arc(from, to))
            });
            aimed
                .or_else(|| {
                    spec.inherit_align_from
                        .and_then(find_k)
                        .and_then(|parent_k| mapped.get(&parent_k).map(|&(_, a)| a))
                })
                .unwrap_or(Quat::IDENTITY)
        };
        let deg = align.angle_between(Quat::IDENTITY).to_degrees();
        mapped.insert(k_idx, (s_idx, align));
        mapped_pairs.push((
            source.bones[s_idx].name.clone(),
            kotor.nodes[k_idx].name.clone(),
            deg,
        ));
    }

    if mapped.len() < 4 {
        return Err(format!(
            "too few humanoid bones matched ({}) between '{}' and '{}'",
            mapped.len(),
            source.name,
            kotor.name
        ));
    }

    let k_hips = find_k("lthigh_g").zip(find_k("rthigh_g"));
    let rest_hips_mid = k_hips.map(|(l, r)| (k_rest[l].position + k_rest[r].position) * 0.5);
    let foot_pairs: Vec<(usize, usize)> = [
        (src_lfoot, find_k("lfoot_g")),
        (src_rfoot, find_k("rfoot_g")),
    ]
    .into_iter()
    .filter_map(|(s, k)| s.zip(k))
    .collect();

    // Track nodes that are at or under `k_root`.
    let under_root: Vec<bool> = (0..kotor.nodes.len())
        .map(|i| {
            k_root.is_some_and(|root| {
                let mut cur = Some(i);
                while let Some(c) = cur {
                    if c == root {
                        return true;
                    }
                    cur = kotor.nodes[c].parent;
                }
                false
            })
        })
        .collect();

    let anim_scale = if kotor.animation_scale.abs() > 1e-5 {
        kotor.animation_scale
    } else {
        1.0
    };

    let frame_count = source.times.len().min(source.frames.len());
    let mut tracks: BTreeMap<usize, NodeTrack> = BTreeMap::new();
    let mut min_ankle_z = f32::INFINITY;
    let mut max_root_dz = 0.0_f32;

    for frame_idx in 0..frame_count {
        let time = source.times[frame_idx];
        let src_globals = source.globals_of(&source.frames[frame_idx]);

        // Desired root travel in KOTOR space.
        let mut travel = (to_kotor
            * (src_globals[src_hips].position - src_rest[src_hips].position))
            * pelvis_scale;
        if options.in_place {
            travel.x = 0.0;
            travel.y = 0.0;
        }

        // First FK pass on KOTOR skeleton with mapped global rotations.
        let mut k_globals = vec![Frame::IDENTITY; kotor.nodes.len()];
        for (idx, node) in kotor.nodes.iter().enumerate() {
            let parent = node.parent.map_or(Frame::IDENTITY, |p| k_globals[p]);
            let mut global = parent.then(k_local[idx]);
            if let Some(&(s_idx, align)) = mapped.get(&idx) {
                let d_src =
                    (src_globals[s_idx].rotation * src_rest[s_idx].rotation.inverse()).normalize();
                let d_kotor = (to_kotor * d_src * to_kotor.inverse()).normalize();
                global.rotation = (d_kotor * align * k_bind_rot[idx]).normalize();
            }
            if Some(idx) == k_root {
                global.position += travel;
            }
            k_globals[idx] = global;
        }

        // Pelvis-about-hips pivot compensation: keep hip midpoint where travel
        // intends it, since KOTOR's `pelvis_g` sits 13–19 cm above the hips.
        if let (Some((l_hip, r_hip)), Some(rest_mid)) = (k_hips, rest_hips_mid) {
            let posed_mid = (k_globals[l_hip].position + k_globals[r_hip].position) * 0.5;
            let wanted_mid = rest_mid + travel;
            let mut corr = wanted_mid - posed_mid;
            corr.z = 0.0; // Z is handled cleanly by foot grounding below.
            travel += corr;
            for (g, &under) in k_globals.iter_mut().zip(&under_root) {
                if under {
                    g.position += corr;
                }
            }
        }

        // Soft-minimum foot grounding so planted feet sit squarely at KOTOR's
        // rest ankle height + scaled source foot lift.
        if !foot_pairs.is_empty() {
            let mut w_sum = 0.0_f32;
            let mut dz_sum = 0.0_f32;
            for &(s_foot, k_foot) in &foot_pairs {
                let src_lift =
                    ((to_kotor * (src_globals[s_foot].position - src_rest[s_foot].position)).z
                        * pelvis_scale)
                        .max(0.0);
                let wanted_z = k_rest[k_foot].position.z + src_lift;
                let dz = wanted_z - k_globals[k_foot].position.z;
                let w = (-src_lift / 0.08).exp();
                w_sum += w;
                dz_sum += w * dz;
            }
            if w_sum > 1e-5 {
                let dz = dz_sum / w_sum;
                travel.z += dz;
                for (g, &under) in k_globals.iter_mut().zip(&under_root) {
                    if under {
                        g.position.z += dz;
                    }
                }
            }
            for &(_, k_foot) in &foot_pairs {
                min_ankle_z = min_ankle_z.min(k_globals[k_foot].position.z);
            }
        }
        max_root_dz = max_root_dz.max(travel.z.abs());

        // Emit local orientation keys for every mapped KOTOR node.
        for &k_idx in mapped.keys() {
            let parent_rot = kotor.nodes[k_idx]
                .parent
                .map_or(Quat::IDENTITY, |p| k_globals[p].rotation);
            let local_q = (parent_rot.inverse() * k_globals[k_idx].rotation).normalize();
            tracks
                .entry(k_idx)
                .or_insert_with(|| empty_track(&kotor.nodes[k_idx].name))
                .orientations
                .push((time, [local_q.x, local_q.y, local_q.z, local_q.w]));
        }

        // Emit root position track (scaled by inverse animation_scale because
        // `AnimationIr::local` multiplies position keys by `animation_scale`).
        if let Some(root_idx) = k_root {
            let parent_rot = kotor.nodes[root_idx]
                .parent
                .map_or(Quat::IDENTITY, |p| k_globals[p].rotation);
            let local_offset = (parent_rot.inverse() * travel) / anim_scale;
            tracks
                .entry(root_idx)
                .or_insert_with(|| empty_track(&kotor.nodes[root_idx].name))
                .positions
                .push((time, local_offset.to_array()));
        }
    }

    // Ensure quaternion sign continuity across adjacent keys for smooth slerp.
    for track in tracks.values_mut() {
        for i in 1..track.orientations.len() {
            let prev = Quat::from_array(track.orientations[i - 1].1);
            let cur = Quat::from_array(track.orientations[i].1);
            if prev.dot(cur) < 0.0 {
                let flipped = -cur;
                track.orientations[i].1 = [flipped.x, flipped.y, flipped.z, flipped.w];
            }
        }
    }

    let length = source.times.get(frame_count - 1).copied().unwrap_or(0.0);
    if options.loop_blend_secs > 0.0 && length > options.loop_blend_secs {
        apply_loop_closure(&mut tracks, length, options.loop_blend_secs);
    }

    let clip = AnimationIr {
        name: source.name.clone(),
        length,
        transition: options.transition_secs,
        root: None,
        tracks: tracks.into_values().collect(),
        settings: Vec::new(),
        events: Vec::new(),
    };

    let report = RetargetReport {
        clip_name: source.name.clone(),
        frame_count,
        length_secs: length,
        pelvis_scale,
        female_collars,
        head_via_hook,
        mapped_pairs,
        unmapped_roles,
        min_ankle_z: if min_ankle_z.is_finite() {
            min_ankle_z
        } else {
            0.0
        },
        max_root_dz,
    };

    Ok((clip, report))
}

fn empty_track(name: &str) -> NodeTrack {
    NodeTrack {
        node: name.to_string(),
        positions: Vec::new(),
        orientations: Vec::new(),
    }
}

/// Smoothly blends the tail of every track back toward frame 0 so the clip
/// loops seamlessly with zero pop.
fn apply_loop_closure(tracks: &mut BTreeMap<usize, NodeTrack>, length: f32, window: f32) {
    let start = (length - window).max(0.0);
    for track in tracks.values_mut() {
        if let Some(&(_, first_q)) = track.orientations.first() {
            let target = Quat::from_array(first_q).normalize();
            for (t, q_arr) in &mut track.orientations {
                if *t >= start {
                    let u = ((*t - start) / window).clamp(0.0, 1.0);
                    let w = u * u * (3.0 - 2.0 * u);
                    let cur = Quat::from_array(*q_arr).normalize();
                    let tgt = if cur.dot(target) < 0.0 {
                        -target
                    } else {
                        target
                    };
                    let blended = cur.slerp(tgt, w).normalize();
                    *q_arr = [blended.x, blended.y, blended.z, blended.w];
                }
            }
        }
        if let Some(&(_, first_p)) = track.positions.first() {
            let target = Vec3::from_array(first_p);
            for (t, p_arr) in &mut track.positions {
                if *t >= start {
                    let u = ((*t - start) / window).clamp(0.0, 1.0);
                    let w = u * u * (3.0 - 2.0 * u);
                    let cur = Vec3::from_array(*p_arr);
                    *p_arr = cur.lerp(target, w).to_array();
                }
            }
        }
    }
}
