//! Minimal glTF 2.0 `.glb` serializer tailored for `odyssey_mdl::pack_file`.
//!
//! Builds a valid glTF 2.0 binary directly from a reference `fmt_odyssey::mdl::Model`
//! skeleton (preserving exact node names, parent hierarchy, and glTF Y-up rest transforms),
//! attaches generated meshes/skins/dangly constraints, and intentionally omits
//! `inverseBindMatrices` so `odyssey_mdl::pack_file --preserve-skeleton` derives exact
//! bind poses from the reference skeleton (`0.0000 mm` bone drift).

use std::collections::HashMap;
use std::path::Path;

use fmt_odyssey::mdl::Model;
use glam::{DMat4, Mat4, Quat, Vec3};
use odyssey_mdl::coord::{kotor_to_gltf_vec3, kotor_trs_mat4, kotor_wxyz_to_gltf_xyzw};
use serde_json::{Value, json};

/// A generated mesh ready to be placed onto a node in the output `.glb`.
#[derive(Debug, Clone)]
pub struct GeneratedMesh {
    /// Target node name (either an existing node in the reference skeleton, or a new child).
    pub node_name: String,
    /// Optional parent node name when adding a brand-new node (e.g., `haircap` under `head_g`).
    pub parent_if_new: Option<String>,
    /// Material / texture bitmap stem (`<= 16` chars).
    pub material_name: String,
    /// Positions in glTF Y-up world space (metres); converted to node-local automatically!
    pub positions_world: Vec<[f32; 3]>,
    /// Smooth normals in glTF Y-up world space.
    pub normals_world: Vec<[f32; 3]>,
    /// Top-left glTF UVs (`TEXCOORD_0`).
    pub uvs: Vec<[f32; 2]>,
    /// Triangle indices.
    pub triangles: Vec<[u32; 3]>,
    /// Optional bone names (`skin` joints; every name must exist in the reference skeleton).
    pub skin_bones: Vec<String>,
    /// Per-vertex 4 joint slots (indices into `skin_bones`).
    pub skin_joints: Vec<[u8; 4]>,
    /// Per-vertex 4 normalized bone weights (`sum == 1.0`).
    pub skin_weights: Vec<[f32; 4]>,
    /// Optional Odyssey dangly constraints (`0.0` pinned .. `255.0`) written to `_KOTOR_CONSTRAINT`.
    pub dangly_constraints: Vec<f32>,
}

/// Flattens a `fmt_odyssey::mdl::Model` node tree in pre-order as `(node, parent_index)`.
fn flatten_model_nodes(model: &Model) -> Vec<(&fmt_odyssey::mdl::Node, Option<usize>)> {
    fn walk<'a>(
        node: &'a fmt_odyssey::mdl::Node,
        parent: Option<usize>,
        out: &mut Vec<(&'a fmt_odyssey::mdl::Node, Option<usize>)>,
    ) {
        let idx = out.len();
        out.push((node, parent));
        for child in &node.children {
            walk(child, Some(idx), out);
        }
    }
    let mut out = Vec::new();
    walk(&model.root, None, &mut out);
    out
}

/// Computes world `Mat4` in glTF Y-up space for every node of a parsed KOTOR `Model`.
pub fn reference_world_mats_gltf(model: &Model) -> HashMap<String, Mat4> {
    let nodes = flatten_model_nodes(model);
    let mut world_kotor = vec![DMat4::IDENTITY; nodes.len()];
    let conv = odyssey_mdl::coord::kotor_to_gltf_mat4();
    let conv_inv = odyssey_mdl::coord::gltf_to_kotor_mat4();
    let mut map = HashMap::with_capacity(nodes.len());
    for (i, &(n, parent)) in nodes.iter().enumerate() {
        let local = kotor_trs_mat4(n.position, n.orientation);
        let mk = match parent {
            Some(p) => world_kotor[p] * local,
            None => local,
        };
        world_kotor[i] = mk;
        let mg = conv * mk * conv_inv;
        map.insert(n.name.to_ascii_lowercase(), mg.as_mat4());
    }
    map
}

