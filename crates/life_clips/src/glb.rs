//! A character in a `.glb` file, for the clips: read as a model that `Body`
//! and `Skin` take, and written again with clips as animations of the file.
//! The file stands as glTF has it, its head up Y and its face along Z.

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::{MeshIr, ModelIr, NodeIr, SkinIr, matrix};
use glam::{Mat4, Quat, Vec3};
use serde_json::{Value, json};

use crate::clip::Clip;

const JSON: u32 = u32::from_le_bytes(*b"JSON");
const BIN: u32 = u32::from_le_bytes(*b"BIN\0");
const FLOAT: u64 = 5126;
/// The name of the node over a file's own that stands it upright.
const UPRIGHT: &str = "kjk_upright";

/// A `.glb` file's description and its numbers.
pub struct Glb {
    doc: Value,
    bin: Vec<u8>,
}

fn list<'a>(of: &'a Value, key: &str) -> &'a [Value] {
    of[key].as_array().map_or(&[], Vec::as_slice)
}

fn number(of: &Value, key: &str) -> Option<usize> {
    of[key].as_u64().map(|n| n as usize)
}

fn floats<const N: usize>(of: &Value) -> Option<[f32; N]> {
    let all: Vec<f32> = (of.as_array()?.iter())
        .filter_map(|v| v.as_f64().map(|v| v as f32))
        .collect();
    all.try_into().ok()
}

/// A node's own matrix, with its scale.
fn own(node: &Value) -> Mat4 {
    if let Some(columns) = floats::<16>(&node["matrix"]) {
        return Mat4::from_cols_array(&columns);
    }
    Mat4::from_scale_rotation_translation(
        floats(&node["scale"]).map_or(Vec3::ONE, Vec3::from_array),
        floats(&node["rotation"]).map_or(Quat::IDENTITY, Quat::from_array),
        floats(&node["translation"]).map_or(Vec3::ZERO, Vec3::from_array),
    )
}

/// A node as the file has it: its number there, the one above it (in the
/// list this is in), and its matrix from the file's axes.
struct Hung {
    node: usize,
    above: Option<usize>,
    world: Mat4,
}

impl Glb {
    pub fn read(bytes: &[u8]) -> Result<Glb, String> {
        let word = |at: usize| {
            (bytes.get(at..at + 4))
                .and_then(|b| b.try_into().ok())
                .map(u32::from_le_bytes)
                .ok_or_else(|| "the file ends too early".to_string())
        };
        if bytes.get(..4) != Some(b"glTF") {
            return Err("not a .glb file".into());
        }
        let (mut doc, mut bin) = (None, Vec::new());
        let mut at = 12;
        while at + 8 <= bytes.len() {
            let (long, kind) = (word(at)? as usize, word(at + 4)?);
            let chunk = (bytes.get(at + 8..at + 8 + long)).ok_or("the file ends too early")?;
            match kind {
                JSON => doc = Some(serde_json::from_slice(chunk).map_err(|why| why.to_string())?),
                BIN => bin = chunk.to_vec(),
                _ => {}
            }
            at += 8 + long;
        }
        let doc = doc.ok_or("the file has no description")?;
        Ok(Glb { doc, bin })
    }

    fn write(mut self) -> Result<Vec<u8>, String> {
        self.doc["buffers"] = json!([{ "byteLength": self.bin.len() }]);
        let mut text = serde_json::to_vec(&self.doc).map_err(|why| why.to_string())?;
        text.resize(text.len().next_multiple_of(4), b' ');
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let whole = 12 + 8 + text.len() + 8 + self.bin.len();
        let mut out = b"glTF".to_vec();
        out.extend([2, whole as u32].map(u32::to_le_bytes).concat());
        for (kind, chunk) in [(JSON, &text), (BIN, &self.bin)] {
            out.extend([chunk.len() as u32, kind].map(u32::to_le_bytes).concat());
            out.extend(chunk);
        }
        Ok(out)
    }

