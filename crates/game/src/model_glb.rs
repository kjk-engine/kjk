//! A small, dependency-free binary glTF (`.glb`) reader and writer for the
//! room and model replacement round trip: `kjk export-room` and `kjk
//! export-model` write a room or a model out for Blender, and the finished
//! file comes back as `rooms/<room>.glb` or `models/<model>.glb` in a mod
//! folder (`replacement`).
//!
//! Layout: one glTF mesh per KOTOR `MeshIr`, one triangle-list primitive each,
//! with `POSITION`, `NORMAL`, `TEXCOORD_0` (UV1), `TEXCOORD_1` (UV2, the
//! lightmap UVs), `u32` indices and, on a generated tree's trunk, each
//! corner's height over the ground (`_KJK_RISE_M`). Positions are in model space (rest pose,
//! raw KOTOR Z-up); a root node `KJK_ZUP_ROOT` rotates the scene upright for
//! ordinary glTF viewers, and our own readers ignore node transforms.
//! A file may also hold its positions, normals and texture coordinates as
//! 16-bit numbers (`KHR_mesh_quantization`), which halves its size. The
//! mesh's node then places the positions (`dequantize`).
//! Materials are named `texture|lightmap`; mesh extras carry `kjk_index`.

use asset_odyssey::model::{Matrix, ModelIr};
use serde_json::{Value, json};

/// One triangle-list mesh as stored in the `.glb`.
#[derive(Debug, Clone, Default)]
pub struct GlbMesh {
    pub name: String,
    /// `texture|lightmap` (either side may be empty).
    pub material: String,
    pub extras: Value,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uv1: Vec<[f32; 2]>,
    pub uv2: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// Each corner's height in metres over the ground under it, which a
    /// tree generator writes on its trunks (`_KJK_RISE_M`).
    /// Empty when the file has none.
    pub rise_m: Vec<f32>,
}

const GLB_MAGIC: u32 = u32::from_le_bytes(*b"glTF");
const CHUNK_JSON: u32 = u32::from_le_bytes(*b"JSON");
const CHUNK_BIN: u32 = u32::from_le_bytes(*b"BIN\0");

fn push_f32s(bin: &mut Vec<u8>, values: impl Iterator<Item = f32>) {
    for v in values {
        bin.extend_from_slice(&v.to_le_bytes());
    }
}

fn align4(bin: &mut Vec<u8>, pad: u8) {
    while !bin.len().is_multiple_of(4) {
        bin.push(pad);
    }
}

