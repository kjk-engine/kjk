//! Minimal pure-Rust glTF 2.0 (`.glb` and `.gltf`) skeletal animation parser.
//!
//! Uses only `serde_json` and `glam` (already workspace dependencies) so we
//! add zero new crates while supporting Mixamo (FBX→glTF/GLB), Blender, and
//! any standard humanoid glTF 2.0 animation asset.

use std::path::Path;

use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;

use super::{Frame, SourceBone, SourceClip};

const GLB_MAGIC: u32 = u32::from_le_bytes(*b"glTF");
const CHUNK_JSON: u32 = u32::from_le_bytes(*b"JSON");
const CHUNK_BIN: u32 = u32::from_le_bytes(*b"BIN\0");
const COMPONENT_FLOAT: u32 = 5126;
const SAMPLE_FPS: f32 = 30.0;

#[derive(Deserialize)]
struct GltfDoc {
    #[serde(default)]
    nodes: Vec<GltfNode>,
    #[serde(default)]
    buffers: Vec<GltfBuffer>,
    #[serde(default, rename = "bufferViews")]
    buffer_views: Vec<GltfBufferView>,
    #[serde(default)]
    accessors: Vec<GltfAccessor>,
    #[serde(default)]
    animations: Vec<GltfAnimation>,
}

#[derive(Deserialize)]
struct GltfNode {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    children: Vec<usize>,
    #[serde(default)]
    translation: Option<[f32; 3]>,
    #[serde(default)]
    rotation: Option<[f32; 4]>,
    #[serde(default)]
    matrix: Option<[f32; 16]>,
}

#[derive(Deserialize)]
struct GltfBuffer {
    #[serde(default)]
    uri: Option<String>,
}

#[derive(Deserialize)]
struct GltfBufferView {
    buffer: usize,
    #[serde(default, rename = "byteOffset")]
    byte_offset: usize,
    #[serde(rename = "byteLength")]
    byte_length: usize,
    #[serde(default, rename = "byteStride")]
    byte_stride: Option<usize>,
}

