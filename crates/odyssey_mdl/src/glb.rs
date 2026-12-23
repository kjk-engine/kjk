//! Minimal, spec-compliant pure-Rust glTF 2.0 `.glb` binary reader and writer
//! built directly on `serde` + `serde_json` (zero external glTF dependencies).

use std::collections::BTreeMap;

use glam::Mat4;
use serde::{Deserialize, Serialize};

const GLB_MAGIC: u32 = u32::from_le_bytes(*b"glTF");
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = u32::from_le_bytes(*b"JSON");
const CHUNK_BIN: u32 = u32::from_le_bytes(*b"BIN\0");

pub const COMP_BYTE: u32 = 5120;
pub const COMP_UNSIGNED_BYTE: u32 = 5121;
pub const COMP_SHORT: u32 = 5122;
pub const COMP_UNSIGNED_SHORT: u32 = 5123;
pub const COMP_UNSIGNED_INT: u32 = 5125;
pub const COMP_FLOAT: u32 = 5126;

pub const TARGET_ARRAY_BUFFER: u32 = 34_962;
pub const TARGET_ELEMENT_ARRAY_BUFFER: u32 = 34_963;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfRoot {
    pub asset: GltfAsset,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<GltfScene>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<GltfNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meshes: Vec<GltfMesh>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<GltfMaterial>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skins: Vec<GltfSkin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<GltfAnimation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accessors: Vec<GltfAccessor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buffer_views: Vec<GltfBufferView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buffers: Vec<GltfBuffer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GltfAsset {
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GltfScene {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GltfNode {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matrix: Option<[f32; 16]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skin: Option<usize>,
}

impl GltfNode {
    /// Returns `(translation, rotation_xyzw, scale)`, decomposing `matrix` if present.
    pub fn trs(&self) -> ([f32; 3], [f32; 4], [f32; 3]) {
        if let Some(m) = self.matrix {
            let mat = Mat4::from_cols_array(&m);
            let (s, r, t) = mat.to_scale_rotation_translation();
            let r = r.normalize();
            return (t.to_array(), [r.x, r.y, r.z, r.w], s.to_array());
        }
        (
            self.translation.unwrap_or([0.0, 0.0, 0.0]),
            self.rotation.unwrap_or([0.0, 0.0, 0.0, 1.0]),
            self.scale.unwrap_or([1.0, 1.0, 1.0]),
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GltfMesh {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub primitives: Vec<GltfPrimitive>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GltfPrimitive {
    pub attributes: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indices: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfMaterial {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pbr_metallic_roughness: Option<GltfPbr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double_sided: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfPbr {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_color_factor: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metallic_factor: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roughness_factor: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfSkin {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub joints: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inverse_bind_matrices: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skeleton: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GltfAnimation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub channels: Vec<GltfAnimChannel>,
    pub samplers: Vec<GltfAnimSampler>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GltfAnimChannel {
    pub sampler: usize,
    pub target: GltfAnimTarget,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GltfAnimTarget {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<usize>,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GltfAnimSampler {
    pub input: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interpolation: Option<String>,
    pub output: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfAccessor {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buffer_view: Option<usize>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub byte_offset: usize,
    pub component_type: u32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub normalized: bool,
    pub count: usize,
    #[serde(rename = "type")]
    pub accessor_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<Vec<f32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<Vec<f32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfBufferView {
    pub buffer: usize,
    #[serde(default)]
    pub byte_offset: usize,
    pub byte_length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub byte_stride: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GltfBuffer {
    pub byte_length: usize,
}

fn is_zero(v: &usize) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Decoded GLB 2.0 document + binary buffer.
#[derive(Debug, Clone)]
pub struct GlbDocument {
    pub root: GltfRoot,
    pub bin: Vec<u8>,
}

impl GlbDocument {
    /// Parses a binary `.glb` 2.0 byte slice.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 12 {
            return Err("GLB truncated before 12-byte header".into());
        }
        let u32_at = |at: usize| -> u32 {
            u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"))
        };
        let magic = u32_at(0);
        if magic != GLB_MAGIC {
            return Err(format!("invalid GLB magic {magic:#010x} (expected glTF)"));
        }
        let version = u32_at(4);
        if version != GLB_VERSION {
            return Err(format!("unsupported GLB version {version} (expected 2)"));
        }
        let total_len = u32_at(8) as usize;
        if total_len > bytes.len() {
            return Err(format!(
                "GLB declares length {total_len}, file has {} bytes",
                bytes.len()
            ));
        }

        let mut at = 12usize;
        let mut json_slice: Option<&[u8]> = None;
        let mut bin_vec: Vec<u8> = Vec::new();
        while at + 8 <= total_len {
            let chunk_len = u32_at(at) as usize;
            let chunk_type = u32_at(at + 4);
            let data_start = at + 8;
            let data_end = data_start
                .checked_add(chunk_len)
                .ok_or("GLB chunk length overflow")?;
            if data_end > total_len {
                return Err("GLB chunk extends past end of file".into());
            }
            match chunk_type {
                CHUNK_JSON => json_slice = Some(&bytes[data_start..data_end]),
                CHUNK_BIN => bin_vec = bytes[data_start..data_end].to_vec(),
                _ => {}
            }
            at = data_end;
        }

        let json_bytes = json_slice.ok_or("GLB missing JSON chunk")?;
        let root: GltfRoot = serde_json::from_slice(json_bytes)
            .map_err(|e| format!("parsing GLB JSON chunk: {e}"))?;
        Ok(Self { root, bin: bin_vec })
    }

    /// Serializes this document to a valid `.glb` 2.0 byte buffer.
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let mut root = self.root.clone();
        if !self.bin.is_empty() {
            let bin_padded_len = (self.bin.len() + 3) & !3;
            root.buffers = vec![GltfBuffer {
                byte_length: bin_padded_len,
            }];
        } else {
            root.buffers.clear();
        }
        let mut json_bytes =
            serde_json::to_vec(&root).map_err(|e| format!("serializing GLB JSON: {e}"))?;
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }

        let has_bin = !self.bin.is_empty();
        let bin_padded_len = (self.bin.len() + 3) & !3;
        let total_len = 12 + 8 + json_bytes.len() + if has_bin { 8 + bin_padded_len } else { 0 };

        let mut out = Vec::with_capacity(total_len);
        out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        out.extend_from_slice(&GLB_VERSION.to_le_bytes());
        out.extend_from_slice(&(total_len as u32).to_le_bytes());

        // JSON chunk
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        out.extend_from_slice(&json_bytes);

        // BIN chunk
        if has_bin {
            out.extend_from_slice(&(bin_padded_len as u32).to_le_bytes());
            out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
            out.extend_from_slice(&self.bin);
            while out.len() < total_len {
                out.push(0);
            }
        }

        Ok(out)
    }

    /// Reads an accessor as `Vec<u32>` indices (supports U8, U16, U32).
    pub fn read_indices(&self, accessor_idx: usize) -> Result<Vec<u32>, String> {
        let acc = self
            .root
            .accessors
            .get(accessor_idx)
            .ok_or_else(|| format!("accessor {accessor_idx} out of range"))?;
        if acc.accessor_type != "SCALAR" {
            return Err(format!(
                "index accessor {accessor_idx} has type {}, expected SCALAR",
                acc.accessor_type
            ));
        }
        let (base, stride) = self.accessor_layout(acc, 1)?;
        let mut out = Vec::with_capacity(acc.count);
        for i in 0..acc.count {
            let at = base + i * stride;
            let v = match acc.component_type {
                COMP_UNSIGNED_BYTE => u32::from(self.read_u8(at)?),
                COMP_UNSIGNED_SHORT => u32::from(self.read_u16(at)?),
                COMP_UNSIGNED_INT => self.read_u32(at)?,
                other => return Err(format!("unsupported index componentType {other}")),
            };
            out.push(v);
        }
        Ok(out)
    }

    /// Reads a `SCALAR` accessor as `Vec<f32>`.
    pub fn read_f32_scalar(&self, accessor_idx: usize) -> Result<Vec<f32>, String> {
        let acc = self
            .root
            .accessors
            .get(accessor_idx)
            .ok_or_else(|| format!("accessor {accessor_idx} out of range"))?;
        let (base, stride) = self.accessor_layout(acc, 1)?;
        let mut out = Vec::with_capacity(acc.count);
        for i in 0..acc.count {
            out.push(self.read_component_f32(
                base + i * stride,
                acc.component_type,
                acc.normalized,
            )?);
        }
        Ok(out)
    }

    /// Reads a `VEC2` accessor as `Vec<[f32; 2]>`.
    pub fn read_vec2(&self, accessor_idx: usize) -> Result<Vec<[f32; 2]>, String> {
        let acc = self
            .root
            .accessors
            .get(accessor_idx)
            .ok_or_else(|| format!("accessor {accessor_idx} out of range"))?;
        let (base, stride) = self.accessor_layout(acc, 2)?;
        let comp_size = component_size(acc.component_type)?;
        let mut out = Vec::with_capacity(acc.count);
        for i in 0..acc.count {
            let at = base + i * stride;
            out.push([
                self.read_component_f32(at, acc.component_type, acc.normalized)?,
                self.read_component_f32(at + comp_size, acc.component_type, acc.normalized)?,
            ]);
        }
        Ok(out)
    }

    /// Reads a `VEC3` accessor as `Vec<[f32; 3]>`.
    pub fn read_vec3(&self, accessor_idx: usize) -> Result<Vec<[f32; 3]>, String> {
        let acc = self
            .root
            .accessors
            .get(accessor_idx)
            .ok_or_else(|| format!("accessor {accessor_idx} out of range"))?;
        let (base, stride) = self.accessor_layout(acc, 3)?;
        let comp_size = component_size(acc.component_type)?;
        let mut out = Vec::with_capacity(acc.count);
        for i in 0..acc.count {
            let at = base + i * stride;
            out.push([
                self.read_component_f32(at, acc.component_type, acc.normalized)?,
                self.read_component_f32(at + comp_size, acc.component_type, acc.normalized)?,
                self.read_component_f32(at + 2 * comp_size, acc.component_type, acc.normalized)?,
            ]);
        }
        Ok(out)
    }

    /// Reads a `VEC4` (or `VEC3` padded with `1.0` alpha) accessor as `Vec<[f32; 4]>`.
    pub fn read_vec4(&self, accessor_idx: usize) -> Result<Vec<[f32; 4]>, String> {
        let acc = self
            .root
            .accessors
            .get(accessor_idx)
            .ok_or_else(|| format!("accessor {accessor_idx} out of range"))?;
        let lanes = match acc.accessor_type.as_str() {
            "VEC4" => 4,
            "VEC3" => 3,
            other => {
                return Err(format!(
                    "accessor {accessor_idx} has type {other}, expected VEC4 or VEC3"
                ));
            }
        };
        let (base, stride) = self.accessor_layout(acc, lanes)?;
        let comp_size = component_size(acc.component_type)?;
        let mut out = Vec::with_capacity(acc.count);
        for i in 0..acc.count {
            let at = base + i * stride;
            let mut v = [0.0, 0.0, 0.0, 1.0];
            for (c, dst) in v.iter_mut().enumerate().take(lanes) {
                *dst = self.read_component_f32(
                    at + c * comp_size,
                    acc.component_type,
                    acc.normalized,
                )?;
            }
            out.push(v);
        }
        Ok(out)
    }

    /// Reads a `JOINTS_0` (`VEC4` U8 or U16) accessor as `Vec<[u16; 4]>`.
    pub fn read_joints_u16(&self, accessor_idx: usize) -> Result<Vec<[u16; 4]>, String> {
        let acc = self
            .root
            .accessors
            .get(accessor_idx)
            .ok_or_else(|| format!("accessor {accessor_idx} out of range"))?;
        let (base, stride) = self.accessor_layout(acc, 4)?;
        let comp_size = component_size(acc.component_type)?;
        let mut out = Vec::with_capacity(acc.count);
        for i in 0..acc.count {
            let at = base + i * stride;
            let mut j = [0u16; 4];
            for (c, dst) in j.iter_mut().enumerate() {
                let off = at + c * comp_size;
                *dst = match acc.component_type {
                    COMP_UNSIGNED_BYTE => u16::from(self.read_u8(off)?),
                    COMP_UNSIGNED_SHORT => self.read_u16(off)?,
                    other => return Err(format!("unsupported JOINTS_0 componentType {other}")),
                };
            }
            out.push(j);
        }
        Ok(out)
    }

    /// Reads a `MAT4` accessor as `Vec<Mat4>` (column-major).
    pub fn read_mat4(&self, accessor_idx: usize) -> Result<Vec<Mat4>, String> {
        let acc = self
            .root
            .accessors
            .get(accessor_idx)
            .ok_or_else(|| format!("accessor {accessor_idx} out of range"))?;
        let (base, stride) = self.accessor_layout(acc, 16)?;
        let mut out = Vec::with_capacity(acc.count);
        for i in 0..acc.count {
            let at = base + i * stride;
            let mut cols = [0.0f32; 16];
            for (k, dst) in cols.iter_mut().enumerate() {
                *dst = self.read_f32(at + k * 4)?;
            }
            out.push(Mat4::from_cols_array(&cols));
        }
        Ok(out)
    }

    fn accessor_layout(&self, acc: &GltfAccessor, lanes: usize) -> Result<(usize, usize), String> {
        let bv_idx = acc
            .buffer_view
            .ok_or("sparse/bufferless glTF accessors are not supported")?;
        let bv = self
            .root
            .buffer_views
            .get(bv_idx)
            .ok_or_else(|| format!("bufferView {bv_idx} out of range"))?;
        let elem_size = component_size(acc.component_type)? * lanes;
        let stride = bv.byte_stride.unwrap_or(elem_size);
        let base = bv
            .byte_offset
            .checked_add(acc.byte_offset)
            .ok_or("accessor offset overflow")?;
        if acc.count > 0 {
            let last_end = base + (acc.count - 1) * stride + elem_size;
            if last_end > self.bin.len() {
                return Err(format!(
                    "accessor data range ends at {last_end}, BIN chunk has {} bytes",
                    self.bin.len()
                ));
            }
        }
        Ok((base, stride))
    }

    fn read_u8(&self, at: usize) -> Result<u8, String> {
        self.bin
            .get(at)
            .copied()
            .ok_or_else(|| format!("BIN read u8 out of bounds at {at}"))
    }

    fn read_u16(&self, at: usize) -> Result<u16, String> {
        let b = self
            .bin
            .get(at..at + 2)
            .ok_or_else(|| format!("BIN read u16 out of bounds at {at}"))?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32(&self, at: usize) -> Result<u32, String> {
        let b = self
            .bin
            .get(at..at + 4)
            .ok_or_else(|| format!("BIN read u32 out of bounds at {at}"))?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f32(&self, at: usize) -> Result<f32, String> {
        Ok(f32::from_bits(self.read_u32(at)?))
    }

    fn read_component_f32(&self, at: usize, comp: u32, normalized: bool) -> Result<f32, String> {
        match comp {
            COMP_FLOAT => self.read_f32(at),
            COMP_UNSIGNED_BYTE => {
                let v = f32::from(self.read_u8(at)?);
                Ok(if normalized { v / 255.0 } else { v })
            }
            COMP_UNSIGNED_SHORT => {
                let v = f32::from(self.read_u16(at)?);
                Ok(if normalized { v / 65535.0 } else { v })
            }
            COMP_BYTE => {
                let v = f32::from(self.read_u8(at)? as i8);
                Ok(if normalized { (v / 127.0).max(-1.0) } else { v })
            }
            COMP_SHORT => {
                let v = f32::from(self.read_u16(at)? as i16);
                Ok(if normalized {
                    (v / 32767.0).max(-1.0)
                } else {
                    v
                })
            }
            other => Err(format!("unsupported float componentType {other}")),
        }
    }
}

fn component_size(comp: u32) -> Result<usize, String> {
    match comp {
        COMP_BYTE | COMP_UNSIGNED_BYTE => Ok(1),
        COMP_SHORT | COMP_UNSIGNED_SHORT => Ok(2),
        COMP_UNSIGNED_INT | COMP_FLOAT => Ok(4),
        other => Err(format!("unknown glTF componentType {other}")),
    }
}

/// Helper builder for constructing a `.glb` 2.0 binary document cleanly.
pub struct GlbBuilder {
    pub root: GltfRoot,
    pub bin: Vec<u8>,
}

impl GlbBuilder {
    pub fn new(generator: &str) -> Self {
        Self {
            root: GltfRoot {
                asset: GltfAsset {
                    version: "2.0".into(),
                    generator: Some(generator.into()),
                },
                scene: Some(0),
                scenes: vec![GltfScene {
                    name: None,
                    nodes: Vec::new(),
                }],
                nodes: Vec::new(),
                meshes: Vec::new(),
                materials: Vec::new(),
                skins: Vec::new(),
                animations: Vec::new(),
                accessors: Vec::new(),
                buffer_views: Vec::new(),
                buffers: Vec::new(),
            },
            bin: Vec::new(),
        }
    }

    fn align4(&mut self) {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
    }

    fn push_view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        self.align4();
        let byte_offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        let idx = self.root.buffer_views.len();
        self.root.buffer_views.push(GltfBufferView {
            buffer: 0,
            byte_offset,
            byte_length: bytes.len(),
            byte_stride: None,
            target,
        });
        idx
    }

    pub fn push_f32_scalar(&mut self, values: &[f32], target: Option<u32>) -> usize {
        let mut raw = Vec::with_capacity(values.len() * 4);
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        for &v in values {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
            raw.extend_from_slice(&v.to_le_bytes());
        }
        let bv = self.push_view(&raw, target);
        let idx = self.root.accessors.len();
        self.root.accessors.push(GltfAccessor {
            buffer_view: Some(bv),
            byte_offset: 0,
            component_type: COMP_FLOAT,
            normalized: false,
            count: values.len(),
            accessor_type: "SCALAR".into(),
            min: (!values.is_empty()).then(|| vec![min_v]),
            max: (!values.is_empty()).then(|| vec![max_v]),
        });
        idx
    }

    pub fn push_vec2(&mut self, values: &[[f32; 2]], target: Option<u32>) -> usize {
        let mut raw = Vec::with_capacity(values.len() * 8);
        for v in values {
            raw.extend_from_slice(&v[0].to_le_bytes());
            raw.extend_from_slice(&v[1].to_le_bytes());
        }
        let bv = self.push_view(&raw, target);
        let idx = self.root.accessors.len();
        self.root.accessors.push(GltfAccessor {
            buffer_view: Some(bv),
            byte_offset: 0,
            component_type: COMP_FLOAT,
            normalized: false,
            count: values.len(),
            accessor_type: "VEC2".into(),
            min: None,
            max: None,
        });
        idx
    }

    pub fn push_vec3(
        &mut self,
        values: &[[f32; 3]],
        target: Option<u32>,
        with_bounds: bool,
    ) -> usize {
        let mut raw = Vec::with_capacity(values.len() * 12);
        let mut min_v = [f32::INFINITY; 3];
        let mut max_v = [f32::NEG_INFINITY; 3];
        for v in values {
            for a in 0..3 {
                min_v[a] = min_v[a].min(v[a]);
                max_v[a] = max_v[a].max(v[a]);
                raw.extend_from_slice(&v[a].to_le_bytes());
            }
        }
        let bv = self.push_view(&raw, target);
        let idx = self.root.accessors.len();
        self.root.accessors.push(GltfAccessor {
            buffer_view: Some(bv),
            byte_offset: 0,
            component_type: COMP_FLOAT,
            normalized: false,
            count: values.len(),
            accessor_type: "VEC3".into(),
            min: (with_bounds && !values.is_empty()).then(|| min_v.to_vec()),
            max: (with_bounds && !values.is_empty()).then(|| max_v.to_vec()),
        });
        idx
    }

    pub fn push_vec4(&mut self, values: &[[f32; 4]], target: Option<u32>) -> usize {
        let mut raw = Vec::with_capacity(values.len() * 16);
        for v in values {
            for &c in v {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        let bv = self.push_view(&raw, target);
        let idx = self.root.accessors.len();
        self.root.accessors.push(GltfAccessor {
            buffer_view: Some(bv),
            byte_offset: 0,
            component_type: COMP_FLOAT,
            normalized: false,
            count: values.len(),
            accessor_type: "VEC4".into(),
            min: None,
            max: None,
        });
        idx
    }

    pub fn push_joints_u16(&mut self, values: &[[u16; 4]]) -> usize {
        let mut raw = Vec::with_capacity(values.len() * 8);
        for v in values {
            for &c in v {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        let bv = self.push_view(&raw, Some(TARGET_ARRAY_BUFFER));
        let idx = self.root.accessors.len();
        self.root.accessors.push(GltfAccessor {
            buffer_view: Some(bv),
            byte_offset: 0,
            component_type: COMP_UNSIGNED_SHORT,
            normalized: false,
            count: values.len(),
            accessor_type: "VEC4".into(),
            min: None,
            max: None,
        });
        idx
    }

    pub fn push_indices_u16(&mut self, values: &[u16]) -> usize {
        let mut raw = Vec::with_capacity(values.len() * 2);
        for &v in values {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        let bv = self.push_view(&raw, Some(TARGET_ELEMENT_ARRAY_BUFFER));
        let idx = self.root.accessors.len();
        self.root.accessors.push(GltfAccessor {
            buffer_view: Some(bv),
            byte_offset: 0,
            component_type: COMP_UNSIGNED_SHORT,
            normalized: false,
            count: values.len(),
            accessor_type: "SCALAR".into(),
            min: None,
            max: None,
        });
        idx
    }

    pub fn push_mat4(&mut self, values: &[Mat4]) -> usize {
        let mut raw = Vec::with_capacity(values.len() * 64);
        for m in values {
            for c in m.to_cols_array() {
                raw.extend_from_slice(&c.to_le_bytes());
            }
        }
        let bv = self.push_view(&raw, None);
        let idx = self.root.accessors.len();
        self.root.accessors.push(GltfAccessor {
            buffer_view: Some(bv),
            byte_offset: 0,
            component_type: COMP_FLOAT,
            normalized: false,
            count: values.len(),
            accessor_type: "MAT4".into(),
            min: None,
            max: None,
        });
        idx
    }

    pub fn finish(self) -> GlbDocument {
        GlbDocument {
            root: self.root,
            bin: self.bin,
        }
    }
}
