//! Binary MDL/MDX serializer for Odyssey (KOTOR 1 PC and TSL PC) models.
//!
//! Mirrors [`crate::mdl::Model::parse`] in pure Rust without any filesystem or
//! engine dependencies. Produces K1 PC or TSL PC binary `.mdl` + `.mdx` pairs
//! compatible with both `kjk` and the retail KOTOR 1 / KOTOR 2 executables.

use std::collections::{BTreeMap, HashMap};

use crate::FormatError;
use crate::mdl::{
    AabbNode, Animation, CONTROLLER_ORIENTATION, Controller, Emitter, FLAG_AABB, FLAG_ANIM,
    FLAG_DANGLY, FLAG_EMITTER, FLAG_LIGHT, FLAG_MESH, FLAG_REFERENCE, FLAG_SABER, FLAG_SKIN, Face,
    Light, Mesh, Model, Node, Reference,
};

const FORMAT: &str = "MDL";
const FILE_HEADER_LEN: usize = 12;
const GEOMETRY_HEADER_LEN: usize = 80;
const MODEL_HEADER_LEN: usize = 116;
const ANIM_HEADER_EXTRA_LEN: usize = 56;
const NODE_HEADER_LEN: usize = 80;
const LIGHT_HEADER_LEN: usize = 92;
const EMITTER_HEADER_LEN: usize = 224;
const REFERENCE_HEADER_LEN: usize = 36;
const MESH_HEADER_K1_LEN: usize = 332;
const MESH_HEADER_TSL_LEN: usize = 340;
const SKIN_HEADER_LEN: usize = 100;
const ANIM_MESH_HEADER_LEN: usize = 56;
const DANGLY_HEADER_LEN: usize = 28;
const AABB_HEADER_LEN: usize = 4;
const AABB_NODE_LEN: usize = 40;
const SABER_HEADER_LEN: usize = 20;
const FACE_LEN: usize = 32;
const EVENT_LEN: usize = 36;
const CONTROLLER_KEY_LEN: usize = 16;

const GEOM_TYPE_MODEL: u8 = 2;
const GEOM_TYPE_ANIMATION: u8 = 5;
const BEZIER_BIT: u8 = 16;

const MDX_FLAG_VERTEX: u32 = 0x0001;
const MDX_FLAG_TEX0: u32 = 0x0002;
const MDX_FLAG_TEX1: u32 = 0x0004;
const MDX_FLAG_NORMAL: u32 = 0x0020;
const MDX_FLAG_TANGENT1: u32 = 0x0080;

const TSL_MARKS: [u32; 2] = [4_285_200, 4_285_872];

/// Target game binary layout for `.mdl`/`.mdx` output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameTarget {
    Kotor1,
    Kotor2,
}

impl GameTarget {
    /// Detects K1 vs TSL from the geometry header mark in an existing binary `.mdl`.
    pub fn detect(mdl: &[u8]) -> GameTarget {
        let mark = mdl
            .get(FILE_HEADER_LEN..FILE_HEADER_LEN + 4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
        match mark {
            Some(m) if TSL_MARKS.contains(&m) => GameTarget::Kotor2,
            _ => GameTarget::Kotor1,
        }
    }

    fn model_fn_ptrs(self) -> (u32, u32) {
        match self {
            GameTarget::Kotor1 => (4_273_776, 4_216_096),
            GameTarget::Kotor2 => (4_285_200, 4_216_320),
        }
    }

    fn anim_fn_ptrs(self) -> (u32, u32) {
        match self {
            GameTarget::Kotor1 => (4_273_392, 4_451_552),
            GameTarget::Kotor2 => (4_284_816, 4_522_928),
        }
    }

    fn mesh_fn_ptrs(self, flags: u16) -> (u32, u32) {
        if flags & FLAG_SKIN != 0 {
            match self {
                GameTarget::Kotor1 => (4_216_592, 4_216_608),
                GameTarget::Kotor2 => (4_216_816, 4_216_832),
            }
        } else if flags & FLAG_DANGLY != 0 {
            match self {
                GameTarget::Kotor1 => (4_216_640, 4_216_624),
                GameTarget::Kotor2 => (4_216_864, 4_216_848),
            }
        } else {
            match self {
                GameTarget::Kotor1 => (4_216_656, 4_216_672),
                GameTarget::Kotor2 => (4_216_880, 4_216_896),
            }
        }
    }

    fn mesh_header_len(self) -> usize {
        match self {
            GameTarget::Kotor1 => MESH_HEADER_K1_LEN,
            GameTarget::Kotor2 => MESH_HEADER_TSL_LEN,
        }
    }
}

/// How face-to-face adjacency indices are populated when serializing meshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdjacencyMode {
    /// Keep the `face.adjacent` values stored on [`Face`].
    Preserve,
    /// Recompute edge adjacency in `O(N log N)` time from face vertex indices.
    Compute,
    /// Compute adjacency only if every face currently has `[0xFFFF; 3]`.
    ComputeIfMissing,
}

/// Options controlling binary MDL/MDX serialization.
#[derive(Debug, Clone)]
pub struct WriteOptions {
    pub game: GameTarget,
    pub adjacency: AdjacencyMode,
    /// Recompute each face's unit normal and plane distance from vertex positions.
    pub recompute_face_planes: bool,
    /// Recompute per-mesh and model bounding boxes and radii from vertices.
    pub recompute_bounds: bool,
    /// Optional per-mesh (keyed by lowercase node name) tangent-space frames
    /// `[bitangent, tangent, normal]` per vertex to emit into MDX channel `tangent1`.
    pub tangent_basis: BTreeMap<String, Vec<[[f32; 3]; 3]>>,
}

impl WriteOptions {
    pub fn for_game(game: GameTarget) -> Self {
        Self {
            game,
            adjacency: AdjacencyMode::ComputeIfMissing,
            recompute_face_planes: false,
            recompute_bounds: false,
            tangent_basis: BTreeMap::new(),
        }
    }
}

fn unsupported(what: String) -> FormatError {
    FormatError::Unsupported {
        format: FORMAT,
        what,
    }
}

