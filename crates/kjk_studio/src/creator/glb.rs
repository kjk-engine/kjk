//! Writes a finished character as one `.glb` file for other programs: body,
//! head and hair on one skeleton, with their pictures inside the file.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use asset_odyssey::model::{Matrix, ModelIr};
use bevy::math::{Mat4, Quat, Vec3};
use odyssey_mdl::coord::{
    kotor_to_gltf_transform, kotor_to_gltf_uv, kotor_to_gltf_vec3, kotor_xyzw_to_gltf_xyzw,
};
use serde_json::{Value, json};

use super::look::{Rgba, halved, texels};
use super::shape::whole_name;

/// The most texels along a side of a colour picture, and of the others.
const MOST: [usize; 2] = [4096, 2048];

const FLOAT: u32 = 5126;
const SHORT: u32 = 5123;
const INT: u32 = 5125;

/// The numbers and the lists of the file while it is put together.
#[derive(Default)]
struct Parts {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    nodes: Vec<Value>,
    meshes: Vec<Value>,
    materials: Vec<Value>,
    textures: Vec<Value>,
    images: Vec<Value>,
}

impl Parts {
    /// Stores bytes and returns the number of their view.
    fn view(&mut self, bytes: &[u8]) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        self.views.push(json!({
            "buffer": 0,
            "byteOffset": self.bin.len(),
            "byteLength": bytes.len(),
        }));
        self.bin.extend_from_slice(bytes);
        self.views.len() - 1
    }

    fn list(&mut self, bytes: &[u8], component: u32, kind: &str, count: usize) -> usize {
        let view = self.view(bytes);
        self.accessors.push(json!({
            "bufferView": view,
            "componentType": component,
            "type": kind,
            "count": count,
        }));
        self.accessors.len() - 1
    }

    fn floats<const N: usize>(&mut self, rows: &[[f32; N]], kind: &str) -> usize {
        let bytes: Vec<u8> = (rows.iter().flatten())
            .flat_map(|x| x.to_le_bytes())
            .collect();
        self.list(&bytes, FLOAT, kind, rows.len())
    }

    /// Stores a picture as PNG and returns the number of its texture.
    fn picture(&mut self, name: &str, png: &[u8]) -> usize {
        let view = self.view(png);
        self.images
            .push(json!({"name": name, "mimeType": "image/png", "bufferView": view}));
        self.textures
            .push(json!({"source": self.images.len() - 1, "sampler": 0}));
        self.textures.len() - 1
    }

    fn finish(self, id: &str, skins: &Value, scene: &[usize]) -> Result<Vec<u8>, String> {
        let mut bin = self.bin;
        bin.resize(bin.len().next_multiple_of(4), 0);
        let text = json!({
            "asset": {"version": "2.0", "generator": "kjk-studio"},
            "scene": 0,
            "scenes": [{"name": id, "nodes": scene}],
            "nodes": self.nodes,
            "meshes": self.meshes,
            "skins": skins,
            "materials": self.materials,
            "textures": self.textures,
            "images": self.images,
            "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}],
            "accessors": self.accessors,
            "bufferViews": self.views,
            "buffers": [{"byteLength": bin.len()}],
        });
        let mut text = serde_json::to_vec(&text).map_err(|e| e.to_string())?;
        text.resize(text.len().next_multiple_of(4), b' ');
        let total = 12 + 8 + text.len() + 8 + bin.len();
        let size = |n: usize| {
            u32::try_from(n).map_err(|_| "The .glb file would be larger than 4 GB.".to_string())
        };
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&size(total)?.to_le_bytes());
        out.extend_from_slice(&size(text.len())?.to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&text);
        out.extend_from_slice(&size(bin.len())?.to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
        Ok(out)
    }
}

fn mat4(m: &Matrix) -> Mat4 {
    kjk_game::scene::to_mat4(m)
}

/// The bones of the file while they are collected.
struct Skeleton {
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    /// Where each bone is at rest, in the space of the body.
    worlds: Vec<Mat4>,
    /// The bones that move points, with their bind matrices.
    joints: Vec<(usize, Mat4)>,
    slots: HashMap<usize, usize>,
}

