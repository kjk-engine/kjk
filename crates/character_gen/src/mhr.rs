//! Pure-Rust Meta MHR v1.2.2 template pack codec (`.mhrpack`) and zero-Python
//! `.npz` (ZIP + NumPy `.npy`) importer.
//!
//! Supports standard ZIP, raw-DEFLATE (method 8 via `miniz_oxide`), ZIP64 extra
//! fields, and NumPy `.npy` v1/v2/v3 headers (`<f4`, `<i4`, `<i8`, `<U*`), plus a
//! deterministic synthetic humanoid fixture for hermetic unit tests.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use glam::{Quat, Vec3};

/// Binary magic header for `.mhrpack` files (v2: includes version, topology hash, SHA-256).
pub const MHRPACK_MAGIC: &[u8; 8] = b"MHRPACK2";
/// Expected MHR v1.2.2 LOD1 vertex count (enforced on real MHR imports).
pub const MHR_V122_VERTICES: usize = 18_439;
/// Expected MHR v1.2.2 LOD1 triangle count (enforced on real MHR imports).
pub const MHR_V122_FACES: usize = 36_874;
/// Maximum allowed decompressed `.mhrpack` payload (256 MiB safety cap).
const MAX_MHRPACK_RAW_BYTES: usize = 256 * 1024 * 1024;
/// Maximum allowed decompressed `.npy` entry inside `.npz` (256 MiB safety cap).
const MAX_ZIP_ENTRY_BYTES: usize = 256 * 1024 * 1024;
/// Number of identity blendshape vectors in MHR v1.2.2 (`shape_vectors[0..45]`).
pub const IDENTITY_COUNT: usize = 45;
/// Number of sparse FACS expression vectors in MHR v1.2.2 (`shape_vectors[45..117]`).
pub const EXPRESSION_COUNT: usize = 72;
/// Total `shape_vectors` count in MHR v1.2.2 (`45 + 72`).
pub const SHAPE_VECTOR_COUNT: usize = IDENTITY_COUNT + EXPRESSION_COUNT;

/// Frozen MHR v1.2.2 template data evaluated in pure Rust.
#[derive(Debug, Clone)]
pub struct MhrPack {
    /// Template version tag (`"mhr-1.2.2"` for real MHR or `"synthetic-v1"` for fixtures).
    pub mhr_version: String,
    /// BLAKE3 hex digest of `faces` + `texcoord_faces` topology.
    pub topology_blake3: String,
    /// BLAKE3 hex digest of source `lod1.npz` (or `"synthetic"` for test fixtures).
    pub lod1_blake3: String,
    /// BLAKE3 hex digest of source `rig.npz` (or `"synthetic"` for test fixtures).
    pub rig_blake3: String,
    /// SHA-256 hex digest of source `lod1.npz` (or `"synthetic"` for test fixtures).
    pub lod1_sha256: String,
    /// SHA-256 hex digest of source `rig.npz` (or `"synthetic"` for test fixtures).
    pub rig_sha256: String,
    /// Base rest-pose vertex positions in MHR cm (`Y`-up, `+Z`-forward), length `V`.
    pub base_shape: Vec<[f32; 3]>,
    /// Triangle vertex indices, length `F`.
    pub faces: Vec<[u32; 3]>,
    /// UV coordinates (`top-left` glTF origin), length `U`.
    pub texcoords: Vec<[f32; 2]>,
    /// Per-face UV indices, length `F`.
    pub texcoord_faces: Vec<[u32; 3]>,
    /// Number of identity vectors (45 for real MHR v1.2.2).
    pub identity_count: usize,
    /// Number of expression vectors (72 for real MHR v1.2.2).
    pub expression_count: usize,
    /// Flattened `(identity_count + expression_count) * V` vertex deltas in MHR cm.
    pub shape_vectors: Vec<[f32; 3]>,
    /// Up to 8 MHR joint indices per vertex.
    pub skin_indices: Vec<[u16; 8]>,
    /// Corresponding 8 MHR joint weights per vertex.
    pub skin_weights: Vec<[f32; 8]>,
    /// MHR skeleton joint names (127 joints in MHR v1.2.2).
    pub joint_names: Vec<String>,
    /// MHR skeleton joint parent indices (`-1` for root).
    pub joint_parents: Vec<i32>,
    /// World rest positions of each MHR joint in MHR cm (`Y`-up, `+Z`-forward).
    pub joint_world_pos: Vec<[f32; 3]>,
}

impl MhrPack {
    #[inline]
    pub fn vertex_count(&self) -> usize {
        self.base_shape.len()
    }

    /// Returns the slice of vertex deltas for shape vector `idx` (`0..identity+expr`).
    pub fn shape_vector(&self, idx: usize) -> Option<&[[f32; 3]]> {
        let v = self.vertex_count();
        let start = idx.checked_mul(v)?;
        let end = start.checked_add(v)?;
        self.shape_vectors.get(start..end)
    }

    /// Returns the slice of vertex deltas for FACS expression `expr_idx` (`0..expression_count`).
    pub fn expression_vector(&self, expr_idx: usize) -> Option<&[[f32; 3]]> {
        if expr_idx >= self.expression_count {
            return None;
        }
        self.shape_vector(self.identity_count + expr_idx)
    }

    /// Finds a joint index by exact (case-insensitive) MHR joint name.
    pub fn joint_index(&self, name: &str) -> Option<usize> {
        self.joint_names
            .iter()
            .position(|j| j.eq_ignore_ascii_case(name))
    }

    /// Evaluates `base_shape + sum(identity_w[k] * sv[k]) + sum(expr_w[e] * sv[id_cnt + e])`.
    pub fn evaluate_shape(
        &self,
        identity_weights: &[(usize, f32)],
        expr_weights: &[(usize, f32)],
    ) -> Vec<[f32; 3]> {
        let mut out = self.base_shape.clone();
        for &(k, w) in identity_weights {
            if w.abs() <= 1e-6 {
                continue;
            }
            if let Some(sv) = self.shape_vector(k) {
                for (p, d) in out.iter_mut().zip(sv.iter()) {
                    p[0] += d[0] * w;
                    p[1] += d[1] * w;
                    p[2] += d[2] * w;
                }
            }
        }
        for &(e, w) in expr_weights {
            if w.abs() <= 1e-6 {
                continue;
            }
            if let Some(sv) = self.expression_vector(e) {
                for (p, d) in out.iter_mut().zip(sv.iter()) {
                    p[0] += d[0] * w;
                    p[1] += d[1] * w;
                    p[2] += d[2] * w;
                }
            }
        }
        out
    }