/// Writes `meshes` as one `.glb`.
pub fn write_glb(meshes: &[GlbMesh], asset_extras: Value) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut gl_meshes = Vec::new();
    let mut materials: Vec<String> = Vec::new();
    let mut nodes = vec![json!({})];
    let mut view = |bin: &mut Vec<u8>, start: usize, target: u32| -> usize {
        views.push(json!({"buffer": 0, "byteOffset": start, "byteLength": bin.len() - start, "target": target}));
        views.len() - 1
    };
    for mesh in meshes {
        let n = mesh.positions.len();
        let normals: Vec<[f32; 3]> = (0..n)
            .map(|i| mesh.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]))
            .collect();
        let uv1: Vec<[f32; 2]> = (0..n)
            .map(|i| mesh.uv1.get(i).copied().unwrap_or([0.0; 2]))
            .collect();
        let uv2: Vec<[f32; 2]> = (0..n)
            .map(|i| mesh.uv2.get(i).copied().unwrap_or([0.0; 2]))
            .collect();
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        for p in &mesh.positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        if n == 0 {
            min = [0.0; 3];
            max = [0.0; 3];
        }
        let mut accessor =
            |bin: &mut Vec<u8>, data: Vec<f32>, kind: &str, extra: Option<(Value, Value)>| {
                let start = bin.len();
                push_f32s(bin, data.into_iter());
                let v = view(bin, start, 34962);
                let mut a =
                    json!({"bufferView": v, "componentType": 5126, "count": n, "type": kind});
                if let Some((lo, hi)) = extra {
                    a["min"] = lo;
                    a["max"] = hi;
                }
                accessors.push(a);
                accessors.len() - 1
            };
        let pos = accessor(
            &mut bin,
            mesh.positions.iter().flatten().copied().collect(),
            "VEC3",
            Some((json!(min), json!(max))),
        );
        let nor = accessor(
            &mut bin,
            normals.iter().flatten().copied().collect(),
            "VEC3",
            None,
        );
        let t0 = accessor(
            &mut bin,
            uv1.iter().flatten().copied().collect(),
            "VEC2",
            None,
        );
        let t1 = accessor(
            &mut bin,
            uv2.iter().flatten().copied().collect(),
            "VEC2",
            None,
        );
        let mut attributes =
            json!({"POSITION": pos, "NORMAL": nor, "TEXCOORD_0": t0, "TEXCOORD_1": t1});
        if mesh.rise_m.len() == n && n > 0 {
            attributes["_KJK_RISE_M"] =
                json!(accessor(&mut bin, mesh.rise_m.clone(), "SCALAR", None));
        }
        let start = bin.len();
        for i in &mesh.indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let iv = view(&mut bin, start, 34963);
        accessors.push(json!({"bufferView": iv, "componentType": 5125, "count": mesh.indices.len(), "type": "SCALAR"}));
        let ind = accessors.len() - 1;
        let material = match materials.iter().position(|m| *m == mesh.material) {
            Some(m) => m,
            None => {
                materials.push(mesh.material.clone());
                materials.len() - 1
            }
        };
        gl_meshes.push(json!({
            "name": mesh.name,
            "extras": mesh.extras,
            "primitives": [{
                "attributes": attributes,
                "indices": ind,
                "material": material,
                "mode": 4
            }]
        }));
        nodes.push(json!({"name": mesh.name, "mesh": gl_meshes.len() - 1, "extras": mesh.extras}));
    }
    nodes[0] = json!({
        "name": "KJK_ZUP_ROOT",
        "rotation": [-std::f32::consts::FRAC_1_SQRT_2, 0.0, 0.0, std::f32::consts::FRAC_1_SQRT_2],
        "children": (1..nodes.len()).collect::<Vec<_>>()
    });
    let doc = json!({
        "asset": {"version": "2.0", "generator": "kjk", "extras": asset_extras},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": nodes,
        "meshes": gl_meshes,
        "materials": materials.iter().map(|m| json!({"name": m})).collect::<Vec<_>>(),
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{"byteLength": bin.len()}],
    });
    let mut text = serde_json::to_vec(&doc).unwrap_or_else(|_| Vec::new());
    align4(&mut text, b' ');
    align4(&mut bin, 0);
    let total = 12 + 8 + text.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
    out.extend_from_slice(&text);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, String> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| "the file ends before the data it says it holds".to_string())
}

/// The refusal of a file whose values do not all lie in its buffer.
const PAST_THE_END: &str = "the file has an accessor that reaches past the end of its buffer";

/// The number `key` of `of`, or `without` when it has none. It is refused when
/// this machine cannot address it.
fn place(of: &Value, key: &str, without: usize) -> Result<usize, String> {
    match of[key].as_u64() {
        Some(number) => usize::try_from(number).map_err(|_| PAST_THE_END.to_string()),
        None => Ok(without),
    }
}