#[derive(Deserialize)]
struct GltfAccessor {
    #[serde(rename = "bufferView")]
    buffer_view: Option<usize>,
    #[serde(default, rename = "byteOffset")]
    byte_offset: usize,
    #[serde(rename = "componentType")]
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct GltfAnimation {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    channels: Vec<GltfChannel>,
    #[serde(default)]
    samplers: Vec<GltfSampler>,
}

#[derive(Deserialize)]
struct GltfChannel {
    sampler: usize,
    target: GltfTarget,
}

#[derive(Deserialize)]
struct GltfTarget {
    node: Option<usize>,
    path: String,
}

#[derive(Deserialize)]
struct GltfSampler {
    input: usize,
    output: usize,
    #[serde(default)]
    interpolation: Option<String>,
}

/// Parses a binary `.glb` file into a [`SourceClip`], optionally selecting a
/// named animation clip from multi-clip bundles (such as Quaternius UAL).
pub fn parse_glb(bytes: &[u8], fallback_name: &str) -> Result<SourceClip, String> {
    parse_glb_named(bytes, fallback_name, None)
}

pub fn parse_glb_named(
    bytes: &[u8],
    fallback_name: &str,
    wanted: Option<&str>,
) -> Result<SourceClip, String> {
    if bytes.len() < 12 {
        return Err("GLB too short for header".into());
    }
    let magic = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    if magic != GLB_MAGIC {
        return Err("invalid GLB magic header".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != 2 {
        return Err(format!("unsupported GLB version {version} (expected 2)"));
    }

    let mut json_chunk: Option<&[u8]> = None;
    let mut bin_chunk: Option<&[u8]> = None;
    let mut offset = 12usize;
    while offset + 8 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let kind = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap());
        offset += 8;
        if offset + len > bytes.len() {
            return Err("GLB chunk extends past end of file".into());
        }
        let data = &bytes[offset..offset + len];
        match kind {
            CHUNK_JSON if json_chunk.is_none() => json_chunk = Some(data),
            CHUNK_BIN if bin_chunk.is_none() => bin_chunk = Some(data),
            _ => {}
        }
        offset += len;
    }

    let json = json_chunk.ok_or("GLB has no JSON chunk")?;
    let text = std::str::from_utf8(json).map_err(|e| format!("GLB JSON UTF-8: {e}"))?;
    let doc: GltfDoc = serde_json::from_str(text).map_err(|e| format!("GLB JSON parse: {e}"))?;
    let buffers = resolve_buffers(&doc.buffers, bin_chunk, None)?;
    extract_clip(&doc, &buffers, fallback_name, wanted)
}

/// Parses a JSON `.gltf` file into a [`SourceClip`].
pub fn parse_gltf(
    text: &str,
    base_dir: Option<&Path>,
    fallback_name: &str,
) -> Result<SourceClip, String> {
    parse_gltf_named(text, base_dir, fallback_name, None)
}

pub fn parse_gltf_named(
    text: &str,
    base_dir: Option<&Path>,
    fallback_name: &str,
    wanted: Option<&str>,
) -> Result<SourceClip, String> {
    let doc: GltfDoc = serde_json::from_str(text).map_err(|e| format!("glTF JSON parse: {e}"))?;
    let buffers = resolve_buffers(&doc.buffers, None, base_dir)?;
    extract_clip(&doc, &buffers, fallback_name, wanted)
}

fn resolve_buffers(
    specs: &[GltfBuffer],
    bin_chunk: Option<&[u8]>,
    base_dir: Option<&Path>,
) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::with_capacity(specs.len());
    for (idx, spec) in specs.iter().enumerate() {
        match &spec.uri {
            None => {
                if idx == 0
                    && let Some(bin) = bin_chunk
                {
                    out.push(bin.to_vec());
                } else {
                    return Err(format!("glTF buffer {idx} has no URI and no BIN chunk"));
                }
            }
            Some(uri) if uri.starts_with("data:") => {
                let (_, payload) = uri
                    .split_once(";base64,")
                    .ok_or_else(|| format!("glTF buffer {idx}: unsupported data URI"))?;
                out.push(decode_base64(payload)?);
            }
            Some(uri) => {
                let dir = base_dir.ok_or_else(|| {
                    format!("glTF buffer {idx} references external file '{uri}' without base dir")
                })?;
                let path = dir.join(uri);
                let data = std::fs::read(&path)
                    .map_err(|e| format!("reading glTF buffer {}: {e}", path.display()))?;
                out.push(data);
            }
        }
    }
    Ok(out)
}

