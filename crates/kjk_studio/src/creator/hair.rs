//! Hair styles and beards (`mpfb_hair/<style>.kjkhair`). A style was made on
//! one head.
//! It follows the skull, the ears and the face of any other head by the three
//! steps in `docs/HERO-CHARACTERS-PLAN.md`, which `tools/hero_human/hair_fit.py`
//! holds in Python.

use std::path::{Path, PathBuf};

use asset_odyssey::model::{MeshIr, ModelIr, NodeIr, SkinIr};
use bevy::tasks::{ComputeTaskPool, ParallelSlice, TaskPool};
use serde::Deserialize;

use super::bank::{Bank, BankSum};
use super::shape::{Bound, product, rigid_inverse};

const MAGIC: &[u8; 8] = b"KJKHAIR1";

/// The bones of the head that hair follows, in the order of the file's shares.
/// The file of a beard names its bones itself.
const BONES: [&str; 3] = ["necklwr_g", "neck_g", "head_g"];

/// What a style covers. A head wears one style of each kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StyleKind {
    #[default]
    Hair,
    Beard,
}

impl StyleKind {
    pub(crate) const ALL: [Self; 2] = [Self::Hair, Self::Beard];

    /// The part of a look that a style of this kind is.
    pub(crate) fn part(self) -> &'static str {
        match self {
            Self::Hair => "hair",
            Self::Beard => "beard",
        }
    }

    /// What the textures of a baked character have after the start of their
    /// names.
    pub(crate) fn texture(self) -> &'static str {
        match self {
            Self::Hair => "hr",
            Self::Beard => "br",
        }
    }

    /// The name of the mesh of a part.
    fn mesh(self, part: &str) -> String {
        match self {
            Self::Hair => format!("hd_{part}"),
            Self::Beard => format!("hd_beard{}", texture_end(part)),
        }
    }
}

/// How many points of the hair one thread moves at a time.
const CHUNK: usize = 2048;

/// Points on the head that every hair point far from the skin follows.
type Moves = [Vec<f32>; 3];

#[derive(Debug, Clone, Deserialize)]
struct ArrayAt {
    at: usize,
    #[serde(rename = "type")]
    kind: String,
    shape: Vec<usize>,
}

/// One range of a level's triangles, with one texture.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct HairPart {
    pub(crate) name: String,
    pub(crate) first: usize,
    pub(crate) triangles: usize,
    /// The bones that it follows, by their numbers in the style's list. An
    /// empty list stands for all of them.
    #[serde(default)]
    joints: Vec<u16>,
}

#[derive(Debug, Deserialize)]
struct LevelHead {
    parts: Vec<HairPart>,
    v: ArrayAt,
    n: ArrayAt,
    uv: ArrayAt,
    f: ArrayAt,
    /// The shares of the three bones that hair follows.
    #[serde(default)]
    bones: Option<ArrayAt>,
    /// Four bones and their shares for each point of a beard.
    #[serde(default)]
    joint: Option<ArrayAt>,
    #[serde(default)]
    weight: Option<ArrayAt>,
    controls: ArrayAt,
    control_rest: ArrayAt,
    share: ArrayAt,
    skin: ArrayAt,
    skin_rest: ArrayAt,
    tri: ArrayAt,
    bary: ArrayAt,
    near: ArrayAt,
}

#[derive(Debug, Deserialize)]
struct Head {
    id: String,
    label: String,
    #[serde(default)]
    gender: String,
    #[serde(default)]
    kind: StyleKind,
    #[serde(default)]
    bone_names: Vec<String>,
    texture: String,
    #[serde(default)]
    keys: serde_json::Map<String, serde_json::Value>,
    levels: Vec<serde_json::Value>,
}

/// What the panel shows of a style. The file's numbers are not read for it.
#[derive(Debug, Clone)]
pub(crate) struct StyleInfo {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) gender: String,
    pub(crate) kind: StyleKind,
    pub(crate) path: PathBuf,
}