impl Skeleton {
    fn add(&mut self, name: &str, parent: Option<usize>, world: Mat4) -> usize {
        let taken = |name: &str| self.names.iter().any(|n| n.eq_ignore_ascii_case(name));
        let mut own = name.to_string();
        while taken(&own) {
            own.push_str("_head");
        }
        self.names.push(own);
        self.parents.push(parent);
        self.worlds.push(world);
        self.names.len() - 1
    }

    /// The number of a bone among the joints.
    fn slot(&mut self, bone: usize, bind: Mat4) -> usize {
        *self.slots.entry(bone).or_insert_with(|| {
            self.joints.push((bone, bind));
            self.joints.len() - 1
        })
    }

    /// The body's bones. The answer gives each node's bone.
    fn body(&mut self, ir: &ModelIr) -> Vec<Option<usize>> {
        let meshes: Vec<usize> = ir.meshes.iter().map(|mesh| mesh.node).collect();
        let mut out: Vec<Option<usize>> = Vec::with_capacity(ir.nodes.len());
        for (at, node) in ir.nodes.iter().enumerate() {
            let parent = node.parent.and_then(|parent| out[parent]);
            let bone =
                (!meshes.contains(&at)).then(|| self.add(&node.name, parent, mat4(&node.world)));
            out.push(bone);
        }
        out
    }

    /// The head's bones, which hang on the bone `hook` of the body. A bone
    /// that the body also has at the same place is not added again.
    fn head(&mut self, ir: &ModelIr, hook: usize) -> Vec<Option<usize>> {
        let mut needed = vec![false; ir.nodes.len()];
        let joints = ir.meshes.iter().filter_map(|mesh| mesh.skin.as_ref());
        for &joint in joints.flat_map(|skin| &skin.joints) {
            let mut at = Some(joint);
            while let Some(node) = at.filter(|node| !needed[*node]) {
                needed[node] = true;
                at = ir.nodes[node].parent;
            }
        }
        let place = self.worlds[hook];
        let mut out: Vec<Option<usize>> = Vec::with_capacity(ir.nodes.len());
        for (at, node) in ir.nodes.iter().enumerate() {
            let parent = node.parent.and_then(|parent| out[parent]).unwrap_or(hook);
            if !needed[at] {
                out.push(None);
                continue;
            }
            let world = place * mat4(&node.world);
            let same = |bone: usize| (self.worlds[bone]).abs_diff_eq(world, 1e-3);
            let shared = (0..self.names.len()).find(|&bone| {
                self.parents[bone] == Some(parent)
                    && self.names[bone].eq_ignore_ascii_case(&node.name)
                    && same(bone)
            });
            // The head repeats the upper bones of the body, all at its hook.
            let copy = same(parent)
                && self
                    .names
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(&node.name));
            let bone = match shared {
                Some(bone) => bone,
                None if node.parent.is_none() || copy => parent,
                None => self.add(&node.name, Some(parent), world),
            };
            out.push(Some(bone));
        }
        out
    }
}