/// Computes smooth area-weighted vertex normals in 3D space.
pub fn compute_vertex_normals(positions: &[[f32; 3]], triangles: &[[u32; 3]]) -> Vec<[f32; 3]> {
    let mut acc = vec![Vec3::ZERO; positions.len()];
    for &[a, b, c] in triangles {
        let (ia, ib, ic) = (a as usize, b as usize, c as usize);
        if ia >= positions.len() || ib >= positions.len() || ic >= positions.len() {
            continue;
        }
        let p0 = Vec3::from_array(positions[ia]);
        let p1 = Vec3::from_array(positions[ib]);
        let p2 = Vec3::from_array(positions[ic]);
        let fnrm = (p1 - p0).cross(p2 - p0);
        acc[ia] += fnrm;
        acc[ib] += fnrm;
        acc[ic] += fnrm;
    }
    acc.into_iter()
        .map(|n| n.normalize_or(Vec3::Y).to_array())
        .collect()
}

/// Builds a glTF 2.0 `.glb` containing the reference skeleton nodes + `meshes` and writes it to `out_path`.
pub fn write_glb_from_reference(
    reference: &Model,
    meshes: &[GeneratedMesh],
    out_path: &Path,
) -> Result<(), String> {
    let bytes = build_glb_bytes(reference, meshes)?;
    odyssey_mdl::write_file_atomic(out_path, &bytes)
}