    /// The numbers of an accessor, one after the other.
    fn numbers(&self, accessor: usize) -> Result<Vec<f32>, String> {
        let bad = || format!("accessor {accessor} cannot be read");
        let of = list(&self.doc, "accessors").get(accessor).ok_or_else(bad)?;
        let view = number(of, "bufferView").ok_or_else(bad)?;
        let view = list(&self.doc, "bufferViews").get(view).ok_or_else(bad)?;
        let width = match of["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            Some("MAT4") => 16,
            _ => return Err(bad()),
        };
        let kind = of["componentType"].as_u64().ok_or_else(bad)?;
        let size = match kind {
            5121 => 1,
            5123 => 2,
            5125 | FLOAT => 4,
            _ => return Err(bad()),
        };
        let whole = match (of["normalized"].as_bool(), size) {
            (Some(true), 1) => 255.0,
            (Some(true), 2) => 65535.0,
            _ => 1.0,
        };
        let from = number(view, "byteOffset").unwrap_or(0) + number(of, "byteOffset").unwrap_or(0);
        let step = number(view, "byteStride").unwrap_or(width * size);
        let count = number(of, "count").ok_or_else(bad)?;
        let mut out = Vec::with_capacity(count * width);
        for at in (0..count).flat_map(|i| (0..width).map(move |w| from + i * step + w * size)) {
            let b = self.bin.get(at..at + size).ok_or_else(bad)?;
            out.push(match (kind, b) {
                (5121, &[b]) => f32::from(b) / whole,
                (5123, &[a, b]) => f32::from(u16::from_le_bytes([a, b])) / whole,
                (5125, &[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]) as f32,
                (_, &[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
                _ => return Err(bad()),
            });
        }
        Ok(out)
    }

    /// The file's nodes, each after the one above it.
    fn hung(&self) -> Vec<Hung> {
        let nodes = list(&self.doc, "nodes");
        let children = |node: usize| {
            (list(&nodes[node], "children").iter())
                .filter_map(Value::as_u64)
                .map(|n| n as usize)
                .filter(|n| *n < nodes.len())
        };
        let mut below = vec![false; nodes.len()];
        (0..nodes.len())
            .flat_map(children)
            .for_each(|n| below[n] = true);
        let mut out: Vec<Hung> = Vec::new();
        for top in (0..nodes.len()).filter(|n| !below[*n]) {
            let mut left = vec![(top, None)];
            while let Some((node, above)) = left.pop() {
                let over = above.map_or(Mat4::IDENTITY, |a: usize| out[a].world);
                let world = over * own(&nodes[node]);
                left.extend(children(node).map(|n| (n, Some(out.len()))));
                out.push(Hung { node, above, world });
            }
        }
        out
    }

    /// The file as a model: upright, in metres, without scales.
    pub fn model(&self) -> Result<ModelIr, String> {
        let nodes = list(&self.doc, "nodes");
        let hung = self.hung();
        // The file's Y is up and its Z ahead, ours are Z and Y.
        let upright = Quat::from_mat3(&glam::Mat3::from_cols(Vec3::NEG_X, Vec3::Z, Vec3::Y));
        let still =
            |name: &str, parent: Option<usize>, (place, turn): (Vec3, Quat), world: Mat4| {
                let (_, whole_turn, whole_place) = world.to_scale_rotation_translation();
                NodeIr {
                    name: name.to_string(),
                    parent,
                    translation: place.to_array(),
                    rotation: turn.to_array(),
                    world: matrix(whole_place.to_array(), whole_turn.normalize().to_array()),
                    animated: true,
                }
            };
        let top = Mat4::from_quat(upright);
        let mut all = vec![still(UPRIGHT, None, (Vec3::ZERO, upright), top)];
        for one in &hung {
            let over = one.above.map_or(Mat4::IDENTITY, |a| hung[a].world);
            let (_, over_turn, over_place) = over.to_scale_rotation_translation();
            let (_, turn, place) = one.world.to_scale_rotation_translation();
            let back = over_turn.normalize().inverse();
            let local = (back * (place - over_place), (back * turn).normalize());
            let name = nodes[one.node]["name"].as_str().unwrap_or("");
            let above = one.above.map_or(0, |a| a + 1);
            all.push(still(name, Some(above), local, top * one.world));
        }
        let place = |node: usize| hung.iter().position(|h| h.node == node);
        let mut meshes = Vec::new();
        for (at, one) in hung.iter().enumerate() {
            let node = &nodes[one.node];
            let Some(mesh) = number(node, "mesh").and_then(|m| list(&self.doc, "meshes").get(m))
            else {
                continue;
            };
            // Each joint: where it is in the list, and what takes the mesh
            // from its own space to where it is at rest.
            let mut joints: Vec<(usize, Mat4)> = vec![(at, one.world)];
            let skin = number(node, "skin").and_then(|s| list(&self.doc, "skins").get(s));
            if let Some(skin) = skin {
                let binds = match number(skin, "inverseBindMatrices") {
                    Some(accessor) => self.numbers(accessor)?,
                    None => Vec::new(),
                };
                joints = (list(skin, "joints").iter().enumerate())
                    .map(|(i, joint)| {
                        let joint = joint.as_u64().and_then(|j| place(j as usize));
                        let joint = joint.ok_or("a skin names no node")?;
                        let bind = (binds.get(i * 16..i * 16 + 16))
                            .map_or(Mat4::IDENTITY, Mat4::from_cols_slice);
                        Ok((joint, hung[joint].world * bind))
                    })
                    .collect::<Result<_, String>>()?;
            }
            for part in list(mesh, "primitives") {
                let read = |name: &str| {
                    (number(&part["attributes"], name))
                        .map(|accessor| self.numbers(accessor))
                        .transpose()
                };
                let positions = read("POSITION")?.ok_or("a mesh has no positions")?;
                let count = positions.len() / 3;
                let by: Vec<[u16; 4]> = match read("JOINTS_0")?.filter(|_| skin.is_some()) {
                    Some(by) => fours(&by).map(|v| v.map(|j| j as u16)).collect(),
                    None => vec![[0; 4]; count],
                };
                let weights: Vec<[f32; 4]> = match read("WEIGHTS_0")?.filter(|_| skin.is_some()) {
                    Some(weights) => (fours(&weights))
                        .map(|v| v.map(|w| w / v.iter().sum::<f32>().max(1e-6)))
                        .collect(),
                    None => vec![[1.0, 0.0, 0.0, 0.0]; count],
                };
                if by.len() != count || weights.len() != count {
                    return Err("a mesh's skin does not fit it".into());
                }
                let moved = (positions.as_chunks().0.iter().zip(by.iter().zip(&weights))).map(
                    |(at, (by, weights))| {
                        let at = Vec3::from_array(*at);
                        let of = |(j, w): (&u16, &f32)| {
                            joints
                                .get(usize::from(*j))
                                .map_or(Vec3::ZERO, |(_, bind)| bind.transform_point3(at) * *w)
                        };
                        by.iter().zip(weights).map(of).sum::<Vec3>().to_array()
                    },
                );
                let positions: Vec<[f32; 3]> = moved.collect();
                let indices = match number(part, "indices") {
                    Some(accessor) => self.numbers(accessor)?.iter().map(|i| *i as u32).collect(),
                    None => (0..count as u32).collect(),
                };
                let skin = SkinIr {
                    joints: joints.iter().map(|(joint, _)| joint + 1).collect(),
                    inverse_binds: Vec::new(),
                    rest_inverse_binds: Vec::new(),
                    vertex_joints: by,
                    vertex_weights: weights,
                };
                meshes.push(mesh_of(positions, indices, skin));
            }
        }
        Ok(ModelIr {
            name: String::new(),
            supermodel: None,
            nodes: all,
            meshes,
            lights: Vec::new(),
            emitters: Vec::new(),
            animations: Vec::new(),
            animation_scale: 1.0,
            affected_by_fog: false,
            refusals: Vec::new(),
            folded: Vec::new(),
        })
    }

    /// More numbers for the file, as an accessor.
    fn add(&mut self, kind: &str, width: usize, numbers: &[f32]) -> usize {
        let from = self.bin.len();
        self.bin
            .extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        let most = |pick: fn(f32, f32) -> f32| -> Vec<f32> {
            (0..width)
                .filter_map(|w| numbers.iter().skip(w).step_by(width).copied().reduce(pick))
                .collect()
        };
        let accessor = json!({
            "bufferView": list(&self.doc, "bufferViews").len(),
            "componentType": FLOAT,
            "count": numbers.len() / width,
            "type": kind,
            "min": most(f32::min),
            "max": most(f32::max),
        });
        let view = json!({"buffer": 0, "byteOffset": from, "byteLength": numbers.len() * 4});
        self.push("bufferViews", view);
        self.push("accessors", accessor)
    }

    /// `value` at the end of the file's list `key`, and its number there.
    fn push(&mut self, key: &str, value: Value) -> usize {
        if !self.doc[key].is_array() {
            self.doc[key] = json!([]);
        }
        if let Some(all) = self.doc[key].as_array_mut() {
            all.push(value);
        }
        list(&self.doc, key).len() - 1
    }

    /// The file with `clips` (`solve::animation`) as animations. `extras` says
    /// of each whether it loops, what it touches and what happens when.
    pub fn with_clips(mut self, clips: &[(&Clip, AnimationIr)]) -> Result<Vec<u8>, String> {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let hung = self.hung();
        let model = self.model()?;
        let bones: Vec<u64> = (list(&self.doc, "skins").iter())
            .flat_map(|skin| list(skin, "joints"))
            .filter_map(Value::as_u64)
            .collect();
        for (clip, solved) in clips {
            let (mut samplers, mut channels) = (Vec::new(), Vec::new());
            for track in &solved.tracks {
                let Some(at) = model.nodes.iter().position(|n| n.name == track.node) else {
                    continue;
                };
                let node = hung[at - 1].node;
                if (solved.root.as_ref()).is_some_and(|root| !under(&model, at, root)) {
                    continue;
                }
                // Above the bones is the character itself. A clip that moved it
                // would hold it in one place of the level.
                if !bones.is_empty() && !bones.contains(&(node as u64)) {
                    continue;
                }
                let over = hung[at - 1].above.map_or(1.0, |above| {
                    let (scale, ..) = hung[above].world.to_scale_rotation_translation();
                    scale.element_sum() / 3.0
                });
                let rest = Vec3::from_array(model.nodes[at].translation);
                let moved = |p: &[f32; 3]| ((rest + Vec3::from_array(*p)) / over).to_array();
                let turns: (Vec<f32>, Vec<[f32; 4]>) = track.orientations.iter().copied().unzip();
                let places: (Vec<f32>, Vec<[f32; 3]>) =
                    track.positions.iter().map(|(t, p)| (*t, moved(p))).unzip();
                for (path, kind, times, numbers) in [
                    ("rotation", "VEC4", turns.0, turns.1.concat()),
                    ("translation", "VEC3", places.0, places.1.concat()),
                ] {
                    if times.is_empty() {
                        continue;
                    }
                    let input = self.add("SCALAR", 1, &times);
                    let output = self.add(kind, numbers.len() / times.len(), &numbers);
                    channels.push(
                        json!({"sampler": samplers.len(), "target": {"node": node, "path": path}}),
                    );
                    samplers
                        .push(json!({"input": input, "output": output, "interpolation": "LINEAR"}));
                }
                self.unlock(node);
            }
            let extras = json!({
                "loops": clip.loops,
                "blend": clip.blend,
                "upper_body": clip.upper,
                "seat": clip.seat,
                "wall": clip.wall,
                "top": clip.top,
                "side": clip.side,
                "events": clip.events,
            });
            let animation = json!({"name": clip.name, "samplers": samplers, "channels": channels, "extras": extras});
            self.push("animations", animation);
        }
        self.write()
    }

    /// `node`'s place, turn and scale apart: a clip cannot move a node that
    /// has them as one matrix.
    fn unlock(&mut self, node: usize) {
        let of = &mut self.doc["nodes"][node];
        if of["matrix"].is_array() {
            let (scale, turn, place) = own(of).to_scale_rotation_translation();
            of["scale"] = json!(scale.to_array());
            of["rotation"] = json!(turn.to_array());
            of["translation"] = json!(place.to_array());
            if let Some(all) = of.as_object_mut() {
                all.remove("matrix");
            }
        }
    }
}

fn fours(numbers: &[f32]) -> impl Iterator<Item = [f32; 4]> + '_ {
    numbers.as_chunks().0.iter().copied()
}

/// Whether node `at` of `model` is `root` or hangs under it.
fn under(model: &ModelIr, at: usize, root: &str) -> bool {
    std::iter::successors(Some(at), |n| model.nodes[*n].parent).any(|n| model.nodes[n].name == root)
}

/// A mesh in the file's own axes, which the first node of a model has.
fn mesh_of(positions: Vec<[f32; 3]>, indices: Vec<u32>, skin: SkinIr) -> MeshIr {
    MeshIr {
        node: 0,
        positions,
        normals: Vec::new(),
        uv1: Vec::new(),
        uv2: Vec::new(),
        indices,
        texture: None,
        lightmap: None,
        transparency_hint: 0,
        skinned: true,
        shadow: true,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: Some(skin),
        dangly: None,
        referenced: false,
    }
}