/// The full mesh of a hair style and the numbers that fit it to a head.
#[derive(Debug, Clone)]
pub(crate) struct Style {
    pub(crate) id: String,
    pub(crate) kind: StyleKind,
    /// The name of its pictures.
    pub(crate) texture: String,
    /// Its own material keys.
    pub(crate) keys: serde_json::Map<String, serde_json::Value>,
    pub(crate) parts: Vec<HairPart>,
    pub(crate) v: Vec<[f32; 3]>,
    pub(crate) n: Vec<[f32; 3]>,
    pub(crate) uv: Vec<[f32; 2]>,
    pub(crate) f: Vec<u32>,
    /// The names of the bones that it follows.
    bone_names: Vec<String>,
    joint: Vec<[u16; 4]>,
    weight: Vec<[f32; 4]>,
    controls: Vec<u32>,
    control_rest: Vec<[f32; 3]>,
    share: Vec<f32>,
    skin: Vec<u32>,
    skin_rest: Vec<[f32; 3]>,
    tri: Vec<[u32; 3]>,
    bary: Vec<[f32; 3]>,
    near: Vec<f32>,
}

/// Splits a hair file into its text block and its arrays.
fn open(bytes: &[u8]) -> Result<(Head, &[u8]), String> {
    let short = || "the hair file is cut short".to_string();
    if bytes.get(..8) != Some(MAGIC.as_slice()) {
        return Err("this is not a hair file".into());
    }
    let len = bytes.get(8..12).ok_or_else(short)?;
    let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
    let text = bytes.get(12..12 + len).ok_or_else(short)?;
    let head = serde_json::from_slice(text).map_err(|e| format!("hair file: {e}"))?;
    Ok((head, &bytes[12 + len..]))
}

/// The styles in the folder `mpfb_hair` of a mod, by name.
pub(crate) fn styles(mod_dir: &Path) -> Vec<StyleInfo> {
    let Ok(files) = std::fs::read_dir(mod_dir.join("mpfb_hair")) else {
        return Vec::new();
    };
    let mut styles: Vec<StyleInfo> = files
        .flatten()
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|e| e == "kjkhair"))
        .filter_map(|path| {
            let head = read_head(&path)?;
            Some(StyleInfo {
                id: head.id,
                label: head.label,
                gender: head.gender,
                kind: head.kind,
                path,
            })
        })
        .collect();
    styles.sort_by(|a, b| a.id.cmp(&b.id));
    styles
}

fn read_head(path: &Path) -> Option<Head> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut start = [0u8; 12];
    file.read_exact(&mut start).ok()?;
    let len = u32::from_le_bytes([start[8], start[9], start[10], start[11]]);
    if &start[..8] != MAGIC {
        return None;
    }
    let mut text = Vec::new();
    file.take(u64::from(len)).read_to_end(&mut text).ok()?;
    serde_json::from_slice(&text).ok()
}

/// The numbers of an array as `f32`, whatever type the file stores.
fn floats(data: &[u8], a: &ArrayAt) -> Result<Vec<f32>, String> {
    let count: usize = a.shape.iter().product();
    let size = match a.kind.as_str() {
        "f4" | "u4" => 4,
        "f2" | "u2" => 2,
        other => {
            return Err(format!(
                "the hair file has numbers of the unknown type {other}"
            ));
        }
    };
    let bytes = data
        .get(a.at..a.at + count * size)
        .ok_or("the hair file is cut short")?;
    Ok(match a.kind.as_str() {
        "f4" => (bytes.as_chunks::<4>().0.iter())
            .map(|b| f32::from_le_bytes(*b))
            .collect(),
        "u4" => (bytes.as_chunks::<4>().0.iter())
            .map(|b| u32::from_le_bytes(*b) as f32)
            .collect(),
        "f2" => (bytes.as_chunks::<2>().0.iter())
            .map(|b| half(u16::from_le_bytes(*b)))
            .collect(),
        _ => (bytes.as_chunks::<2>().0.iter())
            .map(|b| f32::from(u16::from_le_bytes(*b)))
            .collect(),
    })
}

/// A 16 bit float as `f32`.
fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let (exponent, fraction) = (i32::from(bits >> 10 & 0x1f), f32::from(bits & 0x3ff));
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        31 if fraction == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + fraction / 1024.0) * 2f32.powi(exponent - 15),
    }
}