fn extract_clip(
    doc: &GltfDoc,
    buffers: &[Vec<u8>],
    fallback_name: &str,
    wanted: Option<&str>,
) -> Result<SourceClip, String> {
    if doc.nodes.is_empty() {
        return Err("glTF has no nodes".into());
    }
    if doc.animations.is_empty() {
        return Err("glTF has no animations".into());
    }
    let anim = match wanted {
        Some(target) => {
            let needle = target.to_ascii_lowercase();
            doc.animations
                .iter()
                .find(|a| {
                    a.name
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(target))
                })
                .or_else(|| {
                    doc.animations.iter().find(|a| {
                        a.name
                            .as_deref()
                            .is_some_and(|n| n.to_ascii_lowercase().contains(&needle))
                    })
                })
                .ok_or_else(|| {
                    let avail: Vec<&str> = doc
                        .animations
                        .iter()
                        .filter_map(|a| a.name.as_deref())
                        .collect();
                    format!(
                        "glTF has no animation matching '{target}'. Available ({}): {}",
                        avail.len(),
                        avail.join(", ")
                    )
                })?
        }
        None => &doc.animations[0],
    };

    let mut parents: Vec<Option<usize>> = vec![None; doc.nodes.len()];
    for (parent, node) in doc.nodes.iter().enumerate() {
        for &child in &node.children {
            if child < parents.len() {
                parents[child] = Some(parent);
            }
        }
    }

    let bones: Vec<SourceBone> = doc
        .nodes
        .iter()
        .enumerate()
        .map(|(idx, node)| SourceBone {
            name: node.name.clone().unwrap_or_else(|| format!("node_{idx}")),
            parent: parents[idx],
            rest_local: node_rest_frame(node),
            end_offset: None,
        })
        .collect();

    #[derive(Clone, Copy)]
    enum Interp {
        Linear,
        Step,
        CubicSpline,
    }
    struct TranslationTrack {
        node: usize,
        interp: Interp,
        times: Vec<f32>,
        values: Vec<Vec3>,
    }
    struct RotationTrack {
        node: usize,
        interp: Interp,
        times: Vec<f32>,
        values: Vec<Quat>,
    }

    let mut pos_tracks: Vec<TranslationTrack> = Vec::new();
    let mut rot_tracks: Vec<RotationTrack> = Vec::new();
    let mut max_time = 0.0_f32;

    for ch in &anim.channels {
        let Some(node) = ch.target.node.filter(|&n| n < bones.len()) else {
            continue;
        };
        let Some(sampler) = anim.samplers.get(ch.sampler) else {
            continue;
        };
        let interp = match sampler.interpolation.as_deref() {
            Some("STEP") => Interp::Step,
            Some("CUBICSPLINE") => Interp::CubicSpline,
            _ => Interp::Linear,
        };
        let times = read_scalars(doc, buffers, sampler.input)?;
        if let Some(&last) = times.last() {
            max_time = max_time.max(last);
        }
        match ch.target.path.as_str() {
            "translation" => {
                let raw = read_vec3s(doc, buffers, sampler.output)?;
                let values = match interp {
                    Interp::CubicSpline => {
                        raw.chunks(3).filter_map(|c| c.get(1).copied()).collect()
                    }
                    _ => raw,
                };
                if !times.is_empty() && !values.is_empty() {
                    pos_tracks.push(TranslationTrack {
                        node,
                        interp,
                        times,
                        values,
                    });
                }
            }
            "rotation" => {
                let raw = read_quats(doc, buffers, sampler.output)?;
                let values = match interp {
                    Interp::CubicSpline => {
                        raw.chunks(3).filter_map(|c| c.get(1).copied()).collect()
                    }
                    _ => raw,
                };
                if !times.is_empty() && !values.is_empty() {
                    rot_tracks.push(RotationTrack {
                        node,
                        interp,
                        times,
                        values,
                    });
                }
            }
            _ => {}
        }
    }

    if pos_tracks.is_empty() && rot_tracks.is_empty() {
        return Err("glTF animation has no translation or rotation channels".into());
    }

    let frame_count = ((max_time * SAMPLE_FPS).round() as usize).max(1) + 1;
    let dt = if frame_count > 1 && max_time > 0.0 {
        max_time / (frame_count - 1) as f32
    } else {
        0.0
    };

    let mut times = Vec::with_capacity(frame_count);
    let mut frames = Vec::with_capacity(frame_count);
    for i in 0..frame_count {
        let t = i as f32 * dt;
        times.push(t);
        let mut locals: Vec<Frame> = bones.iter().map(|b| b.rest_local).collect();
        for track in &pos_tracks {
            locals[track.node].position = sample_vec3(
                &track.times,
                &track.values,
                t,
                matches!(track.interp, Interp::Step),
            );
        }
        for track in &rot_tracks {
            locals[track.node].rotation = sample_quat(
                &track.times,
                &track.values,
                t,
                matches!(track.interp, Interp::Step),
            );
        }
        frames.push(locals);
    }

    let name = anim
        .name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or(fallback_name)
        .to_ascii_lowercase();

    Ok(SourceClip {
        name,
        bones,
        times,
        frames,
    })
}

fn node_rest_frame(node: &GltfNode) -> Frame {
    if let Some(m) = node.matrix {
        let mat = Mat4::from_cols_array(&m);
        let (_, rot, trans) = mat.to_scale_rotation_translation();
        return Frame {
            rotation: rot.normalize(),
            position: trans,
        };
    }
    let position = node.translation.map_or(Vec3::ZERO, Vec3::from_array);
    let rotation = node.rotation.map_or(Quat::IDENTITY, |[x, y, z, w]| {
        Quat::from_xyzw(x, y, z, w).normalize()
    });
    Frame { rotation, position }
}