/// One mesh of the file: the pieces that the packer cut it into, joined.
#[derive(Default)]
struct Whole {
    name: String,
    texture: String,
    /// The colour of a garment, as a screen shows it.
    tint: Option<[f32; 3]>,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

/// Joins the pieces of a model's meshes. `place` puts the model into the
/// space of the body.
fn collect(
    ir: &ModelIr,
    place: Mat4,
    bones: &[Option<usize>],
    skeleton: &mut Skeleton,
    out: &mut Vec<Whole>,
) {
    let first = out.len();
    for mesh in &ir.meshes {
        let (Some(skin), Some(texture)) = (&mesh.skin, &mesh.texture) else {
            continue;
        };
        let node = &ir.nodes[mesh.node];
        let name = whole_name(&node.name);
        let place = place * mat4(&node.world);
        let back = place.inverse();
        let slots: Vec<u16> = (skin.joints.iter().zip(&skin.inverse_binds))
            .map(|(&joint, bind)| {
                let bone = bones.get(joint).copied().flatten().unwrap_or(0);
                skeleton.slot(bone, mat4(bind) * back) as u16
            })
            .collect();
        let at = (first..out.len()).find(|&at| out[at].name == name && out[at].texture == *texture);
        let at = at.unwrap_or_else(|| {
            out.push(Whole {
                name: name.into(),
                texture: texture.clone(),
                tint: kjk_game::surface::garment_tint(&node.name, mesh.diffuse)
                    .filter(|tint| *tint != [1.0; 3]),
                ..Whole::default()
            });
            out.len() - 1
        });
        let whole = &mut out[at];
        let start = whole.positions.len() as u32;
        let way = |n: &[f32; 3]| {
            let n = place.transform_vector3(Vec3::from_array(*n));
            kotor_to_gltf_vec3(n.normalize_or(Vec3::Z).to_array())
        };
        let spot = |p: &[f32; 3]| {
            kotor_to_gltf_vec3(place.transform_point3(Vec3::from_array(*p)).to_array())
        };
        whole.positions.extend(mesh.positions.iter().map(spot));
        whole.normals.extend(mesh.normals.iter().map(way));
        whole
            .uv
            .extend(mesh.uv1.iter().copied().map(kotor_to_gltf_uv));
        whole.joints.extend(
            (skin.vertex_joints.iter()).map(|joints| {
                joints.map(|slot| slots.get(usize::from(slot)).copied().unwrap_or(0))
            }),
        );
        whole.weights.extend(&skin.vertex_weights);
        whole.indices.extend(mesh.indices.iter().map(|i| i + start));
    }
}

/// What a texture shows, from the end of its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Skin,
    Eye,
    Hair,
    /// The film of tears and the shadow under the lid. Its picture holds no
    /// colour.
    Wet,
    Plain,
}

/// The pictures of one material, ready to be stored.
struct Painted {
    texture: String,
    kind: Kind,
    clear: bool,
    color: Vec<u8>,
    normal: Option<Vec<u8>>,
    rm: Option<Vec<u8>>,
}

fn small(mut picture: Rgba, most: usize) -> Rgba {
    while picture.width.max(picture.height) > most {
        let size = (picture.width, picture.height);
        picture.data = halved(&picture.data, size, false);
        (picture.width, picture.height) = ((size.0 / 2).max(1), (size.1 / 2).max(1));
    }
    picture
}

fn png(picture: &Rgba, clear: bool) -> Result<Vec<u8>, String> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder};
    let mut out = Vec::new();
    let encoder = PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Sub);
    let (w, h) = (picture.width as u32, picture.height as u32);
    let done = if clear {
        encoder.write_image(&picture.data, w, h, ExtendedColorType::Rgba8)
    } else {
        let rgb: Vec<u8> = (picture.data.as_chunks::<4>().0.iter())
            .flat_map(|t| [t[0], t[1], t[2]])
            .collect();
        encoder.write_image(&rgb, w, h, ExtendedColorType::Rgb8)
    };
    done.map_err(|e| format!("A picture for the .glb file could not be packed. {e}"))?;
    Ok(out)
}

const LIGHT: [f32; 3] = [0.299, 0.587, 0.114];

fn bright(texel: [u8; 4]) -> f32 {
    LIGHT[0] * f32::from(texel[0]) + LIGHT[1] * f32::from(texel[1]) + LIGHT[2] * f32::from(texel[2])
}