/// Computes `O(N log N)` edge-to-face adjacency for a triangle mesh.
///
/// Each face `f` has three edges `(v0, v1)`, `(v1, v2)`, `(v2, v0)`. Two faces
/// sharing an undirected edge are linked in their corresponding `adjacent[edge]`
/// slots. Boundary edges (and neighbor indices `>= u16::MAX`) receive `0xFFFF`.
pub fn compute_face_adjacency(faces: &[Face]) -> Vec<[u16; 3]> {
    let mut adj = vec![[u16::MAX; 3]; faces.len()];
    if faces.is_empty() {
        return adj;
    }

    // Key: (min_v, max_v), value: (directed_forward, face_idx, edge_idx)
    let mut edges: Vec<((u16, u16), bool, u32, u8)> = Vec::with_capacity(faces.len() * 3);
    for (fi, face) in faces.iter().enumerate() {
        let [v0, v1, v2] = face.vertices;
        let fi = fi as u32;
        for (ei, (a, b)) in [(0u8, (v0, v1)), (1u8, (v1, v2)), (2u8, (v2, v0))] {
            if a == b {
                continue;
            }
            let (key, forward) = if a < b {
                ((a, b), true)
            } else {
                ((b, a), false)
            };
            edges.push((key, forward, fi, ei));
        }
    }

    edges.sort_unstable_by_key(|&(key, forward, fi, ei)| (key, forward, fi, ei));

    let mut i = 0;
    while i < edges.len() {
        let key = edges[i].0;
        let mut j = i + 1;
        while j < edges.len() && edges[j].0 == key {
            j += 1;
        }
        let run = &edges[i..j];
        if run.len() == 2 {
            let (_, _, f0, e0) = run[0];
            let (_, _, f1, e1) = run[1];
            if f0 != f1 {
                if f1 < u32::from(u16::MAX) {
                    adj[f0 as usize][e0 as usize] = f1 as u16;
                }
                if f0 < u32::from(u16::MAX) {
                    adj[f1 as usize][e1 as usize] = f0 as u16;
                }
            }
        } else if run.len() > 2 {
            // Non-manifold edge: pair opposite-direction half-edges first, then any remaining distinct faces.
            let mut used = vec![false; run.len()];
            for a in 0..run.len() {
                if used[a] {
                    continue;
                }
                let (_, dir_a, fa, ea) = run[a];
                let partner = (a + 1..run.len())
                    .find(|&b| !used[b] && run[b].2 != fa && run[b].1 != dir_a)
                    .or_else(|| (a + 1..run.len()).find(|&b| !used[b] && run[b].2 != fa));
                if let Some(b) = partner {
                    used[a] = true;
                    used[b] = true;
                    let (_, _, fb, eb) = run[b];
                    if fb < u32::from(u16::MAX) {
                        adj[fa as usize][ea as usize] = fb as u16;
                    }
                    if fa < u32::from(u16::MAX) {
                        adj[fb as usize][eb as usize] = fa as u16;
                    }
                }
            }
        }
        i = j;
    }

    adj
}

/// Computes the Odyssey inverted mesh counter for the `mesh_index`-th mesh (0-based).
///
/// Retail Odyssey counts backwards in blocks of 100 (`0` for the first mesh, then
/// `99, 98, ..., 1, 100, 199, ...` when 1-indexed; matching the engine's counter table).
pub fn inverted_mesh_counter(mesh_index: u32) -> u32 {
    if mesh_index == 0 {
        return 0;
    }
    let count = mesh_index;
    let block = (count - 1) / 100;
    let rem = count % 100;
    if rem == 0 {
        (block + 1) * 100
    } else {
        block * 100 + (100 - rem)
    }
}

/// Serializes `model` to a binary `(mdl, mdx)` byte pair according to `options`.
pub fn write_model(
    model: &Model,
    options: &WriteOptions,
) -> Result<(Vec<u8>, Vec<u8>), FormatError> {
    validate_ascii_field(&model.name, 31, "model name")?;
    if let Some(supermodel) = &model.supermodel {
        validate_ascii_field(supermodel, 31, "supermodel name")?;
    }

    let mut w = Writer::new(options);

    // Reserve geometry header (80) + model header (116).
    w.data.resize(GEOMETRY_HEADER_LEN + MODEL_HEADER_LEN, 0);

    // Collect every node name across the model tree and all animation trees.
    let mut name_list: Vec<String> = Vec::new();
    let mut name_map: HashMap<String, u16> = HashMap::new();
    let mut register_name = |raw: &str| -> Result<(), FormatError> {
        validate_ascii_field(raw, 63, "node name")?;
        let key = raw.to_ascii_lowercase();
        if let std::collections::hash_map::Entry::Vacant(entry) = name_map.entry(key) {
            let idx = u16::try_from(name_list.len())
                .map_err(|_| unsupported("more than 65,535 unique node names".into()))?;
            entry.insert(idx);
            name_list.push(raw.to_string());
        }
        Ok(())
    };
    collect_node_names(&model.root, &mut register_name)?;
    for anim in &model.animations {
        validate_ascii_field(&anim.name, 31, "animation name")?;
        validate_ascii_field(&anim.root_name, 31, "animation root name")?;
        collect_node_names(&anim.root, &mut register_name)?;
    }

    // Write name offset table right after the model header.
    let name_table_at = w.data.len();
    w.data.resize(name_table_at + name_list.len() * 4, 0);
    for (i, name) in name_list.iter().enumerate() {
        let str_at = w.data.len();
        w.data.extend_from_slice(name.as_bytes());
        w.data.push(0);
        w.put_u32(name_table_at + i * 4, str_at as u32);
    }
    w.align4();

    // Collect model node numbers in depth-first order for skin `bone_node_serial`.
    let mut model_node_numbers = Vec::new();
    collect_node_numbers(&model.root, &mut model_node_numbers);
    let model_node_count = model_node_numbers.len();
    w.model_node_numbers = model_node_numbers;
    w.name_map = name_map;

    // Write model node tree (root_header_offset = 0).
    let mut anim_root_offset: Option<u32> = None;
    let root_offset = w.write_node(&model.root, 0, 0, &mut anim_root_offset)?;
    let anim_root_offset = anim_root_offset.unwrap_or(root_offset);

    // Write animations.
    let mut anim_offsets = Vec::with_capacity(model.animations.len());
    for anim in &model.animations {
        let offset = w.write_animation(anim)?;
        anim_offsets.push(offset);
    }
    let anim_array_at = if anim_offsets.is_empty() {
        0
    } else {
        w.align4();
        let at = w.data.len();
        for &off in &anim_offsets {
            w.data.extend_from_slice(&off.to_le_bytes());
        }
        at
    };

    // Compute model bounds & radius if requested.
    let (bounding_box, radius) = if options.recompute_bounds {
        compute_model_bounds(&model.root)
    } else {
        (model.bounding_box, model.radius)
    };

    // Fill Geometry Header (offsets 0..80).
    let (fn1, fn2) = options.game.model_fn_ptrs();
    w.put_u32(0, fn1);
    w.put_u32(4, fn2);
    w.put_text(8, 32, &model.name);
    w.put_u32(40, root_offset);
    w.put_u32(44, model_node_count as u32);
    w.data[76] = GEOM_TYPE_MODEL;

    // Fill Model Header (offsets 80..196).
    let mh = GEOMETRY_HEADER_LEN;
    w.data[mh] = model.classification;
    w.data[mh + 1] = model.subclassification;
    w.data[mh + 3] = u8::from(model.affected_by_fog);
    w.put_array(mh + 8, anim_array_at as u32, anim_offsets.len() as u32);
    for (i, &v) in bounding_box.iter().enumerate() {
        w.put_f32(mh + 24 + i * 4, v);
    }
    w.put_f32(mh + 48, radius);
    w.put_f32(mh + 52, model.animation_scale);
    let supermodel = model.supermodel.as_deref().unwrap_or("null");
    w.put_text(mh + 56, 32, supermodel);
    w.put_u32(mh + 88, anim_root_offset);
    w.put_u32(mh + 96, w.mdx.len() as u32);
    w.put_u32(mh + 100, 0);
    w.put_array(mh + 104, name_table_at as u32, name_list.len() as u32);

    // Prepend 12-byte binary MDL file header.
    let mut mdl = Vec::with_capacity(FILE_HEADER_LEN + w.data.len());
    mdl.extend_from_slice(&0u32.to_le_bytes());
    mdl.extend_from_slice(&(w.data.len() as u32).to_le_bytes());
    mdl.extend_from_slice(&(w.mdx.len() as u32).to_le_bytes());
    mdl.extend_from_slice(&w.data);

    Ok((mdl, w.mdx))
}