    /// Imports real Meta MHR v1.2.2 `lod1.npz` and `rig.npz` from `mhr_dir`.
    pub fn import_from_mhr_dir(mhr_dir: &Path) -> Result<Self, String> {
        let lod1_path = mhr_dir.join("lod1.npz");
        let rig_path = mhr_dir.join("rig.npz");
        let lod1_bytes =
            fs::read(&lod1_path).map_err(|e| format!("reading {}: {e}", lod1_path.display()))?;
        let rig_bytes =
            fs::read(&rig_path).map_err(|e| format!("reading {}: {e}", rig_path.display()))?;

        let lod1_blake3 = blake3::hash(&lod1_bytes).to_hex().to_string();
        let rig_blake3 = blake3::hash(&rig_bytes).to_hex().to_string();
        let lod1_sha256 = sha256_hex(&lod1_bytes);
        let rig_sha256 = sha256_hex(&rig_bytes);

        let lod1_zip = read_zip_entries(&lod1_bytes)?;
        let rig_zip = read_zip_entries(&rig_bytes)?;

        let base_npy = parse_npy(
            lod1_zip
                .get("base_shape.npy")
                .ok_or("lod1.npz missing base_shape.npy")?,
        )?;
        let vcount = expect_shape2(&base_npy, 3, "base_shape")?;
        let base_shape = bytes_to_vec3(&base_npy.data, &base_npy.descr, vcount)?;

        let faces_npy = parse_npy(
            lod1_zip
                .get("faces.npy")
                .ok_or("lod1.npz missing faces.npy")?,
        )?;
        let fcount = expect_shape2(&faces_npy, 3, "faces")?;
        let faces = bytes_to_u32x3(&faces_npy.data, &faces_npy.descr, fcount)?;

        let uv_npy = parse_npy(
            lod1_zip
                .get("texcoords.npy")
                .ok_or("lod1.npz missing texcoords.npy")?,
        )?;
        let ucount = expect_shape2(&uv_npy, 2, "texcoords")?;
        let texcoords = bytes_to_vec2(&uv_npy.data, &uv_npy.descr, ucount)?;

        let uvf_npy = parse_npy(
            lod1_zip
                .get("texcoord_faces.npy")
                .ok_or("lod1.npz missing texcoord_faces.npy")?,
        )?;
        let ufcount = expect_shape2(&uvf_npy, 3, "texcoord_faces")?;
        if ufcount != fcount {
            return Err(format!(
                "texcoord_faces count {ufcount} != faces count {fcount}"
            ));
        }
        let texcoord_faces = bytes_to_u32x3(&uvf_npy.data, &uvf_npy.descr, ufcount)?;

        let sv_npy = parse_npy(
            lod1_zip
                .get("shape_vectors.npy")
                .ok_or("lod1.npz missing shape_vectors.npy")?,
        )?;
        if sv_npy.shape.len() != 3 || sv_npy.shape[1] != vcount || sv_npy.shape[2] != 3 {
            return Err(format!(
                "unexpected shape_vectors shape {:?} (expected [K, {vcount}, 3])",
                sv_npy.shape
            ));
        }
        let total_sv = sv_npy.shape[0];
        let shape_vectors = bytes_to_vec3(&sv_npy.data, &sv_npy.descr, total_sv * vcount)?;
        let identity_count = IDENTITY_COUNT.min(total_sv);
        let expression_count = total_sv.saturating_sub(identity_count);

        let si_npy = parse_npy(
            lod1_zip
                .get("skin_indices.npy")
                .ok_or("lod1.npz missing skin_indices.npy")?,
        )?;
        let si_v = expect_shape2(&si_npy, 8, "skin_indices")?;
        if si_v != vcount {
            return Err(format!("skin_indices len {si_v} != {vcount}"));
        }
        let skin_indices = bytes_to_u16x8(&si_npy.data, &si_npy.descr, vcount)?;

        let sw_npy = parse_npy(
            lod1_zip
                .get("skin_weights.npy")
                .ok_or("lod1.npz missing skin_weights.npy")?,
        )?;
        let sw_v = expect_shape2(&sw_npy, 8, "skin_weights")?;
        if sw_v != vcount {
            return Err(format!("skin_weights len {sw_v} != {vcount}"));
        }
        let skin_weights = bytes_to_f32x8(&sw_npy.data, &sw_npy.descr, vcount)?;

        // Rig fields
        let jn_npy = parse_npy(
            rig_zip
                .get("joint_names.npy")
                .ok_or("rig.npz missing joint_names.npy")?,
        )?;
        let joint_names = bytes_to_strings(&jn_npy)?;
        let jcount = joint_names.len();

        let jp_npy = parse_npy(
            rig_zip
                .get("joint_parents.npy")
                .ok_or("rig.npz missing joint_parents.npy")?,
        )?;
        let joint_parents = bytes_to_i32(&jp_npy.data, &jp_npy.descr, jcount)?;

        let jo_npy = parse_npy(
            rig_zip
                .get("joint_offsets.npy")
                .ok_or("rig.npz missing joint_offsets.npy")?,
        )?;
        let jo_n = expect_shape2(&jo_npy, 3, "joint_offsets")?;
        if jo_n != jcount {
            return Err(format!("joint_offsets len {jo_n} != {jcount}"));
        }
        let offsets = bytes_to_vec3(&jo_npy.data, &jo_npy.descr, jcount)?;

        let jr_npy = parse_npy(
            rig_zip
                .get("joint_prerotations.npy")
                .ok_or("rig.npz missing joint_prerotations.npy")?,
        )?;
        let jr_n = expect_shape2(&jr_npy, 4, "joint_prerotations")?;
        if jr_n != jcount {
            return Err(format!("joint_prerotations len {jr_n} != {jcount}"));
        }
        let prerots = bytes_to_vec4(&jr_npy.data, &jr_npy.descr, jcount)?;

        let joint_world_pos = compute_world_joint_positions(&offsets, &prerots, &joint_parents);

        if base_shape.len() != MHR_V122_VERTICES || faces.len() != MHR_V122_FACES {
            return Err(format!(
                "unsupported MHR topology: got {} verts / {} faces, expected MHR v1.2.2 LOD1 ({} verts / {} faces)",
                base_shape.len(),
                faces.len(),
                MHR_V122_VERTICES,
                MHR_V122_FACES
            ));
        }
        let topology_blake3 = compute_topology_blake3(&faces, &texcoord_faces);

        Ok(Self {
            mhr_version: "mhr-1.2.2".to_string(),
            topology_blake3,
            lod1_blake3,
            rig_blake3,
            lod1_sha256,
            rig_sha256,
            base_shape,
            faces,
            texcoords,
            texcoord_faces,
            identity_count,
            expression_count,
            shape_vectors,
            skin_indices,
            skin_weights,
            joint_names,
            joint_parents,
            joint_world_pos,
        })
    }