/// Reads accessor `index` as rows of `width` numbers (floats or integers).
/// The whole accessor is checked against the buffer first, so a damaged file
/// is refused before memory is reserved for the number of rows it names.
fn read_accessor(doc: &Value, bin: &[u8], index: usize, width: usize) -> Result<Vec<f64>, String> {
    let acc = &doc["accessors"][index];
    let count = acc["count"]
        .as_u64()
        .ok_or("the file has an accessor without a count of its values")?;
    let ctype = acc["componentType"].as_u64().unwrap_or(5126);
    let view = &doc["bufferViews"][acc["bufferView"]
        .as_u64()
        .ok_or("the file has a sparse accessor, which kjk does not read")?
        as usize];
    let size = match ctype {
        5126 | 5125 => 4,
        5123 | 5122 => 2,
        5121 | 5120 => 1,
        other => {
            return Err(format!(
                "the file has values of the component type {other}, which kjk does not read"
            ));
        }
    };
    if count == 0 {
        return Ok(Vec::new());
    }
    let count = usize::try_from(count).map_err(|_| PAST_THE_END.to_string())?;
    let row_size = size * width;
    let stride = place(view, "byteStride", row_size)?;
    if stride < row_size {
        return Err(format!(
            "the file has an accessor whose rows of {row_size} bytes lie {stride} bytes apart, so they overlap"
        ));
    }
    let base = place(view, "byteOffset", 0)?
        .checked_add(place(acc, "byteOffset", 0)?)
        .ok_or(PAST_THE_END)?;
    let end = (count - 1)
        .checked_mul(stride)
        .and_then(|last| last.checked_add(base)?.checked_add(row_size))
        .ok_or(PAST_THE_END)?;
    if end > bin.len() {
        return Err(PAST_THE_END.into());
    }
    // The value that stands for 1 in an accessor of whole numbers that hold
    // fractions (`KHR_mesh_quantization`).
    let whole = match ctype {
        _ if acc["normalized"].as_bool() != Some(true) => None,
        5123 => Some(65535.0),
        5122 => Some(32767.0),
        5121 => Some(255.0),
        5120 => Some(127.0),
        _ => None,
    };
    let mut out = Vec::with_capacity(count * width);
    for row in 0..count {
        for k in 0..width {
            let at = base + row * stride + k * size;
            let b = &bin[at..at + size];
            let value = match ctype {
                5126 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
                5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
                5123 => u16::from_le_bytes([b[0], b[1]]) as f64,
                5122 => i16::from_le_bytes([b[0], b[1]]) as f64,
                5121 => b[0] as f64,
                _ => b[0] as i8 as f64,
            };
            out.push(match whole {
                Some(whole) => (value / whole).max(-1.0),
                None => value,
            });
        }
    }
    Ok(out)
}

/// The `asset.extras` of a `.glb`, as `write_glb` wrote them.
pub fn asset_extras(bytes: &[u8]) -> Option<Value> {
    if u32_at(bytes, 0).ok()? != GLB_MAGIC || u32_at(bytes, 16).ok()? != CHUNK_JSON {
        return None;
    }
    let json_len = u32_at(bytes, 12).ok()? as usize;
    let doc: Value = serde_json::from_slice(bytes.get(20..20 + json_len)?).ok()?;
    Some(doc["asset"]["extras"].clone())
}

/// Where a node puts the quantized positions of its mesh: its scale and its
/// translation (`KHR_mesh_quantization`).
fn dequantize(node: &Value) -> ([f64; 3], [f64; 3]) {
    let part =
        |key: &str, missing: f64| [0, 1, 2].map(|axis| node[key][axis].as_f64().unwrap_or(missing));
    (part("scale", 1.0), part("translation", 0.0))
}

/// Gives each lighter version (`kjk_lod`) that names its corners among those
/// of its full mesh (`_KJK_OF`) their positions and texture coordinates. The
/// file then holds only its normals and its triangles.
fn take_corners(meshes: &mut [GlbMesh], of: Vec<(usize, Vec<usize>)>) -> Result<(), String> {
    for (lighter, corners) in of {
        let name = &meshes[lighter].name;
        let full = meshes[lighter].extras["kjk_lod"]["of"]
            .as_str()
            .and_then(|full| meshes.iter().position(|mesh| mesh.name == full))
            .filter(|full| *full != lighter)
            .ok_or_else(|| format!("glb: {name} names corners of no mesh"))?;
        let full = &meshes[full];
        if corners.iter().any(|&corner| corner >= full.positions.len()) {
            return Err(format!(
                "glb: {name} names a corner that {} lacks",
                full.name
            ));
        }
        fn pick<T: Copy>(values: &[T], corners: &[usize]) -> Vec<T> {
            corners
                .iter()
                .filter_map(|&corner| values.get(corner).copied())
                .collect()
        }
        let positions = pick(&full.positions, &corners);
        let (uv1, uv2) = (pick(&full.uv1, &corners), pick(&full.uv2, &corners));
        let mesh = &mut meshes[lighter];
        mesh.positions = positions;
        mesh.uv1 = uv1;
        mesh.uv2 = uv2;
    }
    Ok(())
}

