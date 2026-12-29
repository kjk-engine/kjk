//! Minimal, spec-compliant pure-Rust glTF 2.0 `.glb` binary reader and writer
//! built directly on `serde` + `serde_json` (zero external glTF dependencies).

use std::collections::BTreeMap;

use glam::DMat4;
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use fmt_odyssey::DetFloat as _;

use crate::coord::narrow;
use crate::limits::{MAX_ACCESSORS, MAX_LANES, MAX_NODES, MAX_PARTS};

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
    #[serde(
        default,
        deserialize_with = "capped::<MAX_NODES, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub scenes: Vec<GltfScene>,
    #[serde(
        default,
        deserialize_with = "capped::<MAX_NODES, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub nodes: Vec<GltfNode>,
    #[serde(
        default,
        deserialize_with = "capped::<MAX_NODES, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub meshes: Vec<GltfMesh>,
    #[serde(
        default,
        deserialize_with = "capped::<MAX_NODES, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub materials: Vec<GltfMaterial>,
    #[serde(
        default,
        deserialize_with = "capped::<MAX_NODES, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub skins: Vec<GltfSkin>,
    #[serde(
        default,
        deserialize_with = "capped::<MAX_NODES, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub animations: Vec<GltfAnimation>,
    #[serde(
        default,
        deserialize_with = "capped::<MAX_ACCESSORS, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub accessors: Vec<GltfAccessor>,
    #[serde(
        default,
        deserialize_with = "capped::<MAX_ACCESSORS, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub buffer_views: Vec<GltfBufferView>,
    #[serde(
        default,
        deserialize_with = "capped::<MAX_NODES, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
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
    #[serde(
        default,
        deserialize_with = "capped::<MAX_NODES, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub nodes: Vec<usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GltfNode {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "capped::<MAX_NODES, _, _>",
        skip_serializing_if = "Vec::is_empty"
    )]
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
    /// Whether the node's custom properties have one of [`REPLACEMENT_MARKS`].
    #[serde(
        rename = "extras",
        default,
        deserialize_with = "has_mark",
        skip_serializing
    )]
    pub replaces: bool,
}

impl GltfNode {
    /// Returns `(translation, rotation_xyzw, scale)`, decomposing `matrix` if present.
    pub fn trs(&self) -> ([f32; 3], [f32; 4], [f32; 3]) {
        if let Some(m) = self.matrix {
            let mat = DMat4::from_cols_array(&m.map(f64::from));
            let (s, r, t) = mat.to_scale_rotation_translation();
            let r = r.normalize().to_array().map(|v| v as f32);
            return (narrow(t), r, narrow(s));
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
    #[serde(deserialize_with = "capped::<MAX_PARTS, _, _>")]
    pub primitives: Vec<GltfPrimitive>,
    /// Whether the mesh's custom properties have one of [`REPLACEMENT_MARKS`].
    #[serde(
        rename = "extras",
        default,
        deserialize_with = "has_mark",
        skip_serializing
    )]
    pub replaces: bool,
}

/// The custom properties of a mesh that takes the place of a mesh of one of
/// the game's own models, hides one, or is added to one. `kjk export-model`
/// writes them.
pub const REPLACEMENT_MARKS: [&str; 3] = ["kjk_index", "kjk_add", "kjk_walkmesh"];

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
    #[serde(deserialize_with = "capped::<MAX_NODES, _, _>")]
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
    #[serde(deserialize_with = "capped::<MAX_ACCESSORS, _, _>")]
    pub channels: Vec<GltfAnimChannel>,
    #[serde(deserialize_with = "capped::<MAX_ACCESSORS, _, _>")]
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
    #[serde(
        default,
        deserialize_with = "capped_lanes",
        skip_serializing_if = "Option::is_none"
    )]
    pub min: Option<Vec<f32>>,
    #[serde(
        default,
        deserialize_with = "capped_lanes",
        skip_serializing_if = "Option::is_none"
    )]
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

/// Reads a list of at most `MOST` entries. An empty node takes three
/// characters in the file and about 300 bytes in memory, so a list without a
/// limit could ask for far more memory than the file's size suggests.
fn capped<'de, const MOST: usize, D, T>(from: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Capped<const MOST: usize, T>(std::marker::PhantomData<T>);
    impl<'de, const MOST: usize, T: Deserialize<'de>> Visitor<'de> for Capped<MOST, T> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "a list of at most {MOST} entries")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            let mut out = Vec::new();
            while let Some(one) = seq.next_element()? {
                if out.len() == MOST {
                    return Err(serde::de::Error::custom(format!(
                        "a list has more than {MOST} entries"
                    )));
                }
                out.push(one);
            }
            Ok(out)
        }
    }
    from.deserialize_seq(Capped::<MOST, T>(std::marker::PhantomData))
}