/// Puts the colours of the material keys into the picture, because other
/// programs do not know the keys. The formulas are the ones of the shaders.
fn tint(picture: &mut Rgba, kind: Kind, key: &dyn Fn(&str) -> Option<[f32; 3]>, iris: f32) {
    let (tints, paints) = match kind {
        Kind::Skin => ("skin_tone", ""),
        Kind::Eye => ("eye_tint", "eye_color"),
        Kind::Hair => ("hair_tint", "hair_color"),
        Kind::Wet => {
            for texel in picture.data.as_chunks_mut::<4>().0 {
                *texel = [0, 0, 0, texel[3]];
            }
            return;
        }
        Kind::Plain => return,
    };
    let tint = key(tints).unwrap_or([1.0; 3]);
    let paint = key(paints).filter(|c| c[0] >= 0.0);
    let white = key("sclera_tint").unwrap_or([1.0; 3]);
    let width = picture.width;
    // How far a texel is from the middle of the picture.
    let far = |i: usize| {
        let (x, y) = ((i % width) as f32 + 0.5, (i / width) as f32 + 0.5);
        (x / width as f32 - 0.5).hypot(y / width as f32 - 0.5)
    };
    let inside = |i: usize| kind != Kind::Eye || far(i) < iris;
    let mean = {
        let (mut sum, mut share) = (0.0f64, 0.0f64);
        for (i, texel) in picture.data.as_chunks::<4>().0.iter().enumerate() {
            let ring = kind != Kind::Eye || (iris * 0.42..iris * 0.92).contains(&far(i));
            if paint.is_some() && ring {
                let alpha = f64::from(texel[3]);
                sum += f64::from(bright(*texel)) * alpha;
                share += alpha;
            }
        }
        (if share > 0.0 { sum / share } else { 90.0 }).max(5.0) as f32
    };
    super::skin::bands(&mut picture.data, width * 4, |from, rows| {
        for (at, texel) in rows.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let out: [f32; 3] = if !inside(from * width + at) {
                [0, 1, 2].map(|c| f32::from(texel[c]) * white[c])
            } else if let Some(paint) = paint {
                let light = bright(*texel) / mean * 255.0;
                [0, 1, 2].map(|c| paint[c] * tint[c] * light)
            } else {
                [0, 1, 2].map(|c| f32::from(texel[c]) * tint[c])
            };
            for (c, x) in out.into_iter().enumerate() {
                texel[c] = (x + 0.5).clamp(0.0, 255.0) as u8;
            }
        }
    });
}

/// Makes the pictures of a material from the packed textures in `folder`.
fn paint(folder: &Path, texture: &str, kind: Kind, metal: bool) -> Result<Painted, String> {
    let read = |ending: &str| {
        let path = folder.join(format!("{texture}{ending}.tpc"));
        std::fs::read(path)
            .ok()
            .map(|bytes| texels(&bytes))
            .transpose()
    };
    let (mut color, own) = read("")?.ok_or_else(|| format!("{texture}.tpc was not found."))?;
    let normal = read("_n")?;
    let rm = read("_rm")?;
    let tuning = rm.as_ref().map_or(&[][..], |(_, tuning)| tuning.as_slice());
    let find = |name: &str| {
        (tuning.iter().rev().chain(own.iter().rev()))
            .find(|(key, _)| key == name)
            .map(|(_, x)| *x)
    };
    let key = |name: &str| {
        Some([
            find(&format!("{name}.r"))?,
            find(&format!("{name}.g"))?,
            find(&format!("{name}.b"))?,
        ])
    };
    let clear = matches!(kind, Kind::Hair | Kind::Wet);
    color = small(color, MOST[0]);
    tint(&mut color, kind, &key, find("eye_iris_r").unwrap_or(0.14));
    let normal = normal.map(|(picture, _)| {
        let mut picture = small(picture, MOST[1]);
        for texel in picture.data.as_chunks_mut::<4>().0 {
            texel[1] = 255 - texel[1];
        }
        png(&picture, false)
    });
    // The brows' map holds the way of the hairs, not normals.
    let flow = find("hair_flow").is_some_and(|x| x > 0.5);
    let rm = rm.map(|(picture, _)| {
        let mut picture = small(picture, MOST[1]);
        for texel in picture.data.as_chunks_mut::<4>().0 {
            let [rough, green, cavity, _] = *texel;
            *texel = [cavity, rough, if metal { green } else { 0 }, 255];
        }
        png(&picture, false)
    });
    Ok(Painted {
        texture: texture.into(),
        kind,
        clear,
        color: png(&color, clear)?,
        normal: normal.filter(|_| !flow).transpose()?,
        rm: rm.transpose()?,
    })
}