/// A `.glb` with its JSON description read.
pub(crate) struct GlbFile<'a> {
    doc: Value,
    bin: &'a [u8],
}

impl GlbFile<'_> {
    pub(crate) fn open(bytes: &[u8]) -> Result<GlbFile<'_>, String> {
        if u32_at(bytes, 0)? != GLB_MAGIC {
            return Err("the file is not a binary glTF file (.glb)".into());
        }
        let json_len = u32_at(bytes, 12)? as usize;
        if u32_at(bytes, 16)? != CHUNK_JSON {
            return Err("the first chunk of the file is not its JSON description".into());
        }
        let text = bytes
            .get(20..20 + json_len)
            .ok_or("the file ends inside its JSON description")?;
        let doc: Value = serde_json::from_slice(text)
            .map_err(|e| format!("the JSON description of the file does not read: {e}"))?;
        let bin_at = 20 + json_len;
        let bin: &[u8] = if bytes.len() >= bin_at + 8 && u32_at(bytes, bin_at + 4)? == CHUNK_BIN {
            let len = u32_at(bytes, bin_at)? as usize;
            bytes
                .get(bin_at + 8..bin_at + 8 + len)
                .ok_or("the file ends inside its binary chunk")?
        } else {
            &[]
        };
        Ok(GlbFile { doc, bin })
    }
}

/// Reads every mesh primitive of a `.glb`. Node transforms are ignored,
/// except where they place quantized positions.
pub fn read_glb(bytes: &[u8]) -> Result<Vec<GlbMesh>, String> {
    GlbFile::open(bytes)?.meshes()
}

