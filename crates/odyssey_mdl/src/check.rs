//! Native Rust model contract validator (`kjk mdl check`), supporting both
//! `roundtrip` and `replacement` modes with structured JSON diagnostics.

use std::collections::{BTreeMap, BTreeSet};

use asset_odyssey::model::{ModelIr, Refusal};
use fmt_odyssey::mdl::{FLAG_DANGLY, FLAG_MESH, FLAG_SKIN, Model, Node};
use glam::Vec3;
use serde::Serialize;

/// `kjk`'s global GPU dangly sway buffer slot budget (`1 << 17` in `crates/game/src/dangly.rs`).
pub const MAX_DANGLY_VERTICES: usize = 131_072;
/// Maximum vertices per Odyssey mesh (`u16` face indices).
pub const MAX_MESH_VERTICES: usize = u16::MAX as usize;
/// Maximum active bones per `SKIN` mesh in Odyssey.
pub const MAX_SKIN_BONES: usize = 16;
/// Bone drift warning threshold in metres (`0.05 mm`).
pub const BONE_DRIFT_WARN_M: f32 = 0.000_05;
/// Bone drift failure threshold in metres (`0.5 mm`).
pub const BONE_DRIFT_FAIL_M: f32 = 0.000_5;

/// Common Odyssey attachment / skeleton hook nodes checked against a reference model.
pub const HOOK_NODES: &[&str] = &[
    "headhook",
    "rhand",
    "lhand",
    "gogglehook",
    "talkdummy",
    "camerahook",
    "impact",
    "maskhook",
    "deflect",
    "cutscenedummy",
    "rootdummy",
    "torso_g",
    "neck_g",
    "head_g",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckMode {
    Roundtrip,
    Replacement,
}

#[derive(Debug, Clone)]
pub struct CheckOptions {
    pub mode: CheckMode,
    pub allow_bone_drift: bool,
    pub expected_textures: Vec<String>,
    /// Required `(node_name, expected_parent_name)` pairs (case-insensitive).
    pub expected_parents: Vec<(String, String)>,
}

impl CheckOptions {
    pub fn replacement() -> Self {
        Self {
            mode: CheckMode::Replacement,
            allow_bone_drift: false,
            expected_textures: Vec::new(),
            expected_parents: Vec::new(),
        }
    }

    pub fn roundtrip() -> Self {
        Self {
            mode: CheckMode::Roundtrip,
            allow_bone_drift: false,
            expected_textures: Vec::new(),
            expected_parents: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Diagnostic {
    pub code: String,
    pub node: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ModelStats {
    pub node_count: usize,
    pub mesh_count: usize,
    pub skin_mesh_count: usize,
    pub dangly_mesh_count: usize,
    pub total_vertices: usize,
    pub total_faces: usize,
    pub total_dangly_vertices: usize,
    pub degenerate_faces: usize,
    pub animation_count: usize,
    pub max_skin_bones: usize,
    pub max_bone_drift_mm: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckReport {
    pub passed: bool,
    pub mode: CheckMode,
    pub model_name: String,
    pub stats: ModelStats,
    pub errors: Vec<Diagnostic>,
    pub warnings: Vec<Diagnostic>,
}

impl CheckReport {
    fn error(&mut self, code: &str, node: Option<&str>, message: impl Into<String>) {
        self.errors.push(Diagnostic {
            code: code.to_string(),
            node: node.map(str::to_string),
            message: message.into(),
        });
    }

    fn warn(&mut self, code: &str, node: Option<&str>, message: impl Into<String>) {
        self.warnings.push(Diagnostic {
            code: code.to_string(),
            node: node.map(str::to_string),
            message: message.into(),
        });
    }
}

/// Validates `candidate` (optionally against `reference`) according to `options`.
pub fn check_model(
    candidate: &Model,
    reference: Option<&Model>,
    options: &CheckOptions,
) -> CheckReport {
    let mut report = CheckReport {
        passed: false,
        mode: options.mode,
        model_name: candidate.name.clone(),
        stats: ModelStats::default(),
        errors: Vec::new(),
        warnings: Vec::new(),
    };

    let cand_ir = ModelIr::from_model(candidate);
    for (node_name, refusal) in &cand_ir.refusals {
        if matches!(refusal, Refusal::FaceOutsideVertices) {
            report.error(
                "face_outside_vertices",
                Some(node_name),
                "ModelIr rejected mesh because a face references a vertex index out of bounds",
            );
        }
    }

    let nodes = candidate.nodes();
    report.stats.node_count = nodes.len();
    report.stats.animation_count = candidate.animations.len();

    // Validate model-level floats.
    if !candidate.bounding_box.iter().all(|v| v.is_finite())
        || !candidate.radius.is_finite()
        || !candidate.animation_scale.is_finite()
    {
        report.error(
            "non_finite_model_header",
            None,
            "model header contains non-finite bounding_box, radius, or animation_scale",
        );
    }

    let mut seen_textures: BTreeSet<String> = BTreeSet::new();

    for node in &nodes {
        validate_node(node, &mut report, &mut seen_textures);
    }

    // Global dangly vertex budget check.
    if report.stats.total_dangly_vertices > MAX_DANGLY_VERTICES {
        report.error(
            "dangly_budget_exceeded",
            None,
            format!(
                "total DANGLYMESH vertices {} exceeds kjk sway buffer limit ({MAX_DANGLY_VERTICES})",
                report.stats.total_dangly_vertices
            ),
        );
    }

    // Expected texture checks.
    for expected in &options.expected_textures {
        let key = expected.trim().to_ascii_lowercase();
        if !key.is_empty() && !seen_textures.contains(&key) {
            report.error(
                "missing_expected_texture",
                None,
                format!(
                    "expected texture {key:?} not referenced by any rendered mesh (found: {:?})",
                    seen_textures
                ),
            );
        }
    }

    // Expected parent checks (e.g. verifying reparented flaps land under pelvis_g/torsoUpr_g).
    for (node_name, expected_parent) in &options.expected_parents {
        let Some(node_idx) = cand_ir.node_index(node_name) else {
            report.error(
                "missing_expected_node",
                Some(node_name),
                format!("expected node {node_name:?} (parent {expected_parent:?}) is missing"),
            );
            continue;
        };
        let actual_parent = cand_ir.nodes[node_idx]
            .parent
            .and_then(|pi| cand_ir.nodes.get(pi))
            .map(|p| p.name.as_str());
        if !actual_parent.is_some_and(|p| p.eq_ignore_ascii_case(expected_parent)) {
            report.error(
                "unexpected_parent",
                Some(&cand_ir.nodes[node_idx].name),
                format!(
                    "node {:?} has parent {:?}, expected {:?}",
                    cand_ir.nodes[node_idx].name, actual_parent, expected_parent
                ),
            );
        }
    }

    // Reference comparison checks.
    if let Some(reference) = reference {
        let ref_ir = ModelIr::from_model(reference);
        check_against_reference(
            candidate,
            &cand_ir,
            reference,
            &ref_ir,
            options,
            &mut report,
        );
    } else if options.mode == CheckMode::Roundtrip {
        report.error(
            "missing_reference",
            None,
            "roundtrip mode requires --reference <original.mdl>",
        );
    }

    report.passed = report.errors.is_empty();
    report
}

fn validate_node(node: &Node, report: &mut CheckReport, seen_textures: &mut BTreeSet<String>) {
    let name = node.name.as_str();
    if !node.position.iter().all(|v| v.is_finite())
        || !node.orientation.iter().all(|v| v.is_finite())
    {
        report.error(
            "non_finite_node_transform",
            Some(name),
            "node position or orientation contains NaN/Inf",
        );
    }
    let qlen_sq: f32 = node.orientation.iter().map(|v| v * v).sum();
    if (qlen_sq - 1.0).abs() > 0.05 {
        report.warn(
            "non_unit_orientation",
            Some(name),
            format!(
                "node orientation length is {:.5} (expected ~1.0)",
                qlen_sq.sqrt()
            ),
        );
    }

    let Some(mesh) = &node.mesh else {
        return;
    };
    if node.flags & FLAG_MESH == 0 {
        return;
    }

    report.stats.mesh_count += 1;
    let vcount = mesh.positions.len();
    let fcount = mesh.faces.len();
    report.stats.total_vertices += vcount;
    report.stats.total_faces += fcount;

    if vcount > MAX_MESH_VERTICES {
        report.error(
            "vertex_limit_exceeded",
            Some(name),
            format!("mesh has {vcount} vertices (Odyssey limit is {MAX_MESH_VERTICES})"),
        );
    }

    if mesh.render {
        let diffuse = mesh.textures[0].trim().to_ascii_lowercase();
        if !diffuse.is_empty() && diffuse != "null" {
            seen_textures.insert(diffuse);
        }
    }

    // Check finite vertex attributes.
    if let Some(vi) = mesh
        .positions
        .iter()
        .position(|p| !p.iter().all(|v| v.is_finite()))
    {
        report.error(
            "non_finite_position",
            Some(name),
            format!("vertex {vi} has non-finite position"),
        );
    }
    if let Some(vi) = mesh
        .normals
        .iter()
        .position(|n| !n.iter().all(|v| v.is_finite()))
    {
        report.error(
            "non_finite_normal",
            Some(name),
            format!("vertex {vi} has non-finite normal"),
        );
    }
    if let Some(vi) = mesh
        .uv1
        .iter()
        .position(|u| !u.iter().all(|v| v.is_finite()))
    {
        report.error(
            "non_finite_uv",
            Some(name),
            format!("vertex {vi} has non-finite UV1"),
        );
    }
    if let Some(vi) = mesh
        .uv2
        .iter()
        .position(|u| !u.iter().all(|v| v.is_finite()))
    {
        report.error(
            "non_finite_uv2",
            Some(name),
            format!("vertex {vi} has non-finite UV2"),
        );
    }

    // Check faces: bounds, degenerate triangles, and outward normal consistency.
    let mut degen_count = 0usize;
    let mut inward_faces = 0usize;
    let mut tested_normal_faces = 0usize;
    let has_normals = mesh.normals.len() == vcount;

    for (fi, face) in mesh.faces.iter().enumerate() {
        let [a, b, c] = face.vertices;
        if usize::from(a) >= vcount || usize::from(b) >= vcount || usize::from(c) >= vcount {
            report.error(
                "face_index_oob",
                Some(name),
                format!("face {fi} references vertex out of bounds ({a}, {b}, {c} >= {vcount})"),
            );
            continue;
        }
        if a == b || b == c || c == a {
            degen_count += 1;
            continue;
        }
        let pa = Vec3::from_array(mesh.positions[usize::from(a)]);
        let pb = Vec3::from_array(mesh.positions[usize::from(b)]);
        let pc = Vec3::from_array(mesh.positions[usize::from(c)]);
        let cross = (pb - pa).cross(pc - pa);
        let double_area = cross.length();
        if !double_area.is_finite() || double_area < 2e-10 {
            degen_count += 1;
            continue;
        }
        if has_normals {
            let face_n = cross / double_area;
            let avg_vn = Vec3::from_array(mesh.normals[usize::from(a)])
                + Vec3::from_array(mesh.normals[usize::from(b)])
                + Vec3::from_array(mesh.normals[usize::from(c)]);
            if avg_vn.length_squared() > 1e-8 {
                tested_normal_faces += 1;
                if avg_vn.dot(face_n) < 0.0 {
                    inward_faces += 1;
                }
            }
        }
    }

    if degen_count > 0 {
        report.stats.degenerate_faces += degen_count;
        report.warn(
            "degenerate_faces",
            Some(name),
            format!("mesh has {degen_count} zero-area or degenerate face(s)"),
        );
    }
    if tested_normal_faces >= 10 {
        let inward_ratio = inward_faces as f32 / tested_normal_faces as f32;
        if inward_ratio > 0.9 {
            report.error(
                "inward_normals",
                Some(name),
                format!(
                    "{inward_faces}/{tested_normal_faces} faces ({:.1}%) have vertex normals opposing face winding",
                    inward_ratio * 100.0
                ),
            );
        } else if inward_ratio > 0.5 {
            report.warn(
                "inward_normals",
                Some(name),
                format!(
                    "{inward_faces}/{tested_normal_faces} faces ({:.1}%) have vertex normals opposing face winding",
                    inward_ratio * 100.0
                ),
            );
        }
    }

    // Validate SKIN mesh constraints.
    if node.flags & FLAG_SKIN != 0 {
        report.stats.skin_mesh_count += 1;
        match &mesh.skin {
            None => {
                report.error(
                    "missing_skin_data",
                    Some(name),
                    "FLAG_SKIN set but skin data missing",
                );
            }
            Some(skin) => {
                let mut active_slots: BTreeSet<usize> = BTreeSet::new();
                for &slot in &skin.bone_map {
                    if slot.is_finite() && (0.0..65535.0).contains(&slot) {
                        active_slots.insert(slot as usize);
                    }
                }
                let bone_count = active_slots.len();
                report.stats.max_skin_bones = report.stats.max_skin_bones.max(bone_count);
                if bone_count > MAX_SKIN_BONES {
                    report.error(
                        "skin_bone_limit_exceeded",
                        Some(name),
                        format!(
                            "SKIN mesh uses {bone_count} unique bones (Odyssey limit is {MAX_SKIN_BONES}; use --auto-split-skin)"
                        ),
                    );
                }
                if skin.weights.len() != vcount || skin.bones.len() != vcount {
                    report.error(
                        "skin_vertex_mismatch",
                        Some(name),
                        format!(
                            "skin weights ({}) / bones ({}) do not match vertex count ({vcount})",
                            skin.weights.len(),
                            skin.bones.len()
                        ),
                    );
                } else {
                    let mut bad_weight_verts = 0usize;
                    let mut invalid_bone_verts = 0usize;
                    let mut first_bad: Option<(usize, f32)> = None;
                    for vi in 0..vcount {
                        let w = skin.weights[vi];
                        let b = skin.bones[vi];
                        let mut sum = 0.0f32;
                        let mut valid_w = true;
                        for k in 0..4 {
                            if !w[k].is_finite() || w[k] < -1e-5 {
                                valid_w = false;
                            }
                            if w[k] > 0.0 {
                                sum += w[k];
                                let slot_ok = b[k].is_finite()
                                    && b[k] >= 0.0
                                    && active_slots.contains(&(b[k] as usize));
                                if !slot_ok {
                                    invalid_bone_verts += 1;
                                }
                            }
                        }
                        if !valid_w || (sum - 1.0).abs() > 1e-3 {
                            bad_weight_verts += 1;
                            if first_bad.is_none() {
                                first_bad = Some((vi, sum));
                            }
                        }
                    }
                    if bad_weight_verts > 0 {
                        let (vi, sum) = first_bad.unwrap_or((0, 0.0));
                        report.error(
                            "skin_weight_sum",
                            Some(name),
                            format!(
                                "{bad_weight_verts} vertex/vertices have invalid or unnormalized bone weights (first: v{vi} sum={sum:.5})"
                            ),
                        );
                    }
                    if invalid_bone_verts > 0 {
                        report.error(
                            "skin_invalid_bone_slot",
                            Some(name),
                            format!(
                                "{invalid_bone_verts} weighted vertex influence(s) reference an unmapped bone slot"
                            ),
                        );
                    }
                }
            }
        }
    }

    // Validate DANGLYMESH constraints.
    if node.flags & FLAG_DANGLY != 0 {
        report.stats.dangly_mesh_count += 1;
        report.stats.total_dangly_vertices += vcount;
        match &mesh.dangly {
            None => {
                report.error(
                    "missing_dangly_data",
                    Some(name),
                    "FLAG_DANGLY set but dangly data missing",
                );
            }
            Some(dangly) => {
                if !dangly.displacement.is_finite()
                    || !dangly.tightness.is_finite()
                    || !dangly.period.is_finite()
                {
                    report.error(
                        "non_finite_dangly_params",
                        Some(name),
                        "dangly displacement/tightness/period contains NaN/Inf",
                    );
                }
                if dangly.constraints.len() != vcount {
                    report.error(
                        "dangly_constraint_count",
                        Some(name),
                        format!(
                            "dangly constraints ({}) != vertex count ({vcount})",
                            dangly.constraints.len()
                        ),
                    );
                }
                if dangly.positions.len() != vcount {
                    report.error(
                        "dangly_position_count",
                        Some(name),
                        format!(
                            "dangly rest positions ({}) != vertex count ({vcount})",
                            dangly.positions.len()
                        ),
                    );
                }
                if let Some((vi, &c)) = dangly
                    .constraints
                    .iter()
                    .enumerate()
                    .find(|(_, c)| !c.is_finite() || !(0.0..=255.0).contains(*c))
                {
                    report.error(
                        "dangly_constraint_range",
                        Some(name),
                        format!("dangly vertex {vi} constraint {c} outside 0..=255"),
                    );
                }
            }
        }
    }
}

fn check_against_reference(
    candidate: &Model,
    cand_ir: &ModelIr,
    reference: &Model,
    ref_ir: &ModelIr,
    options: &CheckOptions,
    report: &mut CheckReport,
) {
    if candidate.classification != reference.classification {
        report.error(
            "classification_mismatch",
            None,
            format!(
                "classification {} != reference {}",
                candidate.classification, reference.classification
            ),
        );
    }
    let cand_super = candidate.supermodel.as_deref().map(str::to_ascii_lowercase);
    let ref_super = reference.supermodel.as_deref().map(str::to_ascii_lowercase);
    if cand_super != ref_super {
        report.error(
            "supermodel_mismatch",
            None,
            format!("supermodel {cand_super:?} != reference {ref_super:?}"),
        );
    }

    // Build case-insensitive world rest position lookup for candidate nodes.
    let mut cand_world_by_name: BTreeMap<String, [f32; 3]> = BTreeMap::new();
    for node in &cand_ir.nodes {
        let key = node.name.to_ascii_lowercase();
        let pos = [node.world[0][3], node.world[1][3], node.world[2][3]];
        cand_world_by_name.entry(key).or_insert(pos);
    }

    // Identify reference bone nodes (all non-mesh nodes + all nodes referenced by any skin).
    let ref_nodes = reference.nodes();
    let mut ref_bone_names: BTreeSet<String> = BTreeSet::new();
    for node in &ref_nodes {
        let lower = node.name.to_ascii_lowercase();
        if node.mesh.is_none() {
            ref_bone_names.insert(lower);
        }
        if let Some(skin) = node.mesh.as_ref().and_then(|m| m.skin.as_ref()) {
            for (idx, &slot) in skin.bone_map.iter().enumerate() {
                if slot.is_finite()
                    && (0.0..65535.0).contains(&slot)
                    && let Some(bone_node) = ref_nodes.get(idx)
                {
                    ref_bone_names.insert(bone_node.name.to_ascii_lowercase());
                }
            }
        }
    }

    // Required hook nodes present in reference must exist in candidate.
    for &hook in HOOK_NODES {
        if ref_ir.node_index(hook).is_some() && !cand_world_by_name.contains_key(hook) {
            report.error(
                "missing_hook_node",
                Some(hook),
                format!("required hook node {hook:?} present in reference is missing"),
            );
        }
    }

    // Bone drift check in world rest space.
    for ref_node in &ref_ir.nodes {
        let key = ref_node.name.to_ascii_lowercase();
        if !ref_bone_names.contains(&key) {
            continue;
        }
        // Root node name may differ between renamed replacement and reference; match root by index 0.
        let cand_pos = if ref_node.parent.is_none() {
            cand_ir
                .nodes
                .first()
                .map(|n| [n.world[0][3], n.world[1][3], n.world[2][3]])
        } else {
            cand_world_by_name.get(&key).copied()
        };
        let Some(cand_pos) = cand_pos else {
            if options.mode == CheckMode::Roundtrip {
                report.error(
                    "missing_node",
                    Some(&ref_node.name),
                    "node present in reference is missing in candidate",
                );
            }
            continue;
        };
        let ref_pos = [
            ref_node.world[0][3],
            ref_node.world[1][3],
            ref_node.world[2][3],
        ];
        let drift_m = (Vec3::from_array(cand_pos) - Vec3::from_array(ref_pos)).length();
        let drift_mm = drift_m * 1000.0;
        if drift_mm > report.stats.max_bone_drift_mm {
            report.stats.max_bone_drift_mm = drift_mm;
        }
        if !options.allow_bone_drift {
            if drift_m > BONE_DRIFT_FAIL_M {
                report.error(
                    "bone_drift",
                    Some(&ref_node.name),
                    format!(
                        "bone drifted {drift_mm:.4} mm in world rest space (limit {:.2} mm)",
                        BONE_DRIFT_FAIL_M * 1000.0
                    ),
                );
            } else if drift_m > BONE_DRIFT_WARN_M {
                report.warn(
                    "bone_drift",
                    Some(&ref_node.name),
                    format!(
                        "bone drifted {drift_mm:.4} mm in world rest space (warn {:.2} mm)",
                        BONE_DRIFT_WARN_M * 1000.0
                    ),
                );
            }
        }
    }

    // Strict roundtrip checks.
    if options.mode == CheckMode::Roundtrip {
        let cand_nodes = candidate.nodes();
        if cand_nodes.len() != ref_nodes.len() {
            report.error(
                "node_count_mismatch",
                None,
                format!(
                    "node count {} != reference {}",
                    cand_nodes.len(),
                    ref_nodes.len()
                ),
            );
        } else {
            for (cn, rn) in cand_nodes.iter().zip(&ref_nodes) {
                if !cn.name.eq_ignore_ascii_case(&rn.name) {
                    report.error(
                        "node_name_mismatch",
                        Some(&cn.name),
                        format!("node {:?} != reference {:?}", cn.name, rn.name),
                    );
                }
                if cn.flags != rn.flags {
                    report.error(
                        "node_flags_mismatch",
                        Some(&cn.name),
                        format!("flags {:#06x} != reference {:#06x}", cn.flags, rn.flags),
                    );
                }
                match (&cn.mesh, &rn.mesh) {
                    (Some(cm), Some(rm)) => {
                        if cm.positions.len() != rm.positions.len()
                            || cm.faces.len() != rm.faces.len()
                        {
                            report.error(
                                "mesh_topology_mismatch",
                                Some(&cn.name),
                                format!(
                                    "mesh has {}v/{}f != reference {}v/{}f",
                                    cm.positions.len(),
                                    cm.faces.len(),
                                    rm.positions.len(),
                                    rm.faces.len()
                                ),
                            );
                        }
                    }
                    (None, None) => {}
                    _ => {
                        report.error(
                            "mesh_presence_mismatch",
                            Some(&cn.name),
                            "mesh presence differs from reference",
                        );
                    }
                }
            }
        }

        if candidate.animations.len() != reference.animations.len() {
            report.error(
                "animation_count_mismatch",
                None,
                format!(
                    "animation count {} != reference {}",
                    candidate.animations.len(),
                    reference.animations.len()
                ),
            );
        } else {
            for (ca, ra) in candidate.animations.iter().zip(&reference.animations) {
                if !ca.name.eq_ignore_ascii_case(&ra.name) {
                    report.error(
                        "animation_name_mismatch",
                        None,
                        format!("animation {:?} != reference {:?}", ca.name, ra.name),
                    );
                }
                if (ca.length - ra.length).abs() > 1e-4 {
                    report.error(
                        "animation_length_mismatch",
                        None,
                        format!(
                            "animation {:?} length {} != reference {}",
                            ca.name, ca.length, ra.length
                        ),
                    );
                }
                if ca.events.len() != ra.events.len() {
                    report.error(
                        "animation_events_mismatch",
                        None,
                        format!(
                            "animation {:?} has {} events != reference {}",
                            ca.name,
                            ca.events.len(),
                            ra.events.len()
                        ),
                    );
                }
            }
        }
    }
}