/// The `.glb` file of a character. `folder` holds its finished textures,
/// `skin` is the name of the body's skin texture, and `start` is the start of
/// the names of the head's textures.
pub(super) fn write(
    id: &str,
    body: &ModelIr,
    head: &ModelIr,
    folder: &Path,
    skin: &str,
    start: &str,
) -> Result<Vec<u8>, String> {
    let mut skeleton = Skeleton {
        names: Vec::new(),
        parents: Vec::new(),
        worlds: Vec::new(),
        joints: Vec::new(),
        slots: HashMap::new(),
    };
    let mut wholes = Vec::new();
    let bones = skeleton.body(body);
    collect(body, Mat4::IDENTITY, &bones, &mut skeleton, &mut wholes);
    let hook = (body.nodes.iter())
        .position(|node| node.name.eq_ignore_ascii_case("headhook"))
        .and_then(|node| bones[node])
        .ok_or("The body has no bone headhook.")?;
    let bones = skeleton.head(head, hook);
    let place = skeleton.worlds[hook];
    collect(head, place, &bones, &mut skeleton, &mut wholes);

    let kind = |texture: &str| {
        if texture == skin {
            return Kind::Skin;
        }
        match texture.strip_prefix(start).unwrap_or("") {
            "_face" => Kind::Skin,
            "_eye" => Kind::Eye,
            "_brow" | "_lash" | "_hr" | "_hrl" | "_br" | "_brl" => Kind::Hair,
            "_wet" => Kind::Wet,
            _ => Kind::Plain,
        }
    };
    let mut names: Vec<&str> = wholes.iter().map(|w| w.texture.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let painted = side_by_side(3, names, |texture| {
        paint(folder, texture, kind(texture), texture.ends_with("_hrg"))
    })?;

    let mut parts = Parts::default();
    let mut materials: BTreeMap<String, usize> = BTreeMap::new();
    for painted in painted {
        let name = &painted.texture;
        let color = parts.picture(name, &painted.color);
        let mut surface = json!({"baseColorTexture": {"index": color}, "metallicFactor": 0.0});
        if painted.kind == Kind::Wet {
            surface["roughnessFactor"] = json!(0.05);
        }
        let mut material = json!({"name": name});
        if let Some(rm) = &painted.rm {
            let rm = parts.picture(&format!("{name}_orm"), rm);
            surface["metallicRoughnessTexture"] = json!({"index": rm});
            surface["metallicFactor"] = json!(1.0);
            material["occlusionTexture"] = json!({"index": rm});
        }
        if let Some(normal) = &painted.normal {
            let normal = parts.picture(&format!("{name}_n"), normal);
            material["normalTexture"] = json!({"index": normal});
        }
        material["pbrMetallicRoughness"] = surface;
        if painted.clear {
            // The locks of the hair hide each other, so they are cut out. The
            // thin hairs and the tears are blended.
            let cut = name.ends_with("_hr") || name.ends_with("_br");
            material["alphaMode"] = json!(if cut { "MASK" } else { "BLEND" });
            if cut {
                material["alphaCutoff"] = json!(0.35);
            }
            material["doubleSided"] = json!(painted.kind == Kind::Hair);
        }
        parts.materials.push(material);
        materials.insert(painted.texture, parts.materials.len() - 1);
    }

    let bone_count = skeleton.names.len();
    for bone in 0..bone_count {
        let parent = skeleton.parents[bone];
        let world = skeleton.worlds[bone];
        let local = parent.map_or(world, |parent| skeleton.worlds[parent].inverse() * world);
        let (_, turn, place) = local.to_scale_rotation_translation();
        let turn: Quat = turn.normalize();
        let children: Vec<usize> = (0..bone_count)
            .filter(|&child| skeleton.parents[child] == Some(bone))
            .collect();
        let mut node = json!({
            "name": skeleton.names[bone],
            "translation": kotor_to_gltf_vec3(place.to_array()),
            "rotation": kotor_xyzw_to_gltf_xyzw(turn.to_array()),
        });
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        parts.nodes.push(node);
    }
    let mut scene: Vec<usize> = (0..bone_count)
        .filter(|&bone| skeleton.parents[bone].is_none())
        .collect();
    for whole in &wholes {
        let bounds = |pick: fn(f32, f32) -> f32, start: f32| {
            (whole.positions.iter()).fold([start; 3], |b, p| {
                [pick(b[0], p[0]), pick(b[1], p[1]), pick(b[2], p[2])]
            })
        };
        let position = parts.floats(&whole.positions, "VEC3");
        parts.accessors[position]["min"] = json!(bounds(f32::min, f32::INFINITY));
        parts.accessors[position]["max"] = json!(bounds(f32::max, f32::NEG_INFINITY));
        let normal = parts.floats(&whole.normals, "VEC3");
        let uv = parts.floats(&whole.uv, "VEC2");
        let weights = parts.floats(&whole.weights, "VEC4");
        let joints: Vec<u8> = (whole.joints.iter().flatten())
            .flat_map(|x| x.to_le_bytes())
            .collect();
        let joints = parts.list(&joints, SHORT, "VEC4", whole.joints.len());
        let indices: Vec<u8> = whole.indices.iter().flat_map(|x| x.to_le_bytes()).collect();
        let indices = parts.list(&indices, INT, "SCALAR", whole.indices.len());
        let mut material = materials.get(&whole.texture).copied();
        if let (Some(at), Some([r, g, b])) = (material, whole.tint) {
            // glTF multiplies the picture by an amount of light.
            let light = [r, g, b].map(|x| x.powf(2.2).min(1.0));
            let mut dyed = parts.materials[at].clone();
            dyed["name"] = json!(format!("{} {}", whole.texture, whole.name));
            dyed["pbrMetallicRoughness"]["baseColorFactor"] =
                json!([light[0], light[1], light[2], 1.0]);
            parts.materials.push(dyed);
            material = Some(parts.materials.len() - 1);
        }
        parts.meshes.push(json!({
            "name": whole.name,
            "primitives": [{
                "attributes": {
                    "POSITION": position,
                    "NORMAL": normal,
                    "TEXCOORD_0": uv,
                    "JOINTS_0": joints,
                    "WEIGHTS_0": weights,
                },
                "indices": indices,
                "material": material,
            }],
        }));
        scene.push(parts.nodes.len());
        parts
            .nodes
            .push(json!({"name": whole.name, "mesh": parts.meshes.len() - 1, "skin": 0}));
    }
    let binds: Vec<[f32; 16]> = (skeleton.joints.iter())
        .map(|(_, bind)| {
            kotor_to_gltf_transform(bind.as_dmat4())
                .as_mat4()
                .to_cols_array()
        })
        .collect();
    let binds = parts.floats(&binds, "MAT4");
    let joints: Vec<usize> = skeleton.joints.iter().map(|(bone, _)| *bone).collect();
    let skins = json!([{"name": id, "joints": joints, "inverseBindMatrices": binds}]);
    // A character of the game looks along KOTOR's Y axis, which is -Z in glTF.
    // The front of a glTF model is +Z, so one node above everything turns the
    // character half a turn around the vertical axis.
    parts
        .nodes
        .push(json!({"name": id, "rotation": [0.0, 1.0, 0.0, 0.0], "children": scene}));
    let root = parts.nodes.len() - 1;
    parts.finish(id, &skins, &[root])
}

/// Does `work` for each item on up to `threads` threads. The answers keep the
/// order of the items. The first fault ends the work.
pub(super) fn side_by_side<T: Send, R: Send>(
    threads: usize,
    items: Vec<T>,
    work: impl Fn(T) -> Result<R, String> + Sync,
) -> Result<Vec<R>, String> {
    use std::sync::{Mutex, PoisonError};
    let count = items.len();
    let queue = Mutex::new(items.into_iter().enumerate());
    let done: Mutex<Vec<(usize, Result<R, String>)>> = Mutex::new(Vec::with_capacity(count));
    std::thread::scope(|scope| {
        for _ in 0..threads.min(count) {
            scope.spawn(|| {
                loop {
                    let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                    let Some((at, item)) = next else { return };
                    let answer = work(item);
                    let failed = answer.is_err();
                    let mut done = done.lock().unwrap_or_else(PoisonError::into_inner);
                    done.push((at, answer));
                    if failed {
                        return;
                    }
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_by_key(|(at, _)| *at);
    let answers = done
        .into_iter()
        .map(|(_, answer)| answer)
        .collect::<Result<Vec<R>, _>>()?;
    if answers.len() < count {
        return Err("A part of the work stopped before it was finished.".into());
    }
    Ok(answers)
}