impl GlbFile<'_> {
    /// The file's mesh primitives, as `read_glb` gives them.
    pub(crate) fn meshes(&self) -> Result<Vec<GlbMesh>, String> {
        let GlbFile { doc, bin } = self;
        // Extras may sit on the node rather than the mesh (stock exporters).
        let mut node_extras = std::collections::HashMap::new();
        let mut node_places = std::collections::HashMap::new();
        for node in doc["nodes"].as_array().into_iter().flatten() {
            if let Some(m) = node["mesh"].as_u64() {
                node_extras.insert(m as usize, (node["extras"].clone(), node["name"].clone()));
                node_places.insert(m as usize, dequantize(node));
            }
        }
        let mut out = Vec::new();
        let mut named_corners = Vec::new();
        for (mi, mesh) in doc["meshes"].as_array().into_iter().flatten().enumerate() {
            let mut extras = mesh["extras"].clone();
            if !extras.is_object()
                && let Some((e, _)) = node_extras.get(&mi)
            {
                extras = e.clone();
            }
            let name = mesh["name"]
                .as_str()
                .map(str::to_string)
                .or_else(|| {
                    node_extras
                        .get(&mi)
                        .and_then(|(_, n)| n.as_str().map(str::to_string))
                })
                .unwrap_or_else(String::new);
            for prim in mesh["primitives"].as_array().into_iter().flatten() {
                if prim["mode"].as_u64().unwrap_or(4) != 4 {
                    return Err(format!("the mesh {name} is not a list of triangles"));
                }
                let attrs = &prim["attributes"];
                // A lighter version may name its corners among its full mesh's
                // (`take_corners`), and then has no positions of its own.
                let corners = attrs["_KJK_OF"]
                    .as_u64()
                    .map(|i| read_accessor(doc, bin, i as usize, 1));
                let mut pos = match (attrs["POSITION"].as_u64(), &corners) {
                    (Some(i), _) => read_accessor(doc, bin, i as usize, 3)?,
                    (None, Some(_)) => Vec::new(),
                    (None, None) => {
                        return Err("a mesh of the file has no corner positions (POSITION)".into());
                    }
                };
                if let Some(i) = attrs["POSITION"].as_u64()
                    && doc["accessors"][i as usize]["normalized"].as_bool() == Some(true)
                    && let Some((scale, translation)) = node_places.get(&mi)
                {
                    for (at, value) in pos.iter_mut().enumerate() {
                        *value = *value * scale[at % 3] + translation[at % 3];
                    }
                }
                if let Some(corners) = corners {
                    let corners = corners?.into_iter().map(|corner| corner as usize).collect();
                    named_corners.push((out.len(), corners));
                }
                let n = pos.len() / 3;
                let vec3 = |v: Vec<f64>| -> Vec<[f32; 3]> {
                    v.as_chunks::<3>()
                        .0
                        .iter()
                        .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32])
                        .collect()
                };
                let vec2 = |v: Vec<f64>| -> Vec<[f32; 2]> {
                    v.as_chunks::<2>()
                        .0
                        .iter()
                        .map(|c| [c[0] as f32, c[1] as f32])
                        .collect()
                };
                let opt = |key: &str, width: usize| -> Result<Vec<f64>, String> {
                    match attrs[key].as_u64() {
                        Some(i) => read_accessor(doc, bin, i as usize, width),
                        None => Ok(Vec::new()),
                    }
                };
                let indices: Vec<u32> = match prim["indices"].as_u64() {
                    Some(i) => read_accessor(doc, bin, i as usize, 1)?
                        .into_iter()
                        .map(|v| v as u32)
                        .collect(),
                    None => (0..n as u32).collect(),
                };
                let material = prim["material"]
                    .as_u64()
                    .and_then(|m| doc["materials"][m as usize]["name"].as_str())
                    .unwrap_or("")
                    .to_string();
                out.push(GlbMesh {
                    name: name.clone(),
                    material,
                    extras: extras.clone(),
                    positions: vec3(pos),
                    normals: vec3(opt("NORMAL", 3)?),
                    uv1: vec2(opt("TEXCOORD_0", 2)?),
                    uv2: vec2(opt("TEXCOORD_1", 2)?),
                    indices,
                    rise_m: opt("_KJK_RISE_M", 1)?
                        .into_iter()
                        .map(|v| v as f32)
                        .collect(),
                });
            }
        }
        take_corners(&mut out, named_corners)?;
        Ok(out)
    }

    /// The attribute `key` of every mesh primitive, in the order of `meshes`,
    /// for an attribute of four numbers for each corner. Empty for a primitive
    /// without it.
    pub(crate) fn fours(&self, key: &str) -> Result<Vec<Vec<[f32; 4]>>, String> {
        let mut out = Vec::new();
        for mesh in self.doc["meshes"].as_array().into_iter().flatten() {
            for prim in mesh["primitives"].as_array().into_iter().flatten() {
                let numbers = match prim["attributes"][key].as_u64() {
                    Some(index) => read_accessor(&self.doc, self.bin, index as usize, 4)?,
                    None => Vec::new(),
                };
                out.push(
                    numbers
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| c.map(|v| v as f32))
                        .collect(),
                );
            }
        }
        Ok(out)
    }
}

/// Applies a row-major matrix to a point.
pub fn transform_point(m: &Matrix, p: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
}