    /// Serializes this pack to a compact `lz4_flex`-compressed binary `.mhrpack`.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity(1024 * 1024);
        write_str(&mut raw, &self.mhr_version);
        write_str(&mut raw, &self.topology_blake3);
        write_str(&mut raw, &self.lod1_blake3);
        write_str(&mut raw, &self.rig_blake3);
        write_str(&mut raw, &self.lod1_sha256);
        write_str(&mut raw, &self.rig_sha256);
        write_u32(&mut raw, self.base_shape.len() as u32);
        write_u32(&mut raw, self.faces.len() as u32);
        write_u32(&mut raw, self.texcoords.len() as u32);
        write_u32(&mut raw, self.identity_count as u32);
        write_u32(&mut raw, self.expression_count as u32);
        write_u32(&mut raw, self.joint_names.len() as u32);

        for p in &self.base_shape {
            for c in p {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        for f in &self.faces {
            for c in f {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        for uv in &self.texcoords {
            raw.extend_from_slice(&uv[0].to_le_bytes());
            raw.extend_from_slice(&uv[1].to_le_bytes());
        }
        for f in &self.texcoord_faces {
            for c in f {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        for d in &self.shape_vectors {
            for c in d {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        for si in &self.skin_indices {
            for c in si {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        for sw in &self.skin_weights {
            for c in sw {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        for name in &self.joint_names {
            write_str(&mut raw, name);
        }
        for &p in &self.joint_parents {
            raw.extend_from_slice(&p.to_le_bytes());
        }
        for p in &self.joint_world_pos {
            for c in p {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }

        let compressed = lz4_flex::compress_prepend_size(&raw);
        let mut out = Vec::with_capacity(MHRPACK_MAGIC.len() + compressed.len());
        out.extend_from_slice(MHRPACK_MAGIC);
        out.extend_from_slice(&compressed);
        out
    }

    /// Deserializes a `.mhrpack` binary buffer.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < MHRPACK_MAGIC.len() + 4 || &bytes[..8] != MHRPACK_MAGIC {
            return Err("invalid .mhrpack magic header (expected MHRPACK2)".into());
        }
        let declared_size = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        if declared_size > MAX_MHRPACK_RAW_BYTES {
            return Err(format!(
                ".mhrpack decompressed size {declared_size} exceeds safety cap ({MAX_MHRPACK_RAW_BYTES})"
            ));
        }
        let raw = lz4_flex::decompress(&bytes[12..], declared_size)
            .map_err(|e| format!("decompressing .mhrpack: {e}"))?;
        let mut cur = 0usize;

        let mhr_version = read_str(&raw, &mut cur)?;
        let topology_blake3 = read_str(&raw, &mut cur)?;
        let lod1_blake3 = read_str(&raw, &mut cur)?;
        let rig_blake3 = read_str(&raw, &mut cur)?;
        let lod1_sha256 = read_str(&raw, &mut cur)?;
        let rig_sha256 = read_str(&raw, &mut cur)?;
        let vcount = read_u32(&raw, &mut cur)? as usize;
        let fcount = read_u32(&raw, &mut cur)? as usize;
        let ucount = read_u32(&raw, &mut cur)? as usize;
        let identity_count = read_u32(&raw, &mut cur)? as usize;
        let expression_count = read_u32(&raw, &mut cur)? as usize;
        let jcount = read_u32(&raw, &mut cur)? as usize;
        let total_sv = identity_count
            .checked_add(expression_count)
            .ok_or("shape vector count overflow")?;

        let base_shape = read_vec3_slice(&raw, &mut cur, vcount)?;
        let faces = read_u32x3_slice(&raw, &mut cur, fcount)?;
        let texcoords = read_vec2_slice(&raw, &mut cur, ucount)?;
        let texcoord_faces = read_u32x3_slice(&raw, &mut cur, fcount)?;
        let shape_vectors = read_vec3_slice(&raw, &mut cur, total_sv * vcount)?;
        let skin_indices = read_u16x8_slice(&raw, &mut cur, vcount)?;
        let skin_weights = read_f32x8_slice(&raw, &mut cur, vcount)?;
        let mut joint_names = Vec::with_capacity(jcount);
        for _ in 0..jcount {
            joint_names.push(read_str(&raw, &mut cur)?);
        }
        let mut joint_parents = Vec::with_capacity(jcount);
        for _ in 0..jcount {
            joint_parents.push(read_i32(&raw, &mut cur)?);
        }
        let joint_world_pos = read_vec3_slice(&raw, &mut cur, jcount)?;

        let actual_topo = compute_topology_blake3(&faces, &texcoord_faces);
        if actual_topo != topology_blake3 {
            return Err(format!(
                ".mhrpack topology hash mismatch (header={topology_blake3}, actual={actual_topo})"
            ));
        }
        if mhr_version != "synthetic-v1"
            && (mhr_version != "mhr-1.2.2"
                || base_shape.len() != MHR_V122_VERTICES
                || faces.len() != MHR_V122_FACES)
        {
            return Err(format!(
                "unsupported .mhrpack version/topology: {mhr_version} ({} verts / {} faces)",
                base_shape.len(),
                faces.len()
            ));
        }

        Ok(Self {
            mhr_version,
            topology_blake3,
            lod1_blake3,
            rig_blake3,
            lod1_sha256,
            rig_sha256,
            base_shape,
            faces,
            texcoords,
            texcoord_faces,
            identity_count,
            expression_count,
            shape_vectors,
            skin_indices,
            skin_weights,
            joint_names,
            joint_parents,
            joint_world_pos,
        })
    }

    pub fn save(&self, path: &Path) -> Result<usize, String> {
        let bytes = self.to_bytes();
        odyssey_mdl::write_file_atomic(path, &bytes)?;
        Ok(bytes.len())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        Self::from_bytes(&bytes)
    }

    /// Builds a compact, watertight, anatomically proportioned synthetic humanoid
    /// matching MHR v1.2.2's coordinate system (`Y`-up, `+Z`-forward, cm, `172 cm` tall)
    /// and joint names so unit and integration tests run hermetically without external `.npz` files.
    pub fn synthetic_test_fixture() -> Self {
        let joint_names: Vec<String> = vec![
            "body_world",
            "root",
            "c_spine0",
            "c_spine1",
            "c_spine2",
            "c_spine3",
            "c_neck",
            "c_neck_twist1_proc",
            "c_head",
            "c_jaw",
            "l_eye",
            "r_eye",
            "l_clavicle",
            "l_uparm",
            "l_lowarm",
            "l_wrist",
            "r_clavicle",
            "r_uparm",
            "r_lowarm",
            "r_wrist",
            "l_upleg",
            "l_lowleg",
            "l_foot",
            "r_upleg",
            "r_lowleg",
            "r_foot",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let joint_parents = vec![
            -1, 0, 1, 2, 3, 4, 5, 6, 6, 8, 8, 8, 5, 12, 13, 14, 5, 16, 17, 18, 1, 20, 21, 1, 23, 24,
        ];
        let joint_world_pos = vec![
            [0.0, 0.0, 0.0],
            [0.0, 92.4, 0.0],
            [0.0, 94.4, -3.2],
            [0.0, 105.5, -2.1],
            [0.0, 116.4, -4.7],
            [0.0, 134.8, -3.7],
            [0.0, 144.2, 0.7],
            [0.0, 148.9, 2.1],
            [0.0, 153.7, 3.5],
            [0.0, 155.5, 5.4],
            [3.21, 162.53, 10.53],
            [-3.21, 162.53, 10.53],
            [2.8, 140.5, 6.3],
            [17.0, 138.0, 1.0],
            [36.0, 118.0, 0.0],
            [52.0, 96.0, 2.0],
            [-2.8, 140.5, 6.3],
            [-17.0, 138.0, 1.0],
            [-36.0, 118.0, 0.0],
            [-52.0, 96.0, 2.0],
            [10.0, 88.0, 0.0],
            [12.0, 48.0, 0.0],
            [14.0, 7.4, -4.0],
            [-10.0, 88.0, 0.0],
            [-12.0, 48.0, 0.0],
            [-14.0, 7.4, -4.0],
        ];

        // Build a closed multi-part humanoid shell (torso+head ellipsoid + limbs) with clean UVs
        let mut base_shape = Vec::new();
        let mut texcoords = Vec::new();
        let mut faces = Vec::new();
        let mut skin_indices = Vec::new();
        let mut skin_weights = Vec::new();

        // Main torso/neck/head loft (y = 85..172 cm, 24 radial x 32 vertical rings)
        let n_rad = 24usize;
        let n_h = 32usize;
        for ih in 0..=n_h {
            let t = ih as f32 / n_h as f32;
            let y = 85.0 + t * 87.5;
            // Realistic waist -> chest -> shoulders -> neck -> head profile
            let (rx, rz, cz) = if y < 100.0 {
                let u = (y - 85.0) / 15.0;
                (16.0 - u * 2.5, 10.5 - u * 1.0, 0.0)
            } else if y < 138.0 {
                let u = (y - 100.0) / 38.0;
                (13.5 + u * 4.5, 9.5 + u * 2.0, 0.5)
            } else if y < 144.0 {
                let u = (y - 138.0) / 6.0;
                (
                    18.0 * (1.0 - u) + 5.6 * u,
                    11.5 * (1.0 - u) + 5.6 * u,
                    1.5 * u,
                )
            } else if y < 151.0 {
                (5.4, 5.6, 2.0)
            } else {
                // Head ellipsoid centered at (0, 161.5, 4.5)
                let dy = ((y - 161.5) / 11.0).clamp(-0.98, 0.98);
                let s = (1.0 - dy * dy).sqrt().max(0.08);
                (7.8 * s, 9.6 * s, 4.2)
            };
            let v_uv = if y >= 142.0 {
                0.02 + (172.5 - y) / 31.0 * 0.50
            } else {
                0.55 + (142.0 - y) / 57.0 * 0.42
            };
            for ir in 0..n_rad {
                let ang = (ir as f32 / n_rad as f32) * std::f32::consts::TAU;
                let x = rx * ang.sin();
                let z = cz + rz * ang.cos();
                base_shape.push([x, y, z]);
                let u_uv = if y >= 142.0 {
                    0.02 + (ir as f32 / n_rad as f32) * 0.46
                } else {
                    0.52 + (ir as f32 / n_rad as f32) * 0.46
                };
                texcoords.push([u_uv, v_uv]);
                let mut si = [0u16; 8];
                let mut sw = [0.0f32; 8];
                if (151.0..=157.0).contains(&y) && z > 6.5 {
                    si[0] = 9; // c_jaw
                    sw[0] = 0.85;
                    si[1] = 8; // c_head
                    sw[1] = 0.15;
                } else if y >= 150.0 {
                    si[0] = 8; // c_head
                    sw[0] = 1.0;
                } else if y >= 142.0 {
                    si[0] = 7; // c_neck_twist1_proc
                    sw[0] = 0.6;
                    si[1] = 6; // c_neck
                    sw[1] = 0.4;
                } else if y >= 122.0 {
                    si[0] = 5; // c_spine3
                    sw[0] = 1.0;
                } else if y >= 104.0 {
                    si[0] = 3; // c_spine1
                    sw[0] = 1.0;
                } else {
                    si[0] = 1; // root
                    sw[0] = 1.0;
                }
                skin_indices.push(si);
                skin_weights.push(sw);
            }
        }
        for ih in 0..n_h {
            for ir in 0..n_rad {
                let ir1 = (ir + 1) % n_rad;
                let a0 = (ih * n_rad + ir) as u32;
                let b0 = (ih * n_rad + ir1) as u32;
                let a1 = ((ih + 1) * n_rad + ir) as u32;
                let b1 = ((ih + 1) * n_rad + ir1) as u32;
                faces.push([a0, b0, b1]);
                faces.push([a0, b1, a1]);
            }
        }

        // Add closed legs & arms cylinders so body + equipment + dismemberment tests have full limbs
        let mut add_limb = |p0: [f32; 3], p1: [f32; 3], r0: f32, r1: f32, j0: u16, j1: u16| {
            let base_v = base_shape.len() as u32;
            let segs = 12usize;
            let rings = 8usize;
            let axis = Vec3::from_array(p1) - Vec3::from_array(p0);
            let dir = axis.normalize_or(Vec3::NEG_Y);
            let up_ref = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
            let u_ax = dir.cross(up_ref).normalize();
            let v_ax = dir.cross(u_ax).normalize();
            for irg in 0..=rings {
                let t = irg as f32 / rings as f32;
                let c = Vec3::from_array(p0).lerp(Vec3::from_array(p1), t);
                let r = r0 * (1.0 - t) + r1 * t;
                for isg in 0..segs {
                    let a = (isg as f32 / segs as f32) * std::f32::consts::TAU;
                    let pt = c + (u_ax * a.cos() + v_ax * a.sin()) * r;
                    base_shape.push(pt.to_array());
                    texcoords.push([0.55 + (isg as f32 / segs as f32) * 0.4, 0.55 + t * 0.4]);
                    let mut si = [0u16; 8];
                    let mut sw = [0.0f32; 8];
                    si[0] = j0;
                    sw[0] = 1.0 - t;
                    si[1] = j1;
                    sw[1] = t;
                    skin_indices.push(si);
                    skin_weights.push(sw);
                }
            }
            for irg in 0..rings {
                for isg in 0..segs {
                    let s1 = (isg + 1) % segs;
                    let a0 = base_v + (irg * segs + isg) as u32;
                    let b0 = base_v + (irg * segs + s1) as u32;
                    let a1 = base_v + ((irg + 1) * segs + isg) as u32;
                    let b1 = base_v + ((irg + 1) * segs + s1) as u32;
                    faces.push([a0, b0, b1]);
                    faces.push([a0, b1, a1]);
                }
            }
        };
        // Left & right legs
        add_limb([10.0, 88.0, 0.0], [14.0, 4.0, -2.0], 8.0, 4.5, 20, 21);
        add_limb([-10.0, 88.0, 0.0], [-14.0, 4.0, -2.0], 8.0, 4.5, 23, 24);
        // Left & right arms
        add_limb([17.0, 138.0, 1.0], [52.0, 96.0, 2.0], 5.2, 3.2, 13, 14);
        add_limb([-17.0, 138.0, 1.0], [-52.0, 96.0, 2.0], 5.2, 3.2, 17, 18);

        let vcount = base_shape.len();
        let texcoord_faces = faces.clone();

        // Populate 45 identity + 72 expression vectors with smooth synthetic anatomical displacements
        let mut shape_vectors = vec![[0.0f32; 3]; SHAPE_VECTOR_COUNT * vcount];
        for (vi, p) in base_shape.iter().enumerate() {
            // id[0]: overall build/width
            shape_vectors[vi] = [p[0] * 0.14, 0.0, p[2] * 0.12];
            // id[1]: height stretch
            shape_vectors[vcount + vi] = [0.0, (p[1] - 85.0) * 0.08, 0.0];
            // id[20]: pure head width (y > 142)
            if p[1] > 142.0 {
                shape_vectors[20 * vcount + vi] = [p[0] * 0.08, 0.0, 0.0];
            }
            // expr[24] (jaw drop): lower face y in [150, 156], z > 5
            if (149.0..=156.5).contains(&p[1]) && p[2] > 5.0 {
                shape_vectors[(IDENTITY_COUNT + 24) * vcount + vi] = [0.0, -2.5, -1.2];
            }
            // expr[14] (L eye blink) & expr[15] (R eye blink)
            if (161.0..=165.0).contains(&p[1]) && p[2] > 8.0 {
                if p[0] > 0.8 {
                    shape_vectors[(IDENTITY_COUNT + 14) * vcount + vi] = [0.0, -0.8, 0.0];
                } else if p[0] < -0.8 {
                    shape_vectors[(IDENTITY_COUNT + 15) * vcount + vi] = [0.0, -0.8, 0.0];
                }
            }
        }

        let topology_blake3 = compute_topology_blake3(&faces, &texcoord_faces);
        Self {
            mhr_version: "synthetic-v1".to_string(),
            topology_blake3,
            lod1_blake3: "synthetic".to_string(),
            rig_blake3: "synthetic".to_string(),
            lod1_sha256: "synthetic".to_string(),
            rig_sha256: "synthetic".to_string(),
            base_shape,
            faces,
            texcoords,
            texcoord_faces,
            identity_count: IDENTITY_COUNT,
            expression_count: EXPRESSION_COUNT,
            shape_vectors,
            skin_indices,
            skin_weights,
            joint_names,
            joint_parents,
            joint_world_pos,
        }
    }
}

// ---------------------------------------------------------------------------
// Minimal Pure-Rust ZIP (Standard + ZIP64 + Deflate) & NumPy `.npy` Reader
// ---------------------------------------------------------------------------

struct NpyArray {
    descr: String,
    shape: Vec<usize>,
    data: Vec<u8>,
}

fn read_zip_entries(bytes: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    if bytes.len() < 22 {
        return Err("ZIP archive too small".into());
    }
    // Locate EOCD signature `0x06054b50` scanning backward from EOF (max 65557 bytes)
    let search_start = bytes.len().saturating_sub(65557);
    let mut eocd_off = None;
    for i in (search_start..=bytes.len() - 22).rev() {
        if &bytes[i..i + 4] == b"PK\x05\x06" {
            eocd_off = Some(i);
            break;
        }
    }
    let eocd_off = eocd_off.ok_or("ZIP EOCD signature not found")?;
    let mut total_entries = u16::from_le_bytes([bytes[eocd_off + 10], bytes[eocd_off + 11]]) as u64;
    let mut cd_offset = u32::from_le_bytes([
        bytes[eocd_off + 16],
        bytes[eocd_off + 17],
        bytes[eocd_off + 18],
        bytes[eocd_off + 19],
    ]) as u64;

    // Handle ZIP64 EOCD locator (`PK\x06\x07`) immediately preceding EOCD
    if eocd_off >= 20 && &bytes[eocd_off - 20..eocd_off - 16] == b"PK\x06\x07" {
        let loc = eocd_off - 20;
        let z64_off = u64::from_le_bytes(bytes[loc + 8..loc + 16].try_into().unwrap()) as usize;
        if z64_off + 56 <= bytes.len() && &bytes[z64_off..z64_off + 4] == b"PK\x06\x06" {
            total_entries =
                u64::from_le_bytes(bytes[z64_off + 32..z64_off + 40].try_into().unwrap());
            cd_offset = u64::from_le_bytes(bytes[z64_off + 48..z64_off + 56].try_into().unwrap());
        }
    }

    let mut entries = HashMap::new();
    let mut off = cd_offset as usize;
    for _ in 0..total_entries {
        if off + 46 > bytes.len() || &bytes[off..off + 4] != b"PK\x01\x02" {
            return Err(format!("invalid ZIP central directory entry at {off}"));
        }
        let method = u16::from_le_bytes([bytes[off + 10], bytes[off + 11]]);
        let mut comp_size =
            u32::from_le_bytes(bytes[off + 20..off + 24].try_into().unwrap()) as u64;
        let mut uncomp_size =
            u32::from_le_bytes(bytes[off + 24..off + 28].try_into().unwrap()) as u64;
        let name_len = u16::from_le_bytes([bytes[off + 28], bytes[off + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[off + 30], bytes[off + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[off + 32], bytes[off + 33]]) as usize;
        let mut local_off =
            u32::from_le_bytes(bytes[off + 42..off + 46].try_into().unwrap()) as u64;

        let name_start = off + 46;
        let extra_start = name_start
            .checked_add(name_len)
            .ok_or("ZIP filename length overflow")?;
        if extra_start > bytes.len() {
            return Err(format!("ZIP filename slice out of bounds at {off}"));
        }
        let name = String::from_utf8_lossy(&bytes[name_start..extra_start]).into_owned();

        // Parse ZIP64 extra field `0x0001` if any 32-bit field is sentinel `0xFFFF_FFFF`
        if comp_size == 0xFFFF_FFFF || uncomp_size == 0xFFFF_FFFF || local_off == 0xFFFF_FFFF {
            let mut epos = extra_start;
            let eend = extra_start + extra_len;
            while epos + 4 <= eend && eend <= bytes.len() {
                let tag = u16::from_le_bytes([bytes[epos], bytes[epos + 1]]);
                let sz = u16::from_le_bytes([bytes[epos + 2], bytes[epos + 3]]) as usize;
                let mut fpos = epos + 4;
                if tag == 0x0001 {
                    if uncomp_size == 0xFFFF_FFFF && fpos + 8 <= epos + 4 + sz {
                        uncomp_size = u64::from_le_bytes(bytes[fpos..fpos + 8].try_into().unwrap());
                        fpos += 8;
                    }
                    if comp_size == 0xFFFF_FFFF && fpos + 8 <= epos + 4 + sz {
                        comp_size = u64::from_le_bytes(bytes[fpos..fpos + 8].try_into().unwrap());
                        fpos += 8;
                    }
                    if local_off == 0xFFFF_FFFF && fpos + 8 <= epos + 4 + sz {
                        local_off = u64::from_le_bytes(bytes[fpos..fpos + 8].try_into().unwrap());
                    }
                    break;
                }
                epos += 4 + sz;
            }
        }

        off = extra_start + extra_len + comment_len;

        let lo = local_off as usize;
        if lo + 30 > bytes.len() || &bytes[lo..lo + 4] != b"PK\x03\x04" {
            return Err(format!("invalid ZIP local header for {name}"));
        }
        let l_name_len = u16::from_le_bytes([bytes[lo + 26], bytes[lo + 27]]) as usize;
        let l_extra_len = u16::from_le_bytes([bytes[lo + 28], bytes[lo + 29]]) as usize;
        let data_start = lo + 30 + l_name_len + l_extra_len;
        let data_end = data_start + comp_size as usize;
        if data_end > bytes.len() {
            return Err(format!("ZIP entry {name} out of bounds"));
        }
        let payload = match method {
            0 => bytes[data_start..data_end].to_vec(),
            8 => {
                let limit = (uncomp_size as usize).clamp(1024, MAX_ZIP_ENTRY_BYTES);
                miniz_oxide::inflate::decompress_to_vec_with_limit(
                    &bytes[data_start..data_end],
                    limit,
                )
                .map_err(|e| format!("deflate error in {name}: {e:?}"))?
            }
            other => {
                return Err(format!(
                    "unsupported ZIP compression method {other} in {name}"
                ));
            }
        };
        entries.insert(name, payload);
    }
    Ok(entries)
}

fn parse_npy(bytes: &[u8]) -> Result<NpyArray, String> {
    if bytes.len() < 10 || &bytes[0..6] != b"\x93NUMPY" {
        return Err("invalid .npy magic header".into());
    }
    let major = bytes[6];
    let (hdr_len, hdr_start) = match major {
        1 => (u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 10usize),
        2 | 3 => {
            if bytes.len() < 12 {
                return Err("truncated .npy v2/v3 header".into());
            }
            (
                u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
                12usize,
            )
        }
        other => return Err(format!("unsupported .npy major version {other}")),
    };
    let data_start = hdr_start + hdr_len;
    if data_start > bytes.len() {
        return Err("truncated .npy header body".into());
    }
    let hdr = std::str::from_utf8(&bytes[hdr_start..data_start])
        .map_err(|e| format!("non-UTF8 .npy header: {e}"))?;

    if hdr.contains("'fortran_order': True") || hdr.contains("\"fortran_order\": True") {
        return Err("Fortran-order .npy arrays are not supported".into());
    }
    let descr = extract_quoted_field(hdr, "descr")
        .ok_or_else(|| format!("missing descr in .npy header: {hdr}"))?;
    let shape =
        extract_shape_tuple(hdr).ok_or_else(|| format!("missing shape in .npy header: {hdr}"))?;

    Ok(NpyArray {
        descr,
        shape,
        data: bytes[data_start..].to_vec(),
    })
}

fn extract_quoted_field(hdr: &str, key: &str) -> Option<String> {
    let idx = hdr.find(key)?;
    let rest = &hdr[idx + key.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let quote = after.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let inner = &after[1..];
    let end = inner.find(quote)?;
    Some(inner[..end].to_string())
}

fn extract_shape_tuple(hdr: &str) -> Option<Vec<usize>> {
    let idx = hdr.find("shape")?;
    let rest = &hdr[idx + 5..];
    let open = rest.find('(')?;
    let close = rest[open + 1..].find(')')?;
    let inner = rest[open + 1..open + 1 + close].trim();
    if inner.is_empty() {
        return Some(Vec::new());
    }
    let mut dims = Vec::new();
    for part in inner.split(',') {
        let p = part.trim();
        if !p.is_empty() {
            dims.push(p.parse::<usize>().ok()?);
        }
    }
    Some(dims)
}

fn expect_shape2(npy: &NpyArray, cols: usize, label: &str) -> Result<usize, String> {
    if npy.shape.len() != 2 || npy.shape[1] != cols {
        return Err(format!(
            "{label}: unexpected shape {:?} (expected [N, {cols}])",
            npy.shape
        ));
    }
    Ok(npy.shape[0])
}

fn read_f32_elem(data: &[u8], descr: &str, idx: usize) -> Result<f32, String> {
    match descr {
        "<f4" | "=f4" => {
            let o = idx * 4;
            Ok(f32::from_le_bytes(
                data.get(o..o + 4)
                    .ok_or("f32 out of bounds")?
                    .try_into()
                    .unwrap(),
            ))
        }
        "<f8" | "=f8" => {
            let o = idx * 8;
            Ok(f64::from_le_bytes(
                data.get(o..o + 8)
                    .ok_or("f64 out of bounds")?
                    .try_into()
                    .unwrap(),
            ) as f32)
        }
        other => Err(format!("unsupported float dtype {other}")),
    }
}

fn read_int_elem(data: &[u8], descr: &str, idx: usize) -> Result<i64, String> {
    match descr {
        "|i1" | "<i1" | "=i1" => Ok(*data.get(idx).ok_or("i8 out of bounds")? as i8 as i64),
        "|u1" | "<u1" | "=u1" => Ok(i64::from(*data.get(idx).ok_or("u8 out of bounds")?)),
        "<i2" | "=i2" => {
            let o = idx * 2;
            Ok(i16::from_le_bytes(
                data.get(o..o + 2)
                    .ok_or("i16 out of bounds")?
                    .try_into()
                    .unwrap(),
            ) as i64)
        }
        "<u2" | "=u2" => {
            let o = idx * 2;
            Ok(u16::from_le_bytes(
                data.get(o..o + 2)
                    .ok_or("u16 out of bounds")?
                    .try_into()
                    .unwrap(),
            ) as i64)
        }
        "<i4" | "=i4" => {
            let o = idx * 4;
            Ok(i32::from_le_bytes(
                data.get(o..o + 4)
                    .ok_or("i32 out of bounds")?
                    .try_into()
                    .unwrap(),
            ) as i64)
        }
        "<i8" | "=i8" => {
            let o = idx * 8;
            Ok(i64::from_le_bytes(
                data.get(o..o + 8)
                    .ok_or("i64 out of bounds")?
                    .try_into()
                    .unwrap(),
            ))
        }
        "<u4" | "=u4" => {
            let o = idx * 4;
            Ok(u32::from_le_bytes(
                data.get(o..o + 4)
                    .ok_or("u32 out of bounds")?
                    .try_into()
                    .unwrap(),
            ) as i64)
        }
        "<u8" | "=u8" => {
            let o = idx * 8;
            let v = u64::from_le_bytes(
                data.get(o..o + 8)
                    .ok_or("u64 out of bounds")?
                    .try_into()
                    .unwrap(),
            );
            i64::try_from(v).map_err(|_| "u64 exceeds i64::MAX".to_string())
        }
        other => Err(format!("unsupported int dtype {other}")),
    }
}

fn bytes_to_vec2(data: &[u8], descr: &str, count: usize) -> Result<Vec<[f32; 2]>, String> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        out.push([
            read_f32_elem(data, descr, i * 2)?,
            read_f32_elem(data, descr, i * 2 + 1)?,
        ]);
    }
    Ok(out)
}

fn bytes_to_vec3(data: &[u8], descr: &str, count: usize) -> Result<Vec<[f32; 3]>, String> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        out.push([
            read_f32_elem(data, descr, i * 3)?,
            read_f32_elem(data, descr, i * 3 + 1)?,
            read_f32_elem(data, descr, i * 3 + 2)?,
        ]);
    }
    Ok(out)
}

fn bytes_to_vec4(data: &[u8], descr: &str, count: usize) -> Result<Vec<[f32; 4]>, String> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        out.push([
            read_f32_elem(data, descr, i * 4)?,
            read_f32_elem(data, descr, i * 4 + 1)?,
            read_f32_elem(data, descr, i * 4 + 2)?,
            read_f32_elem(data, descr, i * 4 + 3)?,
        ]);
    }
    Ok(out)
}

fn bytes_to_u32x3(data: &[u8], descr: &str, count: usize) -> Result<Vec<[u32; 3]>, String> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        out.push([
            read_int_elem(data, descr, i * 3)? as u32,
            read_int_elem(data, descr, i * 3 + 1)? as u32,
            read_int_elem(data, descr, i * 3 + 2)? as u32,
        ]);
    }
    Ok(out)
}

fn bytes_to_u16x8(data: &[u8], descr: &str, count: usize) -> Result<Vec<[u16; 8]>, String> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let mut row = [0u16; 8];
        for (k, slot) in row.iter_mut().enumerate() {
            let v = read_int_elem(data, descr, i * 8 + k)?;
            *slot = if v < 0 {
                0
            } else {
                v.min(i64::from(u16::MAX)) as u16
            };
        }
        out.push(row);
    }
    Ok(out)
}

fn bytes_to_f32x8(data: &[u8], descr: &str, count: usize) -> Result<Vec<[f32; 8]>, String> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let mut row = [0.0f32; 8];
        for (k, slot) in row.iter_mut().enumerate() {
            *slot = read_f32_elem(data, descr, i * 8 + k)?;
        }
        out.push(row);
    }
    Ok(out)
}

fn bytes_to_i32(data: &[u8], descr: &str, count: usize) -> Result<Vec<i32>, String> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        out.push(read_int_elem(data, descr, i)? as i32);
    }
    Ok(out)
}