/// Reads the smallest or the largest values of an accessor, of which there is
/// one for each number of a value.
fn capped_lanes<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Vec<f32>>, D::Error> {
    capped::<MAX_LANES, _, _>(from).map(Some)
}

/// Reads custom properties, and says whether one of them is a mark of
/// [`REPLACEMENT_MARKS`]. The values are not kept, as they can be of any size.
fn has_mark<'de, D: Deserializer<'de>>(from: D) -> Result<bool, D::Error> {
    struct Find;
    impl<'de> Visitor<'de> for Find {
        type Value = bool;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("custom properties")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<bool, A::Error> {
            let mut found = false;
            while let Some((key, _)) = map.next_entry::<String, IgnoredAny>()? {
                found |= REPLACEMENT_MARKS.contains(&key.as_str());
            }
            Ok(found)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<bool, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(false)
        }

        fn visit_str<E>(self, _: &str) -> Result<bool, E> {
            Ok(false)
        }

        fn visit_unit<E>(self) -> Result<bool, E> {
            Ok(false)
        }

        fn visit_bool<E>(self, _: bool) -> Result<bool, E> {
            Ok(false)
        }

        fn visit_i64<E>(self, _: i64) -> Result<bool, E> {
            Ok(false)
        }

        fn visit_u64<E>(self, _: u64) -> Result<bool, E> {
            Ok(false)
        }

        fn visit_f64<E>(self, _: f64) -> Result<bool, E> {
            Ok(false)
        }
    }
    from.deserialize_any(Find)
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
    /// The length of the part of `bytes` that describes the model as JSON. The
    /// first part of a `.glb` is that part. The length of a damaged file is
    /// the length of the whole file.
    pub fn json_bytes(bytes: &[u8]) -> usize {
        let number = |at: usize| {
            let four = bytes.get(at..at + 4)?.try_into().ok()?;
            Some(u32::from_le_bytes(four))
        };
        number(12)
            .filter(|_| number(16) == Some(CHUNK_JSON))
            .map_or(bytes.len(), |long| bytes.len().min(long as usize))
    }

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

    /// Whether the file replaces meshes of one of the game's own models, so it
    /// is not a whole model.
    pub fn replaces_meshes(&self) -> bool {
        self.root.meshes.iter().any(|mesh| mesh.replaces)
            || self
                .root
                .nodes
                .iter()
                .any(|node| node.mesh.is_some() && node.replaces)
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
        self.read(accessor_idx, &["SCALAR"], |acc, at| {
            match acc.component_type {
                COMP_UNSIGNED_BYTE => self.read_u8(at).map(u32::from),
                COMP_UNSIGNED_SHORT => self.read_u16(at).map(u32::from),
                COMP_UNSIGNED_INT => self.read_u32(at),
                other => Err(format!("unsupported index componentType {other}")),
            }
        })
    }

    /// Reads a `SCALAR` accessor as `Vec<f32>`.
    pub fn read_f32_scalar(&self, accessor_idx: usize) -> Result<Vec<f32>, String> {
        self.read(accessor_idx, &["SCALAR"], |acc, at| {
            self.read_lanes::<1>(acc, at).map(|[v]| v)
        })
    }

    /// Reads a `VEC2` accessor as `Vec<[f32; 2]>`.
    pub fn read_vec2(&self, accessor_idx: usize) -> Result<Vec<[f32; 2]>, String> {
        self.read(accessor_idx, &["VEC2"], |acc, at| self.read_lanes(acc, at))
    }

    /// Reads a `VEC3` accessor as `Vec<[f32; 3]>`.
    pub fn read_vec3(&self, accessor_idx: usize) -> Result<Vec<[f32; 3]>, String> {
        self.read(accessor_idx, &["VEC3"], |acc, at| self.read_lanes(acc, at))
    }

    /// Reads a `VEC4` (or `VEC3` padded with `1.0` alpha) accessor as `Vec<[f32; 4]>`.
    pub fn read_vec4(&self, accessor_idx: usize) -> Result<Vec<[f32; 4]>, String> {
        self.read(accessor_idx, &["VEC4", "VEC3"], |acc, at| {
            if acc.accessor_type == "VEC4" {
                return self.read_lanes(acc, at);
            }
            let [x, y, z] = self.read_lanes(acc, at)?;
            Ok([x, y, z, 1.0])
        })
    }

    /// Reads a `JOINTS_0` (`VEC4` U8 or U16) accessor as `Vec<[u16; 4]>`.
    pub fn read_joints_u16(&self, accessor_idx: usize) -> Result<Vec<[u16; 4]>, String> {
        self.read(accessor_idx, &["VEC4"], |acc, at| {
            let mut j = [0u16; 4];
            for (c, dst) in j.iter_mut().enumerate() {
                *dst = match acc.component_type {
                    COMP_UNSIGNED_BYTE => u16::from(self.read_u8(at + c)?),
                    COMP_UNSIGNED_SHORT => self.read_u16(at + c * 2)?,
                    other => return Err(format!("unsupported JOINTS_0 componentType {other}")),
                };
            }
            Ok(j)
        })
    }

    /// Reads a `MAT4` accessor as column-major matrices.
    pub fn read_mat4(&self, accessor_idx: usize) -> Result<Vec<DMat4>, String> {
        self.read(accessor_idx, &["MAT4"], |acc, at| {
            let cols: [f32; 16] = self.read_lanes(acc, at)?;
            Ok(DMat4::from_cols_array(&cols.map(f64::from)))
        })
    }

    /// The accessor `accessor_idx`, if the file has it.
    pub fn accessor(&self, accessor_idx: usize) -> Result<&GltfAccessor, String> {
        self.root
            .accessors
            .get(accessor_idx)
            .ok_or_else(|| format!("accessor {accessor_idx} out of range"))
    }

    /// Reads every value of the accessor `accessor_idx` with `one`, which gets
    /// the accessor and the place of one value in the binary part. The
    /// accessor must have one of the types `kinds`, and its values must all be
    /// inside the file, so its `count` cannot ask for more memory than the
    /// file's own size allows.
    fn read<T>(
        &self,
        accessor_idx: usize,
        kinds: &[&str],
        one: impl Fn(&GltfAccessor, usize) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        let acc = self.accessor(accessor_idx)?;
        if !kinds.contains(&acc.accessor_type.as_str()) {
            return Err(format!(
                "accessor {accessor_idx} has type {}, expected {}",
                acc.accessor_type,
                kinds.join(" or ")
            ));
        }
        let (base, stride) = self.accessor_layout(acc)?;
        (0..acc.count)
            .map(|i| one(acc, base + i * stride))
            .collect()
    }

    /// `N` numbers of the accessor `acc`, from `at` on.
    fn read_lanes<const N: usize>(
        &self,
        acc: &GltfAccessor,
        at: usize,
    ) -> Result<[f32; N], String> {
        let size = component_size(acc.component_type)?;
        let mut out = [0.0f32; N];
        for (lane, dst) in out.iter_mut().enumerate() {
            *dst = self.read_component_f32(at + lane * size, acc.component_type, acc.normalized)?;
        }
        Ok(out)
    }

    /// Where the values of `acc` start in the binary part, and how many bytes
    /// apart they are. Refuses an accessor that reaches outside the file.
    fn accessor_layout(&self, acc: &GltfAccessor) -> Result<(usize, usize), String> {
        let bv_idx = acc
            .buffer_view
            .ok_or("sparse/bufferless glTF accessors are not supported")?;
        let bv = self
            .root
            .buffer_views
            .get(bv_idx)
            .ok_or_else(|| format!("bufferView {bv_idx} out of range"))?;
        let elem_size = component_size(acc.component_type)? * lane_count(&acc.accessor_type)?;
        let stride = bv.byte_stride.unwrap_or(elem_size);
        if stride < elem_size {
            return Err(format!(
                "bufferView {bv_idx} has a byteStride of {stride}, but one value takes {elem_size} bytes"
            ));
        }
        let base = bv
            .byte_offset
            .checked_add(acc.byte_offset)
            .ok_or("accessor offset overflow")?;
        if let Some(last) = acc.count.checked_sub(1) {
            let end = last
                .checked_mul(stride)
                .and_then(|at| at.checked_add(base))
                .and_then(|at| at.checked_add(elem_size))
                .ok_or("accessor length overflow")?;
            if end > self.bin.len() {
                return Err(format!(
                    "accessor data range ends at {end}, BIN chunk has {} bytes",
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
                Ok(if normalized {
                    (v / 127.0).fmax(-1.0)
                } else {
                    v
                })
            }
            COMP_SHORT => {
                let v = f32::from(self.read_u16(at)? as i16);
                Ok(if normalized {
                    (v / 32767.0).fmax(-1.0)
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

/// How many numbers one value of the accessor type `kind` has.
fn lane_count(kind: &str) -> Result<usize, String> {
    match kind {
        "SCALAR" => Ok(1),
        "VEC2" => Ok(2),
        "VEC3" => Ok(3),
        "VEC4" => Ok(4),
        "MAT4" => Ok(16),
        other => Err(format!("unsupported glTF accessor type {other:?}")),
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
            min_v = min_v.fmin(v);
            max_v = max_v.fmax(v);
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
                min_v[a] = min_v[a].fmin(v[a]);
                max_v[a] = max_v[a].fmax(v[a]);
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

    pub fn push_mat4(&mut self, values: &[DMat4]) -> usize {
        let mut raw = Vec::with_capacity(values.len() * 64);
        for m in values {
            for c in m.to_cols_array() {
                raw.extend_from_slice(&(c as f32).to_le_bytes());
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