fn validate_ascii_field(text: &str, max_len: usize, label: &str) -> Result<(), FormatError> {
    if !text.is_ascii() || text.bytes().any(|b| b == 0) {
        return Err(unsupported(format!("{label} {text:?} is not clean ASCII")));
    }
    if text.len() > max_len {
        return Err(unsupported(format!(
            "{label} {text:?} exceeds {max_len} bytes"
        )));
    }
    Ok(())
}

fn collect_node_names(
    node: &Node,
    register: &mut impl FnMut(&str) -> Result<(), FormatError>,
) -> Result<(), FormatError> {
    register(&node.name)?;
    if node.of_known_type() {
        for child in &node.children {
            collect_node_names(child, register)?;
        }
    }
    Ok(())
}

fn collect_node_numbers(node: &Node, out: &mut Vec<u16>) {
    out.push(node.number);
    if node.of_known_type() {
        for child in &node.children {
            collect_node_numbers(child, out);
        }
    }
}

fn count_nodes(node: &Node) -> usize {
    1 + if node.of_known_type() {
        node.children.iter().map(count_nodes).sum::<usize>()
    } else {
        0
    }
}

fn compute_points_bounds(points: &[[f32; 3]]) -> ([f32; 6], f32, [f32; 3]) {
    if points.is_empty() {
        return ([0.0; 6], 0.0, [0.0; 3]);
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut sum = [0.0f64; 3];
    for p in points {
        for axis in 0..3 {
            if p[axis].is_finite() {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
                sum[axis] += f64::from(p[axis]);
            }
        }
    }
    if !min[0].is_finite() {
        return ([0.0; 6], 0.0, [0.0; 3]);
    }
    let inv = 1.0 / points.len() as f64;
    let avg = [
        (sum[0] * inv) as f32,
        (sum[1] * inv) as f32,
        (sum[2] * inv) as f32,
    ];
    let center = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ];
    let mut radius_sq = 0.0f32;
    for p in points {
        let dx = p[0] - center[0];
        let dy = p[1] - center[1];
        let dz = p[2] - center[2];
        radius_sq = radius_sq.max(dx * dx + dy * dy + dz * dz);
    }
    (
        [min[0], min[1], min[2], max[0], max[1], max[2]],
        radius_sq.sqrt(),
        avg,
    )
}

fn compute_model_bounds(root: &Node) -> ([f32; 6], f32) {
    fn walk(node: &Node, min: &mut [f32; 3], max: &mut [f32; 3], any: &mut bool) {
        if let Some(mesh) = &node.mesh {
            for p in &mesh.positions {
                for axis in 0..3 {
                    if p[axis].is_finite() {
                        min[axis] = min[axis].min(p[axis]);
                        max[axis] = max[axis].max(p[axis]);
                        *any = true;
                    }
                }
            }
        }
        if node.of_known_type() {
            for child in &node.children {
                walk(child, min, max, any);
            }
        }
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut any = false;
    walk(root, &mut min, &mut max, &mut any);
    if !any {
        return ([0.0; 6], 0.0);
    }
    let dx = max[0] - min[0];
    let dy = max[1] - min[1];
    let dz = max[2] - min[2];
    let radius = (dx * dx + dy * dy + dz * dz).sqrt() * 0.5;
    ([min[0], min[1], min[2], max[0], max[1], max[2]], radius)
}

fn face_plane(positions: &[[f32; 3]], vertices: [u16; 3]) -> ([f32; 3], f32) {
    let a = positions[usize::from(vertices[0])];
    let b = positions[usize::from(vertices[1])];
    let c = positions[usize::from(vertices[2])];
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let mut n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 1e-12 {
        n = [n[0] / len, n[1] / len, n[2] / len];
    } else {
        n = [0.0, 0.0, 1.0];
    }
    let dist = -(n[0] * a[0] + n[1] * a[1] + n[2] * a[2]);
    (n, dist)
}

struct Writer<'a> {
    options: &'a WriteOptions,
    data: Vec<u8>,
    mdx: Vec<u8>,
    name_map: HashMap<String, u16>,
    model_node_numbers: Vec<u16>,
    mesh_counter: u32,
}

impl<'a> Writer<'a> {
    fn new(options: &'a WriteOptions) -> Self {
        Self {
            options,
            data: Vec::new(),
            mdx: Vec::new(),
            name_map: HashMap::new(),
            model_node_numbers: Vec::new(),
            mesh_counter: 0,
        }
    }

    fn align4(&mut self) {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
    }