fn bytes_to_strings(npy: &NpyArray) -> Result<Vec<String>, String> {
    let count = *npy.shape.first().ok_or("empty string array shape")?;
    let mut out = Vec::with_capacity(count);
    if let Some(rest) = npy
        .descr
        .strip_prefix("<U")
        .or_else(|| npy.descr.strip_prefix("=U"))
    {
        let chars_per = rest
            .parse::<usize>()
            .map_err(|_| format!("invalid unicode dtype {}", npy.descr))?;
        let stride = chars_per * 4;
        for i in 0..count {
            let slice = npy
                .data
                .get(i * stride..(i + 1) * stride)
                .ok_or("unicode string slice out of bounds")?;
            let mut s = String::new();
            for chunk in slice.as_chunks::<4>().0 {
                let cp = u32::from_le_bytes(*chunk);
                if cp == 0 {
                    break;
                }
                if let Some(ch) = char::from_u32(cp) {
                    s.push(ch);
                }
            }
            out.push(s);
        }
    } else if let Some(rest) = npy
        .descr
        .strip_prefix("|S")
        .or_else(|| npy.descr.strip_prefix("<S"))
    {
        let stride = rest
            .parse::<usize>()
            .map_err(|_| format!("invalid byte-string dtype {}", npy.descr))?;
        for i in 0..count {
            let slice = npy
                .data
                .get(i * stride..(i + 1) * stride)
                .ok_or("byte string slice out of bounds")?;
            let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            out.push(String::from_utf8_lossy(&slice[..end]).into_owned());
        }
    } else {
        return Err(format!("unsupported string dtype {}", npy.descr));
    }
    Ok(out)
}