fn whole(data: &[u8], a: &ArrayAt) -> Result<Vec<u32>, String> {
    Ok(floats(data, a)?.into_iter().map(|x| x as u32).collect())
}

fn rows<const N: usize>(data: &[u8], a: &ArrayAt) -> Result<Vec<[f32; N]>, String> {
    Ok(floats(data, a)?.as_chunks::<N>().0.to_vec())
}

impl Style {
    #[cfg(feature = "probes")]
    pub(crate) fn read(path: &Path) -> Result<Self, String> {
        Self::read_level(path, 0)
    }

    /// Reads one level of detail of a style. A file with fewer levels gives
    /// its smallest one.
    pub(crate) fn read_level(path: &Path, level: usize) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_bytes(&bytes, level).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub(crate) fn from_bytes(bytes: &[u8], level: usize) -> Result<Self, String> {
        let (mut head, data) = open(bytes)?;
        head.levels.truncate(level + 1);
        let first = head.levels.pop().ok_or("the hair file has no mesh")?;
        let level: LevelHead =
            serde_json::from_value(first).map_err(|e| format!("hair file: {e}"))?;
        let threes = |a| -> Result<Vec<[u32; 3]>, String> {
            Ok(whole(data, a)?.as_chunks::<3>().0.to_vec())
        };
        let (bone_names, joint, weight) = match (&level.bones, &level.joint, &level.weight) {
            (_, Some(joint), Some(weight)) => {
                let joint = whole(data, joint)?;
                let joint: Vec<u16> = joint.into_iter().map(|bone| bone as u16).collect();
                let joint = joint.as_chunks::<4>().0.to_vec();
                (head.bone_names, joint, rows(data, weight)?)
            }
            (Some(shares), ..) => {
                let shares: Vec<[f32; 3]> = rows(data, shares)?;
                (
                    BONES.map(String::from).to_vec(),
                    vec![[0, 1, 2, 0]; shares.len()],
                    shares.into_iter().map(|[a, b, c]| [a, b, c, 0.0]).collect(),
                )
            }
            _ => return Err("the hair file does not say which bones the hair follows".into()),
        };
        let style = Self {
            id: head.id,
            kind: head.kind,
            texture: head.texture,
            keys: head.keys,
            v: rows(data, &level.v)?,
            n: rows(data, &level.n)?,
            uv: rows(data, &level.uv)?,
            f: whole(data, &level.f)?,
            bone_names,
            joint,
            weight,
            controls: whole(data, &level.controls)?,
            control_rest: rows(data, &level.control_rest)?,
            share: floats(data, &level.share)?,
            skin: whole(data, &level.skin)?,
            skin_rest: rows(data, &level.skin_rest)?,
            tri: threes(&level.tri)?,
            bary: rows(data, &level.bary)?,
            near: floats(data, &level.near)?,
            parts: level.parts,
        };
        let n = style.v.len();
        let fits = [
            style.n.len(),
            style.uv.len(),
            style.joint.len(),
            style.weight.len(),
            style.tri.len(),
            style.bary.len(),
            style.near.len(),
        ]
        .iter()
        .all(|len| *len == n)
            && style.control_rest.len() == style.controls.len()
            && style.skin_rest.len() == style.skin.len()
            && style.share.len() == n * style.controls.len()
            && style.f.iter().all(|i| (*i as usize) < n)
            && (style.tri.iter().flatten()).all(|i| (*i as usize) < style.skin.len())
            && (style.parts.iter()).all(|p| (p.first + p.triangles) * 3 <= style.f.len())
            && (style.joint.iter().flatten())
                .chain(style.parts.iter().flat_map(|p| &p.joints))
                .all(|bone| usize::from(*bone) < style.bone_names.len());
        if !fits {
            return Err("the lists in the hair file do not fit together".into());
        }
        Ok(style)
    }