/// Builds a glTF 2.0 `.glb` in memory from `reference` skeleton + `meshes`.
pub fn build_glb_bytes(reference: &Model, meshes: &[GeneratedMesh]) -> Result<Vec<u8>, String> {
    let ref_nodes = flatten_model_nodes(reference);
    let world_gltf = reference_world_mats_gltf(reference);

    let mut gltf_nodes: Vec<Value> = Vec::with_capacity(ref_nodes.len() + meshes.len());
    let mut node_by_lower: HashMap<String, usize> = HashMap::with_capacity(ref_nodes.len());
    let mut children_map: Vec<Vec<usize>> = vec![Vec::new(); ref_nodes.len()];
    let mut roots: Vec<usize> = Vec::new();

    for (i, &(n, parent)) in ref_nodes.iter().enumerate() {
        node_by_lower.insert(n.name.to_ascii_lowercase(), i);
        match parent {
            Some(p) if p < ref_nodes.len() && p != i => {
                children_map[p].push(i);
            }
            _ => roots.push(i),
        }
    }

    for (i, &(n, _)) in ref_nodes.iter().enumerate() {
        let t = kotor_to_gltf_vec3(n.position);
        let q = kotor_wxyz_to_gltf_xyzw(n.orientation);
        let mut obj = serde_json::Map::new();
        obj.insert("name".into(), json!(n.name));
        if t.iter().any(|&v| v.abs() > 1e-7) {
            obj.insert("translation".into(), json!(t));
        }
        let qn = Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize();
        if (qn.w - 1.0).abs() > 1e-6 || qn.x.abs() > 1e-6 || qn.y.abs() > 1e-6 || qn.z.abs() > 1e-6
        {
            obj.insert("rotation".into(), json!([qn.x, qn.y, qn.z, qn.w]));
        }
        if !children_map[i].is_empty() {
            obj.insert("children".into(), json!(children_map[i]));
        }
        gltf_nodes.push(Value::Object(obj));
    }

    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut gltf_meshes: Vec<Value> = Vec::new();
    let mut gltf_skins: Vec<Value> = Vec::new();
    let mut gltf_materials: Vec<Value> = Vec::new();
    let mut mat_by_name: HashMap<String, usize> = HashMap::new();

    let mut ensure_mat = |name: &str| -> usize {
        let key = name.to_ascii_lowercase();
        if let Some(&idx) = mat_by_name.get(&key) {
            return idx;
        }
        let idx = gltf_materials.len();
        gltf_materials.push(json!({
            "name": name,
            "pbrMetallicRoughness": {
                "metallicFactor": 0.0,
                "roughnessFactor": 0.8
            }
        }));
        mat_by_name.insert(key, idx);
        idx
    };

    let mut push_accessor = |raw: &[u8],
                             count: usize,
                             comp_type: u32,
                             acc_type: &str,
                             target: Option<u32>,
                             minmax: Option<([f32; 3], [f32; 3])>|
     -> usize {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let bo = bin.len();
        bin.extend_from_slice(raw);
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let bv_idx = buffer_views.len();
        let mut bv = serde_json::Map::new();
        bv.insert("buffer".into(), json!(0));
        bv.insert("byteOffset".into(), json!(bo));
        bv.insert("byteLength".into(), json!(raw.len()));
        if let Some(tgt) = target {
            bv.insert("target".into(), json!(tgt));
        }
        buffer_views.push(Value::Object(bv));

        let acc_idx = accessors.len();
        let mut acc = serde_json::Map::new();
        acc.insert("bufferView".into(), json!(bv_idx));
        acc.insert("componentType".into(), json!(comp_type));
        acc.insert("count".into(), json!(count));
        acc.insert("type".into(), json!(acc_type));
        if let Some((mn, mx)) = minmax {
            acc.insert("min".into(), json!(mn));
            acc.insert("max".into(), json!(mx));
        }
        accessors.push(Value::Object(acc));
        acc_idx
    };

    for m in meshes {
        if m.positions_world.is_empty() || m.triangles.is_empty() {
            continue;
        }
        let key = m.node_name.to_ascii_lowercase();
        let (node_idx, node_world) = if let Some(&existing) = node_by_lower.get(&key) {
            let mw = world_gltf.get(&key).copied().unwrap_or(Mat4::IDENTITY);
            (existing, mw)
        } else {
            let parent_key = m
                .parent_if_new
                .as_deref()
                .unwrap_or(&reference.name)
                .to_ascii_lowercase();
            let parent_idx = *node_by_lower.get(&parent_key).ok_or_else(|| {
                format!(
                    "new mesh {} parent {parent_key:?} not in reference",
                    m.node_name
                )
            })?;
            let pw = world_gltf
                .get(&parent_key)
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            let new_idx = gltf_nodes.len();
            gltf_nodes.push(json!({ "name": m.node_name }));
            if let Some(obj) = gltf_nodes[parent_idx].as_object_mut() {
                let kids = obj
                    .entry("children")
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .ok_or("node children not array")?;
                kids.push(json!(new_idx));
            }
            node_by_lower.insert(key, new_idx);
            (new_idx, pw)
        };

        let inv_world = node_world.inverse();
        let mut pos_raw = Vec::with_capacity(m.positions_world.len() * 12);
        let mut norm_raw = Vec::with_capacity(m.normals_world.len() * 12);
        let mut uv_raw = Vec::with_capacity(m.uvs.len() * 8);
        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];

        for (i, pos_w) in m.positions_world.iter().enumerate() {
            let pl = inv_world
                .transform_point3(Vec3::from_array(*pos_w))
                .to_array();
            for k in 0..3 {
                mn[k] = mn[k].min(pl[k]);
                mx[k] = mx[k].max(pl[k]);
                pos_raw.extend_from_slice(&pl[k].to_le_bytes());
            }
            let nw = m.normals_world.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
            let nl = inv_world
                .transform_vector3(Vec3::from_array(nw))
                .normalize_or(Vec3::Y)
                .to_array();
            for c in nl {
                norm_raw.extend_from_slice(&c.to_le_bytes());
            }
            let uv = m.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
            uv_raw.extend_from_slice(&uv[0].to_le_bytes());
            uv_raw.extend_from_slice(&uv[1].to_le_bytes());
        }

        let pos_acc = push_accessor(
            &pos_raw,
            m.positions_world.len(),
            5126,
            "VEC3",
            Some(34962),
            Some((mn, mx)),
        );
        let norm_acc = push_accessor(
            &norm_raw,
            m.positions_world.len(),
            5126,
            "VEC3",
            Some(34962),
            None,
        );
        let uv_acc = push_accessor(
            &uv_raw,
            m.positions_world.len(),
            5126,
            "VEC2",
            Some(34962),
            None,
        );

        let mut attrs = serde_json::Map::new();
        attrs.insert("POSITION".into(), json!(pos_acc));
        attrs.insert("NORMAL".into(), json!(norm_acc));
        attrs.insert("TEXCOORD_0".into(), json!(uv_acc));

        let mut skin_idx = None;
        if !m.skin_bones.is_empty() && m.skin_joints.len() == m.positions_world.len() {
            let mut joint_nodes = Vec::with_capacity(m.skin_bones.len());
            for bn in &m.skin_bones {
                let &ji = node_by_lower.get(&bn.to_ascii_lowercase()).ok_or_else(|| {
                    format!(
                        "skin bone {bn:?} on mesh {} not found in reference skeleton",
                        m.node_name
                    )
                })?;
                joint_nodes.push(ji);
            }
            let mut j_raw = Vec::with_capacity(m.skin_joints.len() * 4);
            let mut w_raw = Vec::with_capacity(m.skin_weights.len() * 16);
            for j in &m.skin_joints {
                j_raw.extend_from_slice(j);
            }
            for w in &m.skin_weights {
                for c in w {
                    w_raw.extend_from_slice(&c.to_le_bytes());
                }
            }
            let j_acc = push_accessor(&j_raw, m.skin_joints.len(), 5121, "VEC4", Some(34962), None);
            let w_acc = push_accessor(
                &w_raw,
                m.skin_weights.len(),
                5126,
                "VEC4",
                Some(34962),
                None,
            );
            attrs.insert("JOINTS_0".into(), json!(j_acc));
            attrs.insert("WEIGHTS_0".into(), json!(w_acc));

            // Intentionally omit `inverseBindMatrices` so `odyssey_mdl::pack_file --preserve-skeleton`
            // binds cleanly to the reference skeleton!
            let sidx = gltf_skins.len();
            gltf_skins.push(json!({
                "name": format!("skin_{}", m.node_name),
                "joints": joint_nodes,
            }));
            skin_idx = Some(sidx);
        }

        if m.dangly_constraints.len() == m.positions_world.len() {
            let mut c_raw = Vec::with_capacity(m.dangly_constraints.len() * 4);
            // glTF `_KOTOR_CONSTRAINT` uses normalized `0.0..=1.0` (`odyssey_mdl::pack` multiplies by 255.0).
            for &c in &m.dangly_constraints {
                let norm = (c / 255.0).clamp(0.0, 1.0);
                c_raw.extend_from_slice(&norm.to_le_bytes());
            }
            let c_acc = push_accessor(
                &c_raw,
                m.dangly_constraints.len(),
                5126,
                "SCALAR",
                Some(34962),
                None,
            );
            attrs.insert("_KOTOR_CONSTRAINT".into(), json!(c_acc));
        }

        let idx_count = m.triangles.len() * 3;
        let idx_acc = if m.positions_world.len() <= u16::MAX as usize {
            let mut i_raw = Vec::with_capacity(idx_count * 2);
            for &[a, b, c] in &m.triangles {
                i_raw.extend_from_slice(&(a as u16).to_le_bytes());
                i_raw.extend_from_slice(&(b as u16).to_le_bytes());
                i_raw.extend_from_slice(&(c as u16).to_le_bytes());
            }
            push_accessor(&i_raw, idx_count, 5123, "SCALAR", Some(34963), None)
        } else {
            let mut i_raw = Vec::with_capacity(idx_count * 4);
            for &[a, b, c] in &m.triangles {
                i_raw.extend_from_slice(&a.to_le_bytes());
                i_raw.extend_from_slice(&b.to_le_bytes());
                i_raw.extend_from_slice(&c.to_le_bytes());
            }
            push_accessor(&i_raw, idx_count, 5125, "SCALAR", Some(34963), None)
        };

        let mat_idx = ensure_mat(&m.material_name);
        let mesh_idx = gltf_meshes.len();
        gltf_meshes.push(json!({
            "name": m.node_name,
            "primitives": [{
                "attributes": Value::Object(attrs),
                "indices": idx_acc,
                "material": mat_idx
            }]
        }));

        if let Some(obj) = gltf_nodes[node_idx].as_object_mut() {
            obj.insert("mesh".into(), json!(mesh_idx));
            if let Some(si) = skin_idx {
                obj.insert("skin".into(), json!(si));
            }
        }
    }

    let root = json!({
        "asset": { "version": "2.0", "generator": "kjk character_gen" },
        "scene": 0,
        "scenes": [{ "nodes": roots }],
        "nodes": gltf_nodes,
        "meshes": gltf_meshes,
        "skins": gltf_skins,
        "materials": gltf_materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{ "byteLength": bin.len() }]
    });

    let mut json_bytes = serde_json::to_vec(&root).map_err(|e| format!("serializing glTF: {e}"))?;
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    Ok(out)
}