fn compute_world_joint_positions(
    offsets: &[[f32; 3]],
    prerots: &[[f32; 4]],
    parents: &[i32],
) -> Vec<[f32; 3]> {
    let n = offsets.len();
    let mut world_r = vec![Quat::IDENTITY; n];
    let mut world_t = vec![Vec3::ZERO; n];
    let mut done = vec![false; n];

    #[allow(clippy::too_many_arguments)]
    fn resolve(
        i: usize,
        offsets: &[[f32; 3]],
        prerots: &[[f32; 4]],
        parents: &[i32],
        world_r: &mut [Quat],
        world_t: &mut [Vec3],
        done: &mut [bool],
        depth: usize,
    ) {
        if done[i] || depth > 256 {
            return;
        }
        let q =
            Quat::from_xyzw(prerots[i][0], prerots[i][1], prerots[i][2], prerots[i][3]).normalize();
        let t = Vec3::from_array(offsets[i]);
        let p = parents[i];
        if p < 0 || (p as usize) >= offsets.len() || (p as usize) == i {
            world_r[i] = q;
            world_t[i] = t;
        } else {
            let pi = p as usize;
            resolve(
                pi,
                offsets,
                prerots,
                parents,
                world_r,
                world_t,
                done,
                depth + 1,
            );
            world_r[i] = (world_r[pi] * q).normalize();
            world_t[i] = world_t[pi] + world_r[pi] * t;
        }
        done[i] = true;
    }

    for i in 0..n {
        resolve(
            i,
            offsets,
            prerots,
            parents,
            &mut world_r,
            &mut world_t,
            &mut done,
            0,
        );
    }
    world_t.into_iter().map(|v| v.to_array()).collect()
}

