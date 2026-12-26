//! glTF 2.0 in one file (`.glb`), as Blender and Unreal's exporters write it,
//! with or without `EXT_meshopt_compression`.

use body_motion::pose::Joint;
use glam::{Affine3A, Mat4, Quat, Vec3};
use serde_json::Value;

use crate::motion::{Bone, Motion, joint, near};

struct File {
    json: Value,
    bin: Vec<u8>,
}

/// The bytes of a matrix in a buffer.
#[derive(Clone, Copy)]
#[repr(C)]
struct Matrix([u8; 64]);

impl Default for Matrix {
    fn default() -> Matrix {
        Matrix([0; 64])
    }
}

fn number(v: &Value, key: &str) -> Option<usize> {
    v.get(key)?.as_u64().map(|n| n as usize)
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn floats<const N: usize>(v: Option<&Value>, other: [f32; N]) -> [f32; N] {
    let Some(values) = v.and_then(Value::as_array) else {
        return other;
    };
    std::array::from_fn(|i| {
        values
            .get(i)
            .and_then(Value::as_f64)
            .map_or(other[i], |f| f as f32)
    })
}

impl File {
    fn open(bytes: &[u8]) -> Result<File, String> {
        let word = |at: usize| -> Result<usize, String> {
            let b = bytes.get(at..at + 4).ok_or("the file is cut short")?;
            Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        };
        if bytes.get(..4) != Some(b"glTF") {
            return Err("not a .glb file".into());
        }
        let long = word(12)?;
        let json = serde_json::from_slice(bytes.get(20..20 + long).ok_or("the file is cut short")?)
            .map_err(|e| e.to_string())?;
        let at = 20 + long;
        let bin = match word(at) {
            Ok(long) => bytes
                .get(at + 8..at + 8 + long)
                .ok_or("the file is cut short")?
                .to_vec(),
            Err(_) => Vec::new(),
        };
        Ok(File { json, bin })
    }

    /// The bytes of a buffer view and how far apart its elements are.
    fn view(&self, index: usize) -> Result<(Vec<u8>, Option<usize>), String> {
        let view = list(&self.json, "bufferViews")
            .get(index)
            .ok_or("no such buffer view")?;
        let cut = |v: &Value| {
            let from = number(v, "byteOffset").unwrap_or(0);
            let long = number(v, "byteLength").unwrap_or(0);
            self.bin
                .get(from..from + long)
                .ok_or("a buffer view is outside the file")
        };
        let packed = view
            .get("extensions")
            .and_then(|e| e.get("EXT_meshopt_compression"));
        let Some(packed) = packed else {
            return Ok((cut(view)?.to_vec(), number(view, "byteStride")));
        };
        let data = cut(packed)?;
        let count = number(packed, "count").unwrap_or(0);
        let stride = number(packed, "byteStride").unwrap_or(0);
        if packed.get("mode").and_then(Value::as_str) != Some("ATTRIBUTES") {
            return Err("a compressed buffer that holds no numbers".into());
        }
        fn unpack<const N: usize>(data: &[u8], count: usize) -> Result<Vec<[u8; N]>, String>
        where
            [u8; N]: Default,
        {
            meshopt::decode_vertex_buffer::<[u8; N]>(data, count).map_err(|e| e.to_string())
        }
        let mut bytes: Vec<u8> = match stride {
            4 => unpack::<4>(data, count)?.concat(),
            8 => unpack::<8>(data, count)?.concat(),
            12 => unpack::<12>(data, count)?.concat(),
            16 => unpack::<16>(data, count)?.concat(),
            64 => meshopt::decode_vertex_buffer::<Matrix>(data, count)
                .map_err(|e| e.to_string())?
                .iter()
                .flat_map(|m| m.0)
                .collect(),
            _ => {
                return Err(format!(
                    "a compressed buffer with {stride} bytes for each element"
                ));
            }
        };
        let words = |b: &[u8]| -> Vec<u32> {
            (b.as_chunks::<4>().0.iter())
                .map(|b| u32::from_le_bytes(*b))
                .collect()
        };
        match packed
            .get("filter")
            .and_then(Value::as_str)
            .unwrap_or("NONE")
        {
            "NONE" => {}
            "QUATERNION" => {
                let mut turns: Vec<[i16; 4]> = bytes
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|b| std::array::from_fn(|i| i16::from_le_bytes([b[2 * i], b[2 * i + 1]])))
                    .collect();
                meshopt::decode_filter_quat(&mut turns);
                bytes = turns
                    .iter()
                    .flatten()
                    .flat_map(|v| v.to_le_bytes())
                    .collect();
            }
            "EXPONENTIAL" => {
                let mut values: Vec<[u32; 1]> = words(&bytes).into_iter().map(|w| [w]).collect();
                meshopt::decode_filter_exp(&mut values);
                bytes = values.iter().flat_map(|v| v[0].to_le_bytes()).collect();
            }
            other => return Err(format!("a buffer packed as {other}")),
        }
        Ok((bytes, Some(stride)))
    }

    fn accessor<const N: usize>(&self, index: usize) -> Result<Vec<[f32; N]>, String> {
        let accessor = list(&self.json, "accessors")
            .get(index)
            .ok_or("no such accessor")?;
        let count = number(accessor, "count").unwrap_or(0);
        let kind = number(accessor, "componentType").unwrap_or(0);
        let size = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err(format!("numbers of kind {kind}")),
        };
        let normal = accessor
            .get("normalized")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let (bytes, stride) =
            self.view(number(accessor, "bufferView").ok_or("an accessor without a buffer view")?)?;
        let (from, stride) = (
            number(accessor, "byteOffset").unwrap_or(0),
            stride.unwrap_or(size * N),
        );
        (0..count)
            .map(|i| {
                let mut row = [0.0f32; N];
                for (c, value) in row.iter_mut().enumerate() {
                    let at = from + i * stride + c * size;
                    let b = bytes
                        .get(at..at + size)
                        .ok_or("an accessor is outside its buffer")?;
                    *value = match kind {
                        5120 => f32::from(b[0] as i8) / if normal { 127.0 } else { 1.0 },
                        5121 => f32::from(b[0]) / if normal { 255.0 } else { 1.0 },
                        5122 => {
                            f32::from(i16::from_le_bytes([b[0], b[1]]))
                                / if normal { 32767.0 } else { 1.0 }
                        }
                        5123 => {
                            f32::from(u16::from_le_bytes([b[0], b[1]]))
                                / if normal { 65535.0 } else { 1.0 }
                        }
                        5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
                        _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                    };
                }
                Ok(row)
            })
            .collect()
    }
}