fn accessor_slice<'a>(
    doc: &'a GltfDoc,
    buffers: &'a [Vec<u8>],
    idx: usize,
    expected_kind: &str,
    comps: usize,
) -> Result<(&'a [u8], usize, usize), String> {
    let acc = doc
        .accessors
        .get(idx)
        .ok_or_else(|| format!("glTF accessor {idx} out of bounds"))?;
    if acc.component_type != COMPONENT_FLOAT {
        return Err(format!(
            "glTF accessor {idx}: expected FLOAT (5126), got {}",
            acc.component_type
        ));
    }
    if acc.kind != expected_kind {
        return Err(format!(
            "glTF accessor {idx}: expected {expected_kind}, got {}",
            acc.kind
        ));
    }
    let view_idx = acc
        .buffer_view
        .ok_or_else(|| format!("glTF accessor {idx}: sparse accessors not supported"))?;
    let view = doc
        .buffer_views
        .get(view_idx)
        .ok_or_else(|| format!("glTF bufferView {view_idx} out of bounds"))?;
    let buf = buffers
        .get(view.buffer)
        .ok_or_else(|| format!("glTF buffer {} out of bounds", view.buffer))?;
    let elem_bytes = comps * 4;
    let stride = view.byte_stride.unwrap_or(elem_bytes);
    let start = view.byte_offset + acc.byte_offset;
    let needed = if acc.count == 0 {
        0
    } else {
        (acc.count - 1) * stride + elem_bytes
    };
    if start + needed > buf.len() || acc.byte_offset + needed > view.byte_length {
        return Err(format!("glTF accessor {idx} overflows bufferView"));
    }
    Ok((&buf[start..], stride, acc.count))
}

fn read_f32(slice: &[u8]) -> f32 {
    f32::from_le_bytes(slice[0..4].try_into().unwrap())
}

fn read_scalars(doc: &GltfDoc, buffers: &[Vec<u8>], idx: usize) -> Result<Vec<f32>, String> {
    let (data, stride, count) = accessor_slice(doc, buffers, idx, "SCALAR", 1)?;
    Ok((0..count).map(|i| read_f32(&data[i * stride..])).collect())
}

fn read_vec3s(doc: &GltfDoc, buffers: &[Vec<u8>], idx: usize) -> Result<Vec<Vec3>, String> {
    let (data, stride, count) = accessor_slice(doc, buffers, idx, "VEC3", 3)?;
    Ok((0..count)
        .map(|i| {
            let at = i * stride;
            Vec3::new(
                read_f32(&data[at..]),
                read_f32(&data[at + 4..]),
                read_f32(&data[at + 8..]),
            )
        })
        .collect())
}

fn read_quats(doc: &GltfDoc, buffers: &[Vec<u8>], idx: usize) -> Result<Vec<Quat>, String> {
    let (data, stride, count) = accessor_slice(doc, buffers, idx, "VEC4", 4)?;
    Ok((0..count)
        .map(|i| {
            let at = i * stride;
            Quat::from_xyzw(
                read_f32(&data[at..]),
                read_f32(&data[at + 4..]),
                read_f32(&data[at + 8..]),
                read_f32(&data[at + 12..]),
            )
            .normalize()
        })
        .collect())
}

fn bracket(times: &[f32], t: f32) -> (usize, usize, f32) {
    if times.len() <= 1 || t <= times[0] {
        return (0, 0, 0.0);
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return (last, last, 0.0);
    }
    let hi = times.partition_point(|&x| x < t).clamp(1, last);
    let lo = hi - 1;
    let span = times[hi] - times[lo];
    let alpha = if span > 1e-6 {
        ((t - times[lo]) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (lo, hi, alpha)
}

fn sample_vec3(times: &[f32], values: &[Vec3], t: f32, step: bool) -> Vec3 {
    let (lo, hi, alpha) = bracket(times, t);
    let a = values[lo.min(values.len() - 1)];
    if step || lo == hi {
        return a;
    }
    let b = values[hi.min(values.len() - 1)];
    a.lerp(b, alpha)
}

fn sample_quat(times: &[f32], values: &[Quat], t: f32, step: bool) -> Quat {
    let (lo, hi, alpha) = bracket(times, t);
    let a = values[lo.min(values.len() - 1)];
    if step || lo == hi {
        return a;
    }
    let b = values[hi.min(values.len() - 1)];
    let b = if a.dot(b) < 0.0 { -b } else { b };
    a.slerp(b, alpha).normalize()
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err(format!("invalid base64 byte 0x{byte:02x}")),
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}