fn compute_topology_blake3(faces: &[[u32; 3]], uv_faces: &[[u32; 3]]) -> String {
    let mut h = blake3::Hasher::new();
    h.update(&(faces.len() as u64).to_le_bytes());
    for f in faces {
        for c in f {
            h.update(&c.to_le_bytes());
        }
    }
    h.update(&(uv_faces.len() as u64).to_le_bytes());
    for f in uv_faces {
        for c in f {
            h.update(&c.to_le_bytes());
        }
    }
    h.finalize().to_hex().to_string()
}

/// Pure-Rust SHA-256 hex digest (FIPS 180-4) so NOTICE records verifiable SHA-256 hashes
/// alongside BLAKE3 without adding any external crypto crate.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut padded = Vec::with_capacity((data.len() + 9 + 63) & !63);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut hex = String::with_capacity(64);
    for word in h {
        use std::fmt::Write as _;
        let _ = write!(hex, "{word:08x}");
    }
    hex
}

// ---------------------------------------------------------------------------
// Binary packing helpers
// ---------------------------------------------------------------------------

fn write_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    write_u32(out, b.len() as u32);
    out.extend_from_slice(b);
}

fn read_u32(raw: &[u8], cur: &mut usize) -> Result<u32, String> {
    let s = raw
        .get(*cur..*cur + 4)
        .ok_or("unexpected EOF reading u32")?;
    *cur += 4;
    Ok(u32::from_le_bytes(s.try_into().unwrap()))
}