/// Applies a row-major matrix's rotation to a direction, renormalised.
pub fn transform_dir(m: &Matrix, d: [f32; 3]) -> [f32; 3] {
    let v = [0, 1, 2].map(|r| m[r][0] * d[0] + m[r][1] * d[1] + m[r][2] * d[2]);
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-12 {
        v.map(|c| c / len)
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// `texture|lightmap` for a mesh.
pub fn material_name(texture: Option<&str>, lightmap: Option<&str>) -> String {
    format!("{}|{}", texture.unwrap_or(""), lightmap.unwrap_or(""))
}

/// Builds the export `.glb` and its manifest for one room or model: every drawable mesh in model space, plus a
/// `WALKMESH` mesh from the room's walkable faces (given in world space,
/// moved into model space by `offset`). The manifest's `tri_cap` is the
/// most triangles a replacement of it may hold
/// (`replacement::MOST_TRIANGLES`).
pub fn export_room(
    ir: &ModelIr,
    walk_world: &[[[f32; 3]; 3]],
    offset: [f32; 3],
) -> (Vec<u8>, Value) {
    let mut meshes = Vec::new();
    let mut manifest = Vec::new();
    let mut total_tris = 0usize;
    for (i, mesh) in ir.meshes.iter().enumerate() {
        let node = ir.nodes.get(mesh.node);
        let world = node.map_or(asset_odyssey::model::IDENTITY, |n| n.world);
        let node_name = node.map_or("", |n| n.name.as_str());
        let positions: Vec<[f32; 3]> = mesh
            .positions
            .iter()
            .map(|p| transform_point(&world, *p))
            .collect();
        let normals: Vec<[f32; 3]> = mesh
            .normals
            .iter()
            .map(|d| transform_dir(&world, *d))
            .collect();
        let tris = mesh.indices.len() / 3;
        total_tris += tris;
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        for p in &positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        let extras = json!({
            "kjk_index": i,
            "node": node_name,
            "node_index": mesh.node,
            "texture": mesh.texture,
            "lightmap": mesh.lightmap,
            "tris": tris,
            "verts": positions.len(),
            "skinned": mesh.skin.is_some(),
            "dangly": mesh.dangly.is_some(),
            "referenced": mesh.referenced,
            "animated": node.is_some_and(|n| n.animated),
            "glow": mesh.self_illum.iter().any(|c| *c > 0.0),
            "has_uv2": !mesh.uv2.is_empty(),
        });
        let mut entry = extras.clone();
        entry["min"] = json!(min);
        entry["max"] = json!(max);
        manifest.push(entry);
        meshes.push(GlbMesh {
            name: format!("kjk:{i:03}:{node_name}"),
            material: material_name(mesh.texture.as_deref(), mesh.lightmap.as_deref()),
            extras,
            positions,
            normals,
            uv1: mesh.uv1.clone(),
            uv2: mesh.uv2.clone(),
            indices: mesh.indices.clone(),
            rise_m: Vec::new(),
        });
    }
    let mut walk = GlbMesh {
        name: "WALKMESH".into(),
        material: "WALKMESH|".into(),
        extras: json!({"kjk_walkmesh": true}),
        ..Default::default()
    };
    for tri in walk_world {
        let a = tri[0];
        let b = tri[1];
        let c = tri[2];
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = transform_dir(
            &asset_odyssey::model::IDENTITY,
            [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ],
        );
        for p in tri {
            walk.indices.push(walk.positions.len() as u32);
            walk.positions
                .push([p[0] - offset[0], p[1] - offset[1], p[2] - offset[2]]);
            walk.normals.push(n);
        }
    }
    let walk_tris = walk.indices.len() / 3;
    meshes.push(walk);
    let cap = crate::replacement::MOST_TRIANGLES;
    let asset = json!({"room": ir.name, "room_offset": offset, "tris": total_tris, "tri_cap": cap, "walk_tris": walk_tris});
    let manifest = json!({
        "room": ir.name,
        "room_offset": offset,
        "tris": total_tris,
        "tri_cap": cap,
        "walk_tris": walk_tris,
        "meshes": manifest,
    });
    (write_glb(&meshes, asset), manifest)
}