/// The names of the clips in a file.
pub fn clips(bytes: &[u8]) -> Result<Vec<String>, String> {
    let file = File::open(bytes)?;
    Ok(names(&file))
}

fn names(file: &File) -> Vec<String> {
    (list(&file.json, "animations").iter().enumerate())
        .map(|(i, a)| {
            a.get("name")
                .and_then(Value::as_str)
                .map_or_else(|| format!("clip{i}"), str::to_string)
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Trs {
    at: Vec3,
    turn: Quat,
    size: Vec3,
}

struct Track {
    node: usize,
    path: String,
    times: Vec<f32>,
    values: Vec<[f32; 4]>,
    steps: bool,
}

impl Track {
    fn at(&self, time: f32) -> [f32; 4] {
        let after = self.times.partition_point(|t| *t <= time);
        if after == 0 {
            return self.values[0];
        }
        let last = self.values.len() - 1;
        if after > last || self.steps {
            return self.values[(after - 1).min(last)];
        }
        let (a, b) = (self.times[after - 1], self.times[after]);
        let t = ((time - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
        let (a, b) = (self.values[after - 1], self.values[after]);
        if self.path == "rotation" {
            near(Quat::from_array(a), Quat::from_array(b), t).to_array()
        } else {
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
        }
    }
}

/// The clip `wanted` (the first one without a name), `rate` times each second.
pub fn read(bytes: &[u8], wanted: Option<&str>, rate: f32) -> Result<Motion, String> {
    let file = File::open(bytes)?;
    let names = names(&file);
    let index = match wanted {
        None => 0,
        Some(wanted) => (names.iter().position(|n| n.eq_ignore_ascii_case(wanted)))
            .ok_or_else(|| format!("no clip {wanted}. The file has {}", names.join(", ")))?,
    };
    // A file with a body and no clips tells how its skeleton rests.
    let none = Value::Null;
    let clip = list(&file.json, "animations").get(index).unwrap_or(&none);
    let nodes = list(&file.json, "nodes");
    let mut parents: Vec<Option<usize>> = vec![None; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        for child in list(node, "children").iter().filter_map(Value::as_u64) {
            if let Some(parent) = parents.get_mut(child as usize) {
                *parent = Some(i);
            }
        }
    }
    let rest: Vec<Trs> = nodes
        .iter()
        .map(|node| {
            if node.get("matrix").is_some() {
                let m = Mat4::from_cols_array(&floats(
                    node.get("matrix"),
                    Mat4::IDENTITY.to_cols_array(),
                ));
                let (size, turn, at) = m.to_scale_rotation_translation();
                return Trs { at, turn, size };
            }
            Trs {
                at: Vec3::from_array(floats(node.get("translation"), [0.0; 3])),
                turn: Quat::from_array(floats(node.get("rotation"), [0.0, 0.0, 0.0, 1.0])),
                size: Vec3::from_array(floats(node.get("scale"), [1.0; 3])),
            }
        })
        .collect();
    let mut tracks = Vec::new();
    for channel in list(clip, "channels") {
        let target = channel.get("target").ok_or("a channel without a target")?;
        let (Some(node), Some(path)) = (
            number(target, "node"),
            target.get("path").and_then(Value::as_str),
        ) else {
            continue;
        };
        let sampler = (number(channel, "sampler").and_then(|s| list(clip, "samplers").get(s)))
            .ok_or("no sampler")?;
        let times: Vec<f32> = (file.accessor::<1>(number(sampler, "input").ok_or("no input")?)?)
            .into_iter()
            .map(|t| t[0])
            .collect();
        let output = number(sampler, "output").ok_or("no output")?;
        let mut values: Vec<[f32; 4]> = match path {
            "rotation" => file.accessor::<4>(output)?,
            "translation" | "scale" => file
                .accessor::<3>(output)?
                .into_iter()
                .map(|v| [v[0], v[1], v[2], 0.0])
                .collect(),
            _ => continue,
        };
        let way = sampler
            .get("interpolation")
            .and_then(Value::as_str)
            .unwrap_or("LINEAR");
        if way == "CUBICSPLINE" {
            // In, value, out. The keys are close enough to go straight.
            values = values.as_chunks::<3>().0.iter().map(|v| v[1]).collect();
        }
        if times.is_empty() || values.len() != times.len() {
            continue;
        }
        tracks.push(Track {
            node,
            path: path.into(),
            times,
            values,
            steps: way == "STEP",
        });
    }
    let length = tracks
        .iter()
        .filter_map(|t| t.times.last().copied())
        .fold(0.0, f32::max);
    let first = tracks
        .iter()
        .filter_map(|t| t.times.first().copied())
        .fold(length, f32::min);
    let order = body_motion::pose::order(&parents);
    let globals = |local: &[Trs]| -> Vec<Affine3A> {
        let mut global = vec![Affine3A::IDENTITY; local.len()];
        for &n in &order {
            let own = Affine3A::from_scale_rotation_translation(
                local[n].size,
                local[n].turn.normalize(),
                local[n].at,
            );
            global[n] = parents[n].map_or(own, |p| global[p] * own);
        }
        global
    };
    let place = |local: &[Trs]| -> Vec<Joint> { globals(local).into_iter().map(joint).collect() };
    let mut resting = place(&rest);
    let mut rested = false;
    // A skin knows how its joints stood when it was put on them. That is a
    // better rest than whatever pose the file was saved in.
    for skin in list(&file.json, "skins") {
        let Some(matrices) = number(skin, "inverseBindMatrices") else {
            continue;
        };
        let bound: Vec<(usize, Affine3A)> = (list(skin, "joints").iter().filter_map(Value::as_u64))
            .zip(file.accessor::<16>(matrices)?)
            .map(|(j, m)| {
                (
                    j as usize,
                    Affine3A::from_mat4(Mat4::from_cols_array(&m).inverse()),
                )
            })
            .filter(|(j, _)| *j < nodes.len())
            .collect();
        // The skin's own space may lie turned in the file's. The topmost joint
        // seldom moves, so it tells how, to a quarter turn.
        let Some(&(top, was)) = order
            .iter()
            .find_map(|n| bound.iter().find(|(j, _)| j == n))
        else {
            continue;
        };
        let space = globals(&rest)[top] * was.inverse();
        let size = space.matrix3.determinant().abs().cbrt();
        let space = Affine3A::from_scale_rotation_translation(
            Vec3::splat(size),
            quarter(joint(space).turn),
            Vec3::ZERO,
        );
        for (j, was) in bound {
            resting[j] = joint(space * was);
        }
        rested = true;
    }
    let count = ((length - first) * rate).round() as usize + 1;
    let frames = (0..count)
        .map(|i| {
            let mut local = rest.clone();
            for track in &tracks {
                let v = track.at(first + i as f32 / rate);
                let node = &mut local[track.node];
                match track.path.as_str() {
                    "rotation" => node.turn = Quat::from_array(v),
                    "translation" => node.at = Vec3::new(v[0], v[1], v[2]),
                    _ => node.size = Vec3::new(v[0], v[1], v[2]),
                }
            }
            place(&local)
        })
        .collect();
    let bones = (nodes.iter().zip(&parents).zip(resting))
        .map(|((node, parent), rest)| Bone {
            name: node
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
            parent: *parent,
            rest,
        })
        .collect();
    Ok(Motion {
        name: names.get(index).cloned().unwrap_or(String::new()),
        step: 1.0 / rate,
        bones,
        rested,
        frames,
    })
}

/// The nearest turn that takes every axis to an axis.
fn quarter(turn: Quat) -> Quat {
    let snap = |v: Vec3| {
        let a = v.abs();
        if a.x >= a.y && a.x >= a.z {
            Vec3::X * v.x.signum()
        } else if a.y >= a.z {
            Vec3::Y * v.y.signum()
        } else {
            Vec3::Z * v.z.signum()
        }
    };
    let (x, y) = (snap(turn * Vec3::X), snap(turn * Vec3::Y));
    if x.dot(y).abs() > 0.5 {
        return Quat::IDENTITY;
    }
    Quat::from_mat3(&glam::Mat3::from_cols(x, y, x.cross(y))).normalize()
}