fn read_i32(raw: &[u8], cur: &mut usize) -> Result<i32, String> {
    let s = raw
        .get(*cur..*cur + 4)
        .ok_or("unexpected EOF reading i32")?;
    *cur += 4;
    Ok(i32::from_le_bytes(s.try_into().unwrap()))
}

fn read_str(raw: &[u8], cur: &mut usize) -> Result<String, String> {
    let len = read_u32(raw, cur)? as usize;
    let s = raw
        .get(*cur..*cur + len)
        .ok_or("unexpected EOF reading string")?;
    *cur += len;
    String::from_utf8(s.to_vec()).map_err(|e| format!("invalid UTF-8 in .mhrpack: {e}"))
}

fn read_vec2_slice(raw: &[u8], cur: &mut usize, n: usize) -> Result<Vec<[f32; 2]>, String> {
    let bytes = raw
        .get(*cur..*cur + n * 8)
        .ok_or("unexpected EOF reading vec2 slice")?;
    *cur += n * 8;
    let mut out = Vec::with_capacity(n);
    for c in bytes.as_chunks::<8>().0 {
        out.push([
            f32::from_le_bytes(c[0..4].try_into().unwrap()),
            f32::from_le_bytes(c[4..8].try_into().unwrap()),
        ]);
    }
    Ok(out)
}