    fn put_u16(&mut self, at: usize, value: u16) {
        self.data[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(&mut self, at: usize, value: u32) {
        self.data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_i32(&mut self, at: usize, value: i32) {
        self.data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_f32(&mut self, at: usize, value: f32) {
        self.put_u32(at, value.to_bits());
    }

    fn put_array(&mut self, at: usize, offset: u32, count: u32) {
        self.put_u32(at, offset);
        self.put_u32(at + 4, count);
        self.put_u32(at + 8, count);
    }

    fn put_text(&mut self, at: usize, max_bytes: usize, text: &str) {
        let end = text.len().min(max_bytes.saturating_sub(1));
        self.data[at..at + max_bytes].fill(0);
        self.data[at..at + end].copy_from_slice(&text.as_bytes()[..end]);
    }

    fn name_index(&self, name: &str) -> u16 {
        self.name_map
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or(0)
    }

    fn write_animation(&mut self, anim: &Animation) -> Result<u32, FormatError> {
        self.align4();
        let anim_at = self.data.len();
        self.data
            .resize(anim_at + GEOMETRY_HEADER_LEN + ANIM_HEADER_EXTRA_LEN, 0);

        let mut ignored_anim_root = None;
        let root_offset = self.write_node(&anim.root, anim_at as u32, 0, &mut ignored_anim_root)?;
        let node_count = count_nodes(&anim.root);

        let events_at = if anim.events.is_empty() {
            0
        } else {
            self.align4();
            let start = self.data.len();
            self.data.resize(start + anim.events.len() * EVENT_LEN, 0);
            for (i, (time, event_name)) in anim.events.iter().enumerate() {
                validate_ascii_field(event_name, 31, "animation event name")?;
                let at = start + i * EVENT_LEN;
                self.put_f32(at, *time);
                self.put_text(at + 4, 32, event_name);
            }
            start
        };

        let (fn1, fn2) = self.options.game.anim_fn_ptrs();
        self.put_u32(anim_at, fn1);
        self.put_u32(anim_at + 4, fn2);
        self.put_text(anim_at + 8, 32, &anim.name);
        self.put_u32(anim_at + 40, root_offset);
        self.put_u32(anim_at + 44, node_count as u32);
        self.data[anim_at + 76] = GEOM_TYPE_ANIMATION;

        let extra = anim_at + GEOMETRY_HEADER_LEN;
        self.put_f32(extra, anim.length);
        self.put_f32(extra + 4, anim.transition);
        self.put_text(extra + 8, 32, &anim.root_name);
        self.put_array(extra + 40, events_at as u32, anim.events.len() as u32);

        Ok(anim_at as u32)
    }

    fn write_node(
        &mut self,
        node: &Node,
        root_header_offset: u32,
        parent_offset: u32,
        anim_root_offset: &mut Option<u32>,
    ) -> Result<u32, FormatError> {
        self.align4();
        let node_at = self.data.len();
        if node.animated && anim_root_offset.is_none() {
            *anim_root_offset = Some(node_at as u32);
        }

        // Compute total contiguous header size for this node.
        let mut header_len = NODE_HEADER_LEN;
        let known = node.of_known_type();
        if known {
            if node.flags & FLAG_LIGHT != 0 {
                header_len += LIGHT_HEADER_LEN;
            }
            if node.flags & FLAG_EMITTER != 0 {
                header_len += EMITTER_HEADER_LEN;
            }
            if node.flags & FLAG_REFERENCE != 0 {
                header_len += REFERENCE_HEADER_LEN;
            }
            if node.flags & FLAG_MESH != 0 {
                header_len += self.options.game.mesh_header_len();
                if node.flags & FLAG_SKIN != 0 {
                    header_len += SKIN_HEADER_LEN;
                }
                if node.flags & FLAG_ANIM != 0 {
                    header_len += ANIM_MESH_HEADER_LEN;
                }
                if node.flags & FLAG_DANGLY != 0 {
                    header_len += DANGLY_HEADER_LEN;
                }
                if node.flags & FLAG_AABB != 0 {
                    header_len += AABB_HEADER_LEN;
                }
                if node.flags & FLAG_SABER != 0 {
                    header_len += SABER_HEADER_LEN;
                }
            }
        }
        self.data.resize(node_at + header_len, 0);

        // Fill base 80-byte node header.
        self.put_u16(node_at, node.flags);
        self.put_u16(node_at + 2, node.number);
        let name_idx = self.name_index(&node.name);
        self.put_u16(node_at + 4, name_idx);
        self.put_u32(node_at + 8, root_header_offset);
        self.put_u32(node_at + 12, parent_offset);
        for (i, &v) in node.position.iter().enumerate() {
            self.put_f32(node_at + 16 + i * 4, v);
        }
        for (i, &v) in node.orientation.iter().enumerate() {
            self.put_f32(node_at + 28 + i * 4, v);
        }

        if !known {
            return Ok(node_at as u32);
        }

        // Write sub-headers and their variable-length payloads.
        let mut sub = node_at + NODE_HEADER_LEN;
        if node.flags & FLAG_LIGHT != 0 {
            if let Some(light) = &node.light {
                self.write_light_header(sub, light);
            }
            sub += LIGHT_HEADER_LEN;
        }
        if node.flags & FLAG_EMITTER != 0 {
            if let Some(emitter) = &node.emitter {
                self.write_emitter_header(sub, emitter)?;
            }
            sub += EMITTER_HEADER_LEN;
        }
        if node.flags & FLAG_REFERENCE != 0 {
            if let Some(reference) = &node.reference {
                self.write_reference_header(sub, reference)?;
            }
            sub += REFERENCE_HEADER_LEN;
        }
        if node.flags & FLAG_MESH != 0
            && let Some(mesh) = &node.mesh
        {
            self.write_mesh(sub, node.flags, &node.name, mesh)?;
        }

        // Write controllers (keys + data).
        if !node.controllers.is_empty() {
            let (keys_at, keys_count, data_at, data_count) =
                self.write_controllers(&node.controllers)?;
            self.put_array(node_at + 56, keys_at, keys_count);
            self.put_array(node_at + 68, data_at, data_count);
        }

        // Write children depth-first, then the children offset table.
        if !node.children.is_empty() {
            let mut child_offsets = Vec::with_capacity(node.children.len());
            for child in &node.children {
                let child_off =
                    self.write_node(child, root_header_offset, node_at as u32, anim_root_offset)?;
                child_offsets.push(child_off);
            }
            self.align4();
            let children_at = self.data.len();
            for &off in &child_offsets {
                self.data.extend_from_slice(&off.to_le_bytes());
            }
            self.put_array(node_at + 44, children_at as u32, child_offsets.len() as u32);
        }

        Ok(node_at as u32)
    }

    fn write_controllers(
        &mut self,
        controllers: &[Controller],
    ) -> Result<(u32, u32, u32, u32), FormatError> {
        let mut floats: Vec<f32> = Vec::new();
        let mut key_records: Vec<(u32, u16, u16, u16, u8)> = Vec::with_capacity(controllers.len());

        for ctrl in controllers {
            let rows = u16::try_from(ctrl.times.len())
                .map_err(|_| unsupported("controller has more than 65,535 keyframes".into()))?;
            let per_row = if ctrl.kind == CONTROLLER_ORIENTATION && ctrl.columns == 2 {
                1usize
            } else {
                usize::from(ctrl.columns) * if ctrl.bezier { 3 } else { 1 }
            };
            let expected_values = usize::from(rows) * per_row;
            if ctrl.values.len() != expected_values {
                return Err(unsupported(format!(
                    "controller {} has {} values, expected {} ({} rows x {})",
                    ctrl.kind,
                    ctrl.values.len(),
                    expected_values,
                    rows,
                    per_row
                )));
            }
            let time_start = u16::try_from(floats.len())
                .map_err(|_| unsupported("controller data exceeds 65,535 floats".into()))?;
            floats.extend_from_slice(&ctrl.times);
            let value_start = u16::try_from(floats.len())
                .map_err(|_| unsupported("controller data exceeds 65,535 floats".into()))?;
            floats.extend_from_slice(&ctrl.values);
            let raw_cols = ctrl.columns | if ctrl.bezier { BEZIER_BIT } else { 0 };
            key_records.push((ctrl.kind, rows, time_start, value_start, raw_cols));
        }

        self.align4();
        let keys_at = self.data.len();
        self.data
            .resize(keys_at + key_records.len() * CONTROLLER_KEY_LEN, 0);
        for (i, &(kind, rows, time_start, value_start, raw_cols)) in key_records.iter().enumerate()
        {
            let at = keys_at + i * CONTROLLER_KEY_LEN;
            self.put_u32(at, kind);
            self.put_u16(at + 4, u16::MAX);
            self.put_u16(at + 6, rows);
            self.put_u16(at + 8, time_start);
            self.put_u16(at + 10, value_start);
            self.data[at + 12] = raw_cols;
        }

        self.align4();
        let data_at = self.data.len();
        for &v in &floats {
            self.data.extend_from_slice(&v.to_bits().to_le_bytes());
        }

        Ok((
            keys_at as u32,
            key_records.len() as u32,
            data_at as u32,
            floats.len() as u32,
        ))
    }

    fn write_light_header(&mut self, sub: usize, light: &Light) {
        self.put_f32(sub, light.flare_radius);
        self.put_u32(sub + 64, light.priority);
        self.put_u32(sub + 68, u32::from(light.ambient_only));
        self.put_u32(sub + 72, light.dynamic_type);
        self.put_u32(sub + 76, u32::from(light.affect_dynamic));
        self.put_u32(sub + 80, u32::from(light.shadow));
        self.put_u32(sub + 84, u32::from(light.flare));
        self.put_u32(sub + 88, u32::from(light.fading));
    }

    fn write_emitter_header(&mut self, sub: usize, emitter: &Emitter) -> Result<(), FormatError> {
        validate_ascii_field(&emitter.update, 31, "emitter update")?;
        validate_ascii_field(&emitter.render, 31, "emitter render")?;
        validate_ascii_field(&emitter.blend, 31, "emitter blend")?;
        validate_ascii_field(&emitter.texture, 31, "emitter texture")?;
        validate_ascii_field(&emitter.chunk, 15, "emitter chunk")?;

        self.put_u32(sub + 20, emitter.grid[0]);
        self.put_u32(sub + 24, emitter.grid[1]);
        self.put_u32(sub + 28, emitter.spawn_type);
        self.put_text(sub + 32, 32, &emitter.update);
        self.put_text(sub + 64, 32, &emitter.render);
        self.put_text(sub + 96, 32, &emitter.blend);
        self.put_text(sub + 128, 32, &emitter.texture);
        self.put_text(sub + 160, 16, &emitter.chunk);
        self.put_u32(sub + 176, u32::from(emitter.two_sided));
        self.put_u32(sub + 180, u32::from(emitter.looped));
        self.put_u16(sub + 184, emitter.render_order);
        self.put_u32(sub + 220, emitter.flags);
        Ok(())
    }

    fn write_reference_header(
        &mut self,
        sub: usize,
        reference: &Reference,
    ) -> Result<(), FormatError> {
        validate_ascii_field(&reference.model, 31, "reference model")?;
        self.put_text(sub, 32, &reference.model);
        self.put_u32(sub + 32, u32::from(reference.reattachable));
        Ok(())
    }

    fn write_mesh(
        &mut self,
        header: usize,
        flags: u16,
        node_name: &str,
        mesh: &Mesh,
    ) -> Result<(), FormatError> {
        let vcount = mesh.positions.len();
        if vcount > usize::from(u16::MAX) {
            return Err(unsupported(format!(
                "mesh {node_name:?} has {vcount} vertices (limit 65,535)"
            )));
        }
        for (i, tex) in mesh.textures.iter().enumerate() {
            let max = if i < 2 { 31 } else { 11 };
            validate_ascii_field(tex, max, "mesh texture")?;
        }
        for (fi, face) in mesh.faces.iter().enumerate() {
            for &vi in &face.vertices {
                if usize::from(vi) >= vcount {
                    return Err(unsupported(format!(
                        "mesh {node_name:?} face {fi} references vertex {vi} >= {vcount}"
                    )));
                }
            }
        }

        let (fn1, fn2) = self.options.game.mesh_fn_ptrs(flags);
        self.put_u32(header, fn1);
        self.put_u32(header + 4, fn2);

        let (bounds, radius, average) = if self.options.recompute_bounds {
            compute_points_bounds(&mesh.positions)
        } else {
            let (_, r, avg) = compute_points_bounds(&mesh.positions);
            (mesh.bounds, r, avg)
        };
        for (i, &v) in bounds.iter().enumerate() {
            self.put_f32(header + 20 + i * 4, v);
        }
        self.put_f32(header + 44, radius);
        for (i, &v) in average.iter().enumerate() {
            self.put_f32(header + 48 + i * 4, v);
        }
        for (i, &v) in mesh.diffuse.iter().enumerate() {
            self.put_f32(header + 60 + i * 4, v);
        }
        for (i, &v) in mesh.ambient.iter().enumerate() {
            self.put_f32(header + 72 + i * 4, v);
        }
        self.put_u32(header + 84, mesh.transparency_hint);
        self.put_text(header + 88, 32, &mesh.textures[0]);
        self.put_text(header + 120, 32, &mesh.textures[1]);
        self.put_text(header + 152, 12, &mesh.textures[2]);
        self.put_text(header + 164, 12, &mesh.textures[3]);

        // Standard Odyssey mesh sentinel words.
        self.put_i32(header + 212, -1);
        self.put_i32(header + 216, -1);
        self.put_i32(header + 220, 0);
        self.data[header + 224] = 3;

        if let Some(uv) = mesh.animate_uv {
            self.put_u32(header + 232, 1);
            for (i, &v) in uv.iter().enumerate() {
                self.put_f32(header + 236 + i * 4, v);
            }
        }

        let tex_count: u16 = if !mesh.uv2.is_empty()
            || (!mesh.textures[1].is_empty() && !mesh.textures[1].eq_ignore_ascii_case("null"))
        {
            2
        } else if !mesh.uv1.is_empty()
            || (!mesh.textures[0].is_empty() && !mesh.textures[0].eq_ignore_ascii_case("null"))
        {
            1
        } else {
            0
        };
        self.put_u16(header + 304, vcount as u16);
        self.put_u16(header + 306, tex_count);
        self.data[header + 308..header + 314].copy_from_slice(&[
            u8::from(mesh.lightmapped),
            u8::from(mesh.rotate_texture),
            u8::from(mesh.background),
            u8::from(mesh.shadow),
            u8::from(mesh.beaming),
            u8::from(mesh.render),
        ]);

        let tail = header + self.options.game.mesh_header_len() - 8;
        let mut sub = tail + 8;
        let skin_header_at = if flags & FLAG_SKIN != 0 {
            let at = sub;
            sub += SKIN_HEADER_LEN;
            Some(at)
        } else {
            None
        };
        if flags & FLAG_ANIM != 0 {
            sub += ANIM_MESH_HEADER_LEN;
        }
        let dangly_header_at = if flags & FLAG_DANGLY != 0 {
            let at = sub;
            sub += DANGLY_HEADER_LEN;
            Some(at)
        } else {
            None
        };
        let aabb_header_at = if flags & FLAG_AABB != 0 {
            let at = sub;
            sub += AABB_HEADER_LEN;
            Some(at)
        } else {
            None
        };
        let _saber_header_at = if flags & FLAG_SABER != 0 {
            let at = sub;
            Some(at)
        } else {
            None
        };

        // Initialize all 11 MDX channel offsets to u32::MAX (unused sentinel).
        for slot in 0..11 {
            self.put_u32(header + 260 + slot * 4, u32::MAX);
        }

        let inv_count = inverted_mesh_counter(self.mesh_counter);
        self.mesh_counter = self.mesh_counter.saturating_add(1);

        if !mesh.saber {
            let tangent_basis = self
                .options
                .tangent_basis
                .get(&node_name.to_ascii_lowercase())
                .filter(|tb| tb.len() == vcount);

            let has_normals = mesh.normals.len() == vcount && vcount > 0;
            let has_uv1 = mesh.uv1.len() == vcount && vcount > 0;
            let has_uv2 = mesh.uv2.len() == vcount && vcount > 0;
            let has_tangents = tangent_basis.is_some() && vcount > 0;
            let has_skin = flags & FLAG_SKIN != 0 && mesh.skin.is_some() && vcount > 0;

            let mut bitmap = 0u32;
            let mut stride = 0u32;
            let mut off_weights = u32::MAX;
            let mut off_bones = u32::MAX;

            if vcount > 0 {
                bitmap |= MDX_FLAG_VERTEX;
                self.put_u32(header + 260, stride);
                stride += 12;

                if has_normals {
                    bitmap |= MDX_FLAG_NORMAL;
                    self.put_u32(header + 264, stride);
                    stride += 12;
                }
                if has_uv1 {
                    bitmap |= MDX_FLAG_TEX0;
                    self.put_u32(header + 272, stride);
                    stride += 8;
                }
                if has_uv2 {
                    bitmap |= MDX_FLAG_TEX1;
                    self.put_u32(header + 276, stride);
                    stride += 8;
                }
                if has_tangents {
                    bitmap |= MDX_FLAG_TANGENT1;
                    self.put_u32(header + 288, stride);
                    stride += 36;
                }
                if has_skin {
                    off_weights = stride;
                    stride += 16;
                    off_bones = stride;
                    stride += 16;
                }
            }

            self.put_u32(header + 252, stride);
            self.put_u32(header + 256, bitmap);

            // Emit MDX vertex buffer.
            let mdx_start = self.mdx.len() as u32;
            self.put_u32(tail, mdx_start);
            if vcount > 0 {
                if let Some(skin) = mesh.skin.as_ref().filter(|_| has_skin)
                    && (skin.weights.len() != vcount || skin.bones.len() != vcount)
                {
                    return Err(unsupported(format!(
                        "skin mesh {node_name:?} weight/bone arrays ({}/{}) != vertex count ({vcount})",
                        skin.weights.len(),
                        skin.bones.len()
                    )));
                }
                self.mdx.reserve(vcount * stride as usize);
                for vi in 0..vcount {
                    for &v in &mesh.positions[vi] {
                        self.mdx.extend_from_slice(&v.to_bits().to_le_bytes());
                    }
                    if has_normals {
                        for &v in &mesh.normals[vi] {
                            self.mdx.extend_from_slice(&v.to_bits().to_le_bytes());
                        }
                    }
                    if has_uv1 {
                        for &v in &mesh.uv1[vi] {
                            self.mdx.extend_from_slice(&v.to_bits().to_le_bytes());
                        }
                    }
                    if has_uv2 {
                        for &v in &mesh.uv2[vi] {
                            self.mdx.extend_from_slice(&v.to_bits().to_le_bytes());
                        }
                    }
                    if let Some(tb) = tangent_basis {
                        for vec3 in &tb[vi] {
                            for &v in vec3 {
                                self.mdx.extend_from_slice(&v.to_bits().to_le_bytes());
                            }
                        }
                    }
                    if let Some(skin) = mesh.skin.as_ref().filter(|_| has_skin) {
                        for &v in &skin.weights[vi] {
                            self.mdx.extend_from_slice(&v.to_bits().to_le_bytes());
                        }
                        for &v in &skin.bones[vi] {
                            self.mdx.extend_from_slice(&v.to_bits().to_le_bytes());
                        }
                    }
                }

                // Emit MDL copy of vertex positions (required by retail KOTOR & fallback readers).
                self.align4();
                let mdl_verts_at = self.data.len();
                for p in &mesh.positions {
                    for &v in p {
                        self.data.extend_from_slice(&v.to_bits().to_le_bytes());
                    }
                }
                self.put_u32(tail + 4, mdl_verts_at as u32);
            }

            // Emit faces.
            if !mesh.faces.is_empty() {
                let computed_adj = match self.options.adjacency {
                    AdjacencyMode::Preserve => None,
                    AdjacencyMode::Compute => Some(compute_face_adjacency(&mesh.faces)),
                    AdjacencyMode::ComputeIfMissing => {
                        let all_missing = mesh
                            .faces
                            .iter()
                            .all(|f| f.adjacent == [u16::MAX, u16::MAX, u16::MAX]);
                        all_missing.then(|| compute_face_adjacency(&mesh.faces))
                    }
                };

                self.align4();
                let faces_at = self.data.len();
                self.data.resize(faces_at + mesh.faces.len() * FACE_LEN, 0);
                for (fi, face) in mesh.faces.iter().enumerate() {
                    let at = faces_at + fi * FACE_LEN;
                    let (normal, dist) = if self.options.recompute_face_planes {
                        face_plane(&mesh.positions, face.vertices)
                    } else {
                        (face.normal, face.distance)
                    };
                    for (axis, &v) in normal.iter().enumerate() {
                        self.put_f32(at + axis * 4, v);
                    }
                    self.put_f32(at + 12, dist);
                    self.put_u32(at + 16, face.material);
                    let adj = computed_adj.as_ref().map_or(face.adjacent, |all| all[fi]);
                    for (side, &n) in adj.iter().enumerate() {
                        self.put_u16(at + 20 + side * 2, n);
                    }
                    for (side, &v) in face.vertices.iter().enumerate() {
                        self.put_u16(at + 26 + side * 2, v);
                    }
                }
                self.put_array(header + 8, faces_at as u32, mesh.faces.len() as u32);

                // Index array (u16s), index_counts, index_offsets, inverted_counter.
                self.align4();
                let indices_at = self.data.len();
                let expected_indices = mesh.faces.len() * 3;
                if mesh.indices.len() == expected_indices {
                    for &idx in &mesh.indices {
                        self.data.extend_from_slice(&idx.to_le_bytes());
                    }
                } else {
                    for face in &mesh.faces {
                        for &idx in &face.vertices {
                            self.data.extend_from_slice(&idx.to_le_bytes());
                        }
                    }
                }
                self.align4();
                let index_counts_at = self.data.len();
                self.data
                    .extend_from_slice(&(expected_indices as u32).to_le_bytes());
                let index_offsets_at = self.data.len();
                self.data
                    .extend_from_slice(&(indices_at as u32).to_le_bytes());
                let inv_at = self.data.len();
                self.data.extend_from_slice(&inv_count.to_le_bytes());

                self.put_array(header + 176, index_counts_at as u32, 1);
                self.put_array(header + 188, index_offsets_at as u32, 1);
                self.put_array(header + 200, inv_at as u32, 1);
            }

            // Emit Skin sub-header data.
            if let (Some(sh), Some(skin)) = (skin_header_at, &mesh.skin) {
                let bone_count = skin.bone_map.len();
                if skin.q_bones.len() != bone_count || skin.t_bones.len() != bone_count {
                    return Err(unsupported(format!(
                        "skin mesh {node_name:?} bone_map/q_bones/t_bones length mismatch ({}/{}/{})",
                        bone_count,
                        skin.q_bones.len(),
                        skin.t_bones.len()
                    )));
                }
                self.put_u32(sh + 12, off_weights);
                self.put_u32(sh + 16, off_bones);

                self.align4();
                let bone_map_at = self.data.len();
                for &slot in &skin.bone_map {
                    self.data.extend_from_slice(&slot.to_bits().to_le_bytes());
                }
                let q_at = self.data.len();
                for q in &skin.q_bones {
                    for &v in q {
                        self.data.extend_from_slice(&v.to_bits().to_le_bytes());
                    }
                }
                let t_at = self.data.len();
                for t in &skin.t_bones {
                    for &v in t {
                        self.data.extend_from_slice(&v.to_bits().to_le_bytes());
                    }
                }
                self.put_u32(sh + 20, bone_map_at as u32);
                self.put_u32(sh + 24, bone_count as u32);
                self.put_array(sh + 28, q_at as u32, bone_count as u32);
                self.put_array(sh + 40, t_at as u32, bone_count as u32);

                // Retail KOTOR 16-entry bone serial table (slot -> node number, 0xFFFF unused).
                let mut serials = [u16::MAX; 16];
                for (node_idx, &slot) in skin.bone_map.iter().enumerate() {
                    if slot.is_finite() && (0.0..16.0).contains(&slot) {
                        let slot_idx = slot as usize;
                        serials[slot_idx] = self
                            .model_node_numbers
                            .get(node_idx)
                            .copied()
                            .unwrap_or(node_idx as u16);
                    }
                }
                for (i, &serial) in serials.iter().enumerate() {
                    self.put_u16(sh + 64 + i * 2, serial);
                }
            }

            // Emit Dangly sub-header data.
            if let (Some(dh), Some(dangly)) = (dangly_header_at, &mesh.dangly) {
                let count = dangly.constraints.len();
                let rest_positions: &[[f32; 3]] = if dangly.positions.len() == count {
                    &dangly.positions
                } else if mesh.positions.len() == count {
                    &mesh.positions
                } else {
                    return Err(unsupported(format!(
                        "dangly mesh {node_name:?} has {} constraints vs {} positions",
                        count,
                        dangly.positions.len()
                    )));
                };

                self.align4();
                let constraints_at = self.data.len();
                for &c in &dangly.constraints {
                    self.data.extend_from_slice(&c.to_bits().to_le_bytes());
                }
                let positions_at = self.data.len();
                for p in rest_positions {
                    for &v in p {
                        self.data.extend_from_slice(&v.to_bits().to_le_bytes());
                    }
                }

                self.put_array(dh, constraints_at as u32, count as u32);
                self.put_f32(dh + 12, dangly.displacement);
                self.put_f32(dh + 16, dangly.tightness);
                self.put_f32(dh + 20, dangly.period);
                self.put_u32(dh + 24, positions_at as u32);
            }

            // Emit AABB tree.
            if let (Some(ah), Some(aabb)) = (aabb_header_at, &mesh.aabb) {
                let root_aabb = self.write_aabb(aabb);
                self.put_u32(ah, root_aabb);
            }
        }

        Ok(())
    }

    fn write_aabb(&mut self, node: &AabbNode) -> u32 {
        self.align4();
        let at = self.data.len();
        self.data.resize(at + AABB_NODE_LEN, 0);
        for (i, &v) in node.bounds.iter().enumerate() {
            self.put_f32(at + i * 4, v);
        }
        let (left_off, right_off) = if let Some(children) = &node.children {
            let (left, right) = children.as_ref();
            (self.write_aabb(left), self.write_aabb(right))
        } else {
            (u32::MAX, u32::MAX)
        };
        self.put_u32(at + 24, left_off);
        self.put_u32(at + 28, right_off);
        self.put_i32(at + 32, node.face);
        self.put_u32(at + 36, node.plane);
        at as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdl::{
        CONTROLLER_ALPHA, CONTROLLER_POSITION, CONTROLLER_SELF_ILLUM, Dangly, FLAG_HEADER, Skin,
        pack_quaternion,
    };

    fn make_synthetic_model() -> Model {
        let bone_a = Node {
            flags: FLAG_HEADER,
            number: 1,
            name: "torso_g".into(),
            position: [0.0, 0.0, 1.0],
            orientation: [1.0, 0.0, 0.0, 0.0],
            controllers: Vec::new(),
            light: None,
            reference: None,
            emitter: None,
            mesh: None,
            children: vec![Node {
                flags: FLAG_HEADER,
                number: 2,
                name: "headhook".into(),
                position: [0.0, 0.0, 0.5],
                orientation: [1.0, 0.0, 0.0, 0.0],
                controllers: Vec::new(),
                light: None,
                reference: None,
                emitter: None,
                mesh: None,
                children: Vec::new(),
                animated: true,
            }],
            animated: true,
        };

        // Two-triangle quad sharing diagonal (0, 2)
        let faces = vec![
            Face {
                normal: [0.0, 0.0, 1.0],
                distance: 0.0,
                material: 0,
                adjacent: [u16::MAX; 3],
                vertices: [0, 1, 2],
            },
            Face {
                normal: [0.0, 0.0, 1.0],
                distance: 0.0,
                material: 0,
                adjacent: [u16::MAX; 3],
                vertices: [0, 2, 3],
            },
        ];

        let skin_node = Node {
            flags: FLAG_HEADER | FLAG_MESH | FLAG_SKIN,
            number: 3,
            name: "body_skin".into(),
            position: [0.0, 0.0, 0.0],
            orientation: [1.0, 0.0, 0.0, 0.0],
            controllers: vec![
                Controller {
                    kind: CONTROLLER_ALPHA,
                    columns: 1,
                    bezier: false,
                    times: vec![0.0],
                    values: vec![1.0],
                },
                Controller {
                    kind: CONTROLLER_SELF_ILLUM,
                    columns: 3,
                    bezier: false,
                    times: vec![0.0],
                    values: vec![0.1, 0.2, 0.3],
                },
            ],
            light: None,
            reference: None,
            emitter: None,
            mesh: Some(Mesh {
                bounds: [-1.0, -1.0, 0.0, 1.0, 1.0, 0.0],
                textures: [
                    "p_bastilabb01".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
                diffuse: [0.8, 0.8, 0.8],
                ambient: [0.2, 0.2, 0.2],
                transparency_hint: 0,
                render: true,
                shadow: true,
                lightmapped: false,
                background: false,
                beaming: false,
                rotate_texture: false,
                animate_uv: None,
                positions: vec![
                    [-1.0, -1.0, 0.0],
                    [1.0, -1.0, 0.0],
                    [1.0, 1.0, 0.0],
                    [-1.0, 1.0, 0.0],
                ],
                normals: vec![[0.0, 0.0, 1.0]; 4],
                uv1: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                uv2: Vec::new(),
                faces: faces.clone(),
                indices: vec![0, 1, 2, 0, 2, 3],
                skin: Some(Skin {
                    // 5 nodes total: root(0), torso_g(1), headhook(2), body_skin(3), hair_dangly(4)
                    bone_map: vec![-1.0, 0.0, 1.0, -1.0, -1.0],
                    q_bones: vec![[1.0, 0.0, 0.0, 0.0]; 5],
                    t_bones: vec![
                        [0.0, 0.0, 0.0],
                        [0.0, 0.0, -1.0],
                        [0.0, 0.0, -1.5],
                        [0.0, 0.0, 0.0],
                        [0.0, 0.0, 0.0],
                    ],
                    weights: vec![[0.7, 0.3, 0.0, 0.0]; 4],
                    bones: vec![[0.0, 1.0, -1.0, -1.0]; 4],
                }),
                dangly: None,
                aabb: None,
                saber: false,
            }),
            children: Vec::new(),
            animated: true,
        };

        let dangly_node = Node {
            flags: FLAG_HEADER | FLAG_MESH | FLAG_DANGLY,
            number: 4,
            name: "hair_dangly".into(),
            position: [0.0, 0.0, 1.5],
            orientation: [1.0, 0.0, 0.0, 0.0],
            controllers: Vec::new(),
            light: None,
            reference: None,
            emitter: None,
            mesh: Some(Mesh {
                bounds: [-0.2, -0.2, 0.0, 0.2, 0.2, 0.0],
                textures: [
                    "p_bastilah01".into(),
                    String::new(),
                    String::new(),
                    String::new(),
                ],
                diffuse: [1.0, 1.0, 1.0],
                ambient: [0.2, 0.2, 0.2],
                transparency_hint: 0,
                render: true,
                shadow: true,
                lightmapped: false,
                background: false,
                beaming: false,
                rotate_texture: false,
                animate_uv: None,
                positions: vec![[-0.2, 0.0, 0.0], [0.2, 0.0, 0.0], [0.0, 0.2, -0.3]],
                normals: vec![[0.0, 1.0, 0.0]; 3],
                uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]],
                uv2: Vec::new(),
                faces: vec![Face {
                    normal: [0.0, 1.0, 0.0],
                    distance: 0.0,
                    material: 0,
                    adjacent: [u16::MAX; 3],
                    vertices: [0, 1, 2],
                }],
                indices: vec![0, 1, 2],
                skin: None,
                dangly: Some(Dangly {
                    displacement: 0.035,
                    tightness: 1.0,
                    period: 1.0,
                    constraints: vec![0.0, 0.0, 200.0],
                    positions: vec![[-0.2, 0.0, 0.0], [0.2, 0.0, 0.0], [0.0, 0.2, -0.3]],
                }),
                aabb: None,
                saber: false,
            }),
            children: Vec::new(),
            animated: true,
        };

        let anim_root = Node {
            flags: FLAG_HEADER,
            number: 0,
            name: "test_char".into(),
            position: [0.0, 0.0, 0.0],
            orientation: [1.0, 0.0, 0.0, 0.0],
            controllers: Vec::new(),
            light: None,
            reference: None,
            emitter: None,
            mesh: None,
            children: vec![Node {
                flags: FLAG_HEADER,
                number: 1,
                name: "torso_g".into(),
                position: [0.0, 0.0, 0.0],
                orientation: [1.0, 0.0, 0.0, 0.0],
                controllers: vec![
                    Controller {
                        kind: CONTROLLER_POSITION,
                        columns: 3,
                        bezier: false,
                        times: vec![0.0, 0.5],
                        values: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.1],
                    },
                    Controller {
                        kind: CONTROLLER_ORIENTATION,
                        columns: 2,
                        bezier: false,
                        times: vec![0.0, 0.5],
                        values: vec![
                            f32::from_bits(pack_quaternion([0.0, 0.0, 0.0, 1.0])),
                            f32::from_bits(pack_quaternion([0.0, 0.0, 0.38268343, 0.9238795])),
                        ],
                    },
                ],
                light: None,
                reference: None,
                emitter: None,
                mesh: None,
                children: Vec::new(),
                animated: false,
            }],
            animated: false,
        };

        Model {
            name: "test_char".into(),
            classification: 4,
            subclassification: 0,
            affected_by_fog: true,
            supermodel: Some("s_female02".into()),
            bounding_box: [-1.0, -1.0, 0.0, 1.0, 1.0, 1.8],
            radius: 1.5,
            animation_scale: 1.0,
            root: Node {
                flags: FLAG_HEADER,
                number: 0,
                name: "test_char".into(),
                position: [0.0, 0.0, 0.0],
                orientation: [1.0, 0.0, 0.0, 0.0],
                controllers: Vec::new(),
                light: None,
                reference: None,
                emitter: None,
                mesh: None,
                children: vec![bone_a, skin_node, dangly_node],
                animated: true,
            },
            animations: vec![Animation {
                name: "pause1".into(),
                length: 0.5,
                transition: 0.25,
                root_name: "test_char".into(),
                events: vec![(0.25, "snd_footstep".into())],
                root: anim_root,
            }],
        }
    }

    #[test]
    fn synthetic_roundtrip_k1_and_tsl() {
        let original = make_synthetic_model();
        for game in [GameTarget::Kotor1, GameTarget::Kotor2] {
            let mut opts = WriteOptions::for_game(game);
            opts.adjacency = AdjacencyMode::Compute;
            let (mdl, mdx) = write_model(&original, &opts).expect("write_model succeeds");
            assert_eq!(GameTarget::detect(&mdl), game);

            let parsed = Model::parse(&mdl, &mdx).expect("Model::parse succeeds");
            assert_eq!(parsed.name, original.name);
            assert_eq!(parsed.classification, original.classification);
            assert_eq!(parsed.supermodel, original.supermodel);
            assert_eq!(parsed.affected_by_fog, original.affected_by_fog);
            assert_eq!(parsed.nodes().len(), original.nodes().len());
            assert_eq!(parsed.animations.len(), 1);
            assert_eq!(parsed.animations[0].name, "pause1");
            assert_eq!(
                parsed.animations[0].events,
                vec![(0.25, "snd_footstep".into())]
            );

            // Check adjacency on the two-triangle quad: face 0 edge (2,0)=edge 2 meets face 1 edge (0,2)=edge 0.
            let skin_mesh = parsed
                .nodes()
                .into_iter()
                .find(|n| n.name == "body_skin")
                .and_then(|n| n.mesh.as_ref())
                .expect("body_skin mesh");
            assert_eq!(skin_mesh.faces[0].adjacent, [u16::MAX, u16::MAX, 1]);
            assert_eq!(skin_mesh.faces[1].adjacent, [0, u16::MAX, u16::MAX]);
            assert_eq!(skin_mesh.positions.len(), 4);
            let skin = skin_mesh.skin.as_ref().expect("skin");
            assert_eq!(skin.bone_map, vec![-1.0, 0.0, 1.0, -1.0, -1.0]);
            assert_eq!(skin.weights.len(), 4);

            let dangly_mesh = parsed
                .nodes()
                .into_iter()
                .find(|n| n.name == "hair_dangly")
                .and_then(|n| n.mesh.as_ref())
                .expect("hair_dangly mesh");
            let dangly = dangly_mesh.dangly.as_ref().expect("dangly");
            assert_eq!(dangly.constraints, vec![0.0, 0.0, 200.0]);
            assert!((dangly.displacement - 0.035).abs() < 1e-6);
        }
    }

    #[test]
    fn adjacency_linear_speed_and_accuracy() {
        // 100x100 grid = 20,000 triangles
        let n = 100u16;
        let mut faces = Vec::with_capacity(usize::from(n) * usize::from(n) * 2);
        for y in 0..n {
            for x in 0..n {
                let v00 = y * (n + 1) + x;
                let v10 = v00 + 1;
                let v01 = v00 + (n + 1);
                let v11 = v01 + 1;
                faces.push(Face {
                    normal: [0.0, 0.0, 1.0],
                    distance: 0.0,
                    material: 0,
                    adjacent: [u16::MAX; 3],
                    vertices: [v00, v10, v11],
                });
                faces.push(Face {
                    normal: [0.0, 0.0, 1.0],
                    distance: 0.0,
                    material: 0,
                    adjacent: [u16::MAX; 3],
                    vertices: [v00, v11, v01],
                });
            }
        }
        let adj = compute_face_adjacency(&faces);
        // Every interior triangle has 3 neighbors; boundary triangles have 2.
        let total_links: usize = adj
            .iter()
            .flat_map(|a| a.iter())
            .filter(|&&n| n != u16::MAX)
            .count();
        // 20,000 tris * 3 edges = 60,000 half-edges; 4*100 = 400 boundary edges -> 59,600 linked.
        assert_eq!(total_links, 59_600);
    }

    #[test]
    fn head_anim_root_preserved() {
        let mut model = make_synthetic_model();
        // Simulate a head model where root & torso_g are not animated, only headhook is.
        model.root.animated = false;
        model.root.children[0].animated = false;
        model.root.children[0].children[0].animated = true;
        model.root.children[1].animated = false;
        model.root.children[2].animated = false;

        let (mdl, mdx) =
            write_model(&model, &WriteOptions::for_game(GameTarget::Kotor1)).expect("write");
        let parsed = Model::parse(&mdl, &mdx).expect("parse");
        assert!(!parsed.root.animated);
        assert!(!parsed.root.children[0].animated);
        assert!(parsed.root.children[0].children[0].animated);
    }
}