    /// The points of the hair, in metres on the body, on a head whose points
    /// `place` gives by their numbers in the head model.
    pub(crate) fn moved(&self, place: impl Fn(u32) -> Option<[f32; 3]>) -> Vec<[f32; 3]> {
        let moves = |ids: &[u32], rest: &[[f32; 3]]| -> Vec<[f32; 3]> {
            ids.iter()
                .zip(rest)
                .map(|(id, rest)| {
                    place(*id).map_or([0.0; 3], |now| {
                        [now[0] - rest[0], now[1] - rest[1], now[2] - rest[2]]
                    })
                })
                .collect()
        };
        let skin = moves(&self.skin, &self.skin_rest);
        let far: Moves = {
            let d = moves(&self.controls, &self.control_rest);
            [0, 1, 2].map(|axis| d.iter().map(|d| d[axis]).collect())
        };
        let count = self.controls.len();
        let one = |i: usize, v: &[f32; 3]| {
            let share = &self.share[i * count..][..count];
            let (tri, bary, near) = (&self.tri[i], &self.bary[i], self.near[i]);
            [0, 1, 2].map(|axis| {
                let far = dot(share, &far[axis]);
                let close = (tri.iter().zip(bary))
                    .map(|(&at, w)| skin[at as usize][axis] * w)
                    .sum::<f32>();
                v[axis] + far + near * (close - far)
            })
        };
        // A style has up to 32,000 points and 160 control points. One thread
        // would take a third of a frame for them.
        let pool = ComputeTaskPool::get_or_init(TaskPool::default);
        self.v
            .par_chunk_map(pool, CHUNK, |chunk, points| {
                (points.iter().enumerate())
                    .map(|(k, v)| one(chunk * CHUNK + k, v))
                    .collect::<Vec<_>>()
            })
            .concat()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.v.len() * 100 + self.share.len() * 4 + self.f.len() * 4 + self.skin.len() * 16
    }
}

/// The sum of the products of two lists. Eight sums run side by side, which
/// lets the compiler use the processor's wide instructions.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0.0f32; 8];
    let (a8, a_rest) = a.as_chunks::<8>();
    let (b8, b_rest) = b.as_chunks::<8>();
    for (a, b) in a8.iter().zip(b8) {
        for lane in 0..8 {
            sums[lane] += a[lane] * b[lane];
        }
    }
    sums.iter().sum::<f32>() + a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum::<f32>()
}

/// A place in metres on the body, from a place in the head model.
pub(crate) fn on_body(p: [f32; 3], hook: [f32; 3]) -> [f32; 3] {
    [hook[0] - p[0], p[2] + hook[1], p[1] + hook[2]]
}

/// A place in the head model, from a place in metres on the body.
pub(crate) fn in_head(p: [f32; 3], hook: [f32; 3]) -> [f32; 3] {
    [hook[0] - p[0], p[2] - hook[2], p[1] - hook[1]]
}

/// The hair's points in the head model, on the head as the sliders have it.
pub(crate) fn fitted(style: &Style, bank: &Bank, sum: &BankSum, head: &Bound) -> Vec<[f32; 3]> {
    let hook = bank.hook.unwrap_or([0.0; 3]);
    let place = |id: u32| {
        let &(mesh, vertex) = bank.skin_points.get(&id)?;
        let rest = head.point(usize::from(mesh), vertex as usize)?;
        let d = sum.point(bank, id)?;
        Some(on_body(
            [rest[0] + d[0], rest[1] + d[1], rest[2] + d[2]],
            hook,
        ))
    };
    style
        .moved(place)
        .into_iter()
        .map(|p| in_head(p, hook))
        .collect()
}

/// The hair's meshes inside the head model. The numbers say which points of
/// the style each mesh holds.
#[derive(Debug, Clone, Default)]
pub(crate) struct Worn {
    pub(crate) meshes: Vec<(usize, Vec<u32>)>,
}

/// The ending of the texture of each part of a style.
pub(crate) fn texture_end(part: &str) -> &'static str {
    match part {
        "loose" => "l",
        "gold" => "g",
        _ => "",
    }
}