fn read_vec3_slice(raw: &[u8], cur: &mut usize, n: usize) -> Result<Vec<[f32; 3]>, String> {
    let bytes = raw
        .get(*cur..*cur + n * 12)
        .ok_or("unexpected EOF reading vec3 slice")?;
    *cur += n * 12;
    let mut out = Vec::with_capacity(n);
    for c in bytes.as_chunks::<12>().0 {
        out.push([
            f32::from_le_bytes(c[0..4].try_into().unwrap()),
            f32::from_le_bytes(c[4..8].try_into().unwrap()),
            f32::from_le_bytes(c[8..12].try_into().unwrap()),
        ]);
    }
    Ok(out)
}

fn read_u32x3_slice(raw: &[u8], cur: &mut usize, n: usize) -> Result<Vec<[u32; 3]>, String> {
    let bytes = raw
        .get(*cur..*cur + n * 12)
        .ok_or("unexpected EOF reading u32x3 slice")?;
    *cur += n * 12;
    let mut out = Vec::with_capacity(n);
    for c in bytes.as_chunks::<12>().0 {
        out.push([
            u32::from_le_bytes(c[0..4].try_into().unwrap()),
            u32::from_le_bytes(c[4..8].try_into().unwrap()),
            u32::from_le_bytes(c[8..12].try_into().unwrap()),
        ]);
    }
    Ok(out)
}

fn read_u16x8_slice(raw: &[u8], cur: &mut usize, n: usize) -> Result<Vec<[u16; 8]>, String> {
    let bytes = raw
        .get(*cur..*cur + n * 16)
        .ok_or("unexpected EOF reading u16x8 slice")?;
    *cur += n * 16;
    let mut out = Vec::with_capacity(n);
    for c in bytes.as_chunks::<16>().0 {
        let mut row = [0u16; 8];
        for (k, slot) in row.iter_mut().enumerate() {
            *slot = u16::from_le_bytes(c[k * 2..k * 2 + 2].try_into().unwrap());
        }
        out.push(row);
    }
    Ok(out)
}

fn read_f32x8_slice(raw: &[u8], cur: &mut usize, n: usize) -> Result<Vec<[f32; 8]>, String> {
    let bytes = raw
        .get(*cur..*cur + n * 32)
        .ok_or("unexpected EOF reading f32x8 slice")?;
    *cur += n * 32;
    let mut out = Vec::with_capacity(n);
    for c in bytes.as_chunks::<32>().0 {
        let mut row = [0.0f32; 8];
        for (k, slot) in row.iter_mut().enumerate() {
            *slot = f32::from_le_bytes(c[k * 4..k * 4 + 4].try_into().unwrap());
        }
        out.push(row);
    }
    Ok(out)
}