/// Adds a style to the head model `ir`, skinned to the bones that it follows.
/// `texture` is the name of the pictures.
pub(crate) fn wear(ir: &mut ModelIr, style: &Style, points: &[[f32; 3]], texture: &str) -> Worn {
    let Some(like) = ir.meshes.iter().position(|m| m.skin.is_some()) else {
        return Worn::default();
    };
    let found: Vec<usize> = (style.bone_names.iter())
        .filter_map(|bone| (ir.nodes.iter()).position(|node| node.name.eq_ignore_ascii_case(bone)))
        .collect();
    if found.len() != style.bone_names.len() {
        return Worn::default();
    }
    let host = ir.nodes[ir.meshes[like].node].clone();
    let mut worn = Worn::default();
    for (number, part) in style.parts.iter().enumerate() {
        let every: Vec<u16> = (0..found.len() as u16).collect();
        let own = if part.joints.is_empty() {
            &every
        } else {
            &part.joints
        };
        let joints: Vec<usize> = own.iter().map(|bone| found[usize::from(*bone)]).collect();
        let slot = |bone: u16| own.iter().position(|own| *own == bone).unwrap_or(0) as u16;
        let faces = &style.f[part.first * 3..(part.first + part.triangles) * 3];
        let mut ids: Vec<u32> = faces.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let indices = faces
            .iter()
            .map(|i| ids.binary_search(i).unwrap_or(0) as u32)
            .collect();
        let take = |i: &u32| *i as usize;
        let node = ir.nodes.len();
        // A part that needs many bones comes in pieces, which are named like
        // the pieces of a packed mesh.
        let name = style.kind.mesh(&part.name);
        let same = |other: &&HairPart| other.name == part.name;
        ir.nodes.push(NodeIr {
            name: if style.parts.iter().filter(same).count() > 1 {
                let piece = style.parts[..=number].iter().filter(same).count();
                format!("{name}_p{piece}")
            } else {
                name
            },
            ..host.clone()
        });
        // The skin moves its points from the model's space at rest into the
        // space of each bone.
        let binds: Vec<_> = joints
            .iter()
            .map(|&bone| product(&rigid_inverse(&ir.nodes[bone].world), &host.world))
            .collect();
        let loose = part.name == "loose";
        let mesh = MeshIr {
            node,
            positions: ids.iter().map(|i| points[take(i)]).collect(),
            normals: (ids.iter())
                .map(|i| {
                    let [x, y, z] = style.n[take(i)];
                    [-x, z, y]
                })
                .collect(),
            uv1: (ids.iter())
                .map(|i| {
                    let [u, v] = style.uv[take(i)];
                    [u, 1.0 - v]
                })
                .collect(),
            uv2: Vec::new(),
            indices,
            texture: Some(format!("{texture}{}", texture_end(&part.name))),
            lightmap: None,
            transparency_hint: if loose { 3 } else { 0 },
            skinned: true,
            shadow: !loose,
            skin: Some(SkinIr {
                joints,
                rest_inverse_binds: binds.clone(),
                inverse_binds: binds,
                vertex_joints: (ids.iter())
                    .map(|i| style.joint[take(i)].map(slot))
                    .collect(),
                vertex_weights: ids.iter().map(|i| style.weight[take(i)]).collect(),
            }),
            dangly: None,
            ..ir.meshes[like].clone()
        };
        worn.meshes.push((ir.meshes.len(), ids));
        ir.meshes.push(mesh);
    }
    worn
}

impl Worn {
    /// Ties the hair to its bones where they are now. The model's nodes must
    /// have their new places.
    pub(crate) fn bind(&self, ir: &mut ModelIr) {
        for (mesh, _) in &self.meshes {
            let host = ir.nodes[ir.meshes[*mesh].node].world;
            let Some(skin) = &mut ir.meshes[*mesh].skin else {
                continue;
            };
            for (bind, &bone) in skin.inverse_binds.iter_mut().zip(&skin.joints) {
                *bind = product(&rigid_inverse(&ir.nodes[bone].world), &host);
            }
        }
    }

    /// Puts the hair's points at new places in the head model.
    pub(crate) fn place(&self, points: &[[f32; 3]], ir: &mut ModelIr) {
        for (mesh, ids) in &self.meshes {
            for (p, id) in ir.meshes[*mesh].positions.iter_mut().zip(ids) {
                *p = points[*id as usize];
            }
        }
    }
}
