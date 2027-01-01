//! Clothes, hats and equipment for the hero characters. `docs/CLOTHES.md`
//! describes the files, and `tools/hero_human/fitting/wardrobe.py` writes
//! them.
//!
//! This module reads the files and does the arithmetic: which triangles are
//! hidden, where a hat sits, and where a slot for equipment is. It knows
//! nothing about windows and entities, so Studio and the game can both use
//! it.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use glam::{Mat3, Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::cloth::{Guide, GuideHead, guides};
use crate::helper_joints::JointHead;

const MAGIC: &[u8; 8] = b"KJKGEAR1";

/// The version of the files that this module reads.
const VERSION: u32 = 1;

/// How many detail levels a model has.
pub const LEVELS: usize = 3;

/// What the names of the meshes of clothes start with.
pub const GARMENT: &str = "of_";

/// The number in a map for a triangle that is not in our surface. It is never
/// hidden.
const NOWHERE: u32 = u32::MAX;

/// Where an array lies in the file, counted from the end of the text block.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ArrayAt {
    at: usize,
    #[serde(rename = "type")]
    kind: String,
    pub(crate) shape: Vec<usize>,
}

impl ArrayAt {
    /// The bytes of the array, which must hold numbers of the type `kind`.
    fn numbers<'a>(&self, data: &'a [u8], kind: &str) -> Result<&'a [[u8; 4]], String> {
        if self.kind != kind {
            return Err(match self.kind.as_str() {
                "u4" | "f4" => format!("it has numbers of the type {} for {kind}", self.kind),
                other => format!("it has numbers of the unknown type {other}"),
            });
        }
        let bytes = (self.shape.iter())
            .try_fold(4usize, |size, side| size.checked_mul(*side))
            .and_then(|size| data.get(self.at..self.at.checked_add(size)?))
            .ok_or("it is cut short")?;
        Ok(bytes.as_chunks::<4>().0)
    }

    /// The whole numbers of an array of the type `u4`.
    pub(crate) fn read(&self, data: &[u8]) -> Result<Vec<u32>, String> {
        let bytes = self.numbers(data, "u4")?;
        Ok(bytes.iter().map(|b| u32::from_le_bytes(*b)).collect())
    }

    /// The numbers of an array of the type `f4`. All of them are finite.
    pub(crate) fn floats(&self, data: &[u8]) -> Result<Vec<f32>, String> {
        let bytes = self.numbers(data, "f4")?;
        let out: Vec<f32> = bytes.iter().map(|b| f32::from_le_bytes(*b)).collect();
        if out.iter().all(|x| x.is_finite()) {
            Ok(out)
        } else {
            Err("it has a number that is not finite".into())
        }
    }
}

/// Splits a file into its text block and its arrays.
fn open(bytes: &[u8]) -> Result<(&[u8], &[u8]), String> {
    if bytes.get(..8) != Some(MAGIC.as_slice()) {
        return Err("it is not a file for clothes".into());
    }
    let len = (bytes.get(8..12)).and_then(|b| Some(u32::from_le_bytes(b.try_into().ok()?)));
    let end = 12 + len.ok_or("it is cut short")? as usize;
    let text = bytes.get(12..end).ok_or("it is cut short")?;
    Ok((text, &bytes[end..]))
}

#[derive(Deserialize)]
struct Start {
    version: u32,
    kind: String,
}

fn head<T: serde::de::DeserializeOwned>(text: &[u8], kind: &str) -> Result<T, String> {
    let start: Start = serde_json::from_slice(text).map_err(|e| e.to_string())?;
    if start.kind != kind {
        return Err(format!("it holds \"{}\" and not \"{kind}\"", start.kind));
    }
    if start.version != VERSION {
        return Err(format!(
            "it has version {}, and only version {VERSION} can be read",
            start.version
        ));
    }
    serde_json::from_slice(text).map_err(|e| e.to_string())
}

// ------------------------------------------------ triangles

/// Some of the triangles of a surface.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TriangleSet {
    bits: Vec<u64>,
    len: usize,
}

impl TriangleSet {
    /// An empty set for a surface with `len` triangles.
    pub fn new(len: usize) -> Self {
        Self {
            bits: vec![0; len.div_ceil(64)],
            len,
        }
    }

    /// The set of the triangles `ids`. None when the surface does not have
    /// all of them.
    pub fn of(len: usize, ids: &[u32]) -> Option<Self> {
        let mut set = Self::new(len);
        for &id in ids {
            let id = id as usize;
            if id >= len {
                return None;
            }
            set.bits[id / 64] |= 1 << (id % 64);
        }
        Some(set)
    }

    /// How many triangles the surface has.
    pub fn surface(&self) -> usize {
        self.len
    }

    /// How many triangles are in the set.
    pub fn count(&self) -> usize {
        self.bits.iter().map(|b| b.count_ones() as usize).sum()
    }

    pub fn contains(&self, id: u32) -> bool {
        let id = id as usize;
        id < self.len && self.bits[id / 64] >> (id % 64) & 1 == 1
    }

    /// Adds the triangles of another set of the same surface.
    pub fn add(&mut self, other: &Self) {
        for (own, other) in self.bits.iter_mut().zip(&other.bits) {
            *own |= other;
        }
    }
}

/// What the numbers in a map count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    /// The whole skin of our body.
    Skin,
    /// All pieces of the sports underwear.
    Underwear,
    /// The garment that the file belongs to.
    Own,
}

#[derive(Debug, Deserialize)]
struct MapHead {
    mesh: String,
    surface: Surface,
    triangles: usize,
    points: usize,
    check: u32,
    start: ArrayAt,
    of: ArrayAt,
}

/// Tells for each triangle of a packed mesh which triangles of its surface
/// lie there. The packer changes the order of the triangles, splits meshes,
/// and makes the smaller models from new triangles.
#[derive(Debug, Clone)]
pub struct TriangleMap {
    pub mesh: String,
    pub surface: Surface,
    pub points: usize,
    check: u32,
    start: Vec<u32>,
    of: Vec<u32>,
}

impl TriangleMap {
    fn read(head: &MapHead, data: &[u8], len: impl Fn(Surface) -> usize) -> Result<Self, String> {
        let (start, of) = (head.start.read(data)?, head.of.read(data)?);
        let most = len(head.surface);
        let good = start.len() == head.triangles + 1
            && start.is_sorted()
            && start.last().is_some_and(|end| *end as usize == of.len())
            && of.iter().all(|&t| t == NOWHERE || (t as usize) < most);
        if !good {
            return Err(format!("the map of the mesh {} is damaged", head.mesh));
        }
        Ok(Self {
            mesh: head.mesh.to_ascii_lowercase(),
            surface: head.surface,
            points: head.points,
            check: head.check,
            start,
            of,
        })
    }

    /// Whether the map was made for a mesh with these triangles.
    pub fn fits(&self, indices: &[u32]) -> bool {
        indices.len() == (self.start.len() - 1) * 3 && checksum(indices) == self.check
    }

    /// The triangles of the surface that lie at a triangle of the mesh.
    pub fn sources(&self, triangle: usize) -> &[u32] {
        &self.of[self.start[triangle] as usize..self.start[triangle + 1] as usize]
    }

    /// The triangles that are left when `hidden` is taken away. A triangle of
    /// a smaller model covers several triangles of the surface. It goes only
    /// when all of them are hidden, so no visible place gets a hole.
    pub fn kept(&self, indices: &[u32], hidden: &TriangleSet) -> Vec<u32> {
        let mut out = Vec::with_capacity(indices.len());
        for (at, corners) in indices.as_chunks::<3>().0.iter().enumerate() {
            let own = self.sources(at);
            if own.is_empty() || !own.iter().all(|&t| hidden.contains(t)) {
                out.extend(corners);
            }
        }
        out
    }
}

/// The CRC-32 of the numbers of a mesh's triangles, as zip files use it.
pub fn checksum(indices: &[u32]) -> u32 {
    let mut table = [0u32; 256];
    for (at, slot) in table.iter_mut().enumerate() {
        *slot = (0..8).fold(at as u32, |x, _| {
            if x & 1 == 1 {
                x >> 1 ^ 0xedb8_8320
            } else {
                x >> 1
            }
        });
    }
    !indices
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .fold(u32::MAX, |crc, byte| {
            table[((crc ^ u32::from(byte)) & 0xff) as usize] ^ crc >> 8
        })
}

fn levels(
    heads: &[Vec<MapHead>],
    data: &[u8],
    len: impl Fn(Surface) -> usize,
) -> Result<Vec<Vec<TriangleMap>>, String> {
    (heads.iter())
        .map(|rows| {
            rows.iter()
                .map(|row| TriangleMap::read(row, data, &len))
                .collect()
        })
        .collect()
}

// ------------------------------------------------ the body

#[derive(Deserialize)]
struct Surfaces {
    skin: usize,
    underwear: usize,
}

#[derive(Deserialize)]
struct BodyHead {
    gender: String,
    model: String,
    surfaces: Surfaces,
    levels: Vec<Vec<MapHead>>,
}

/// `body_<gender>.kjkgear`: ties the packed body to the skin and the
/// underwear that the hide lists count.
#[derive(Debug, Clone)]
pub struct BodyFile {
    pub gender: String,
    pub model: String,
    skin: usize,
    underwear: usize,
    pub levels: Vec<Vec<TriangleMap>>,
}

impl BodyFile {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let (text, data) = open(bytes)?;
        let head: BodyHead = head(text, "body")?;
        let Surfaces { skin, underwear } = head.surfaces;
        let len = |surface| match surface {
            Surface::Skin => skin,
            Surface::Underwear => underwear,
            Surface::Own => 0,
        };
        Ok(Self {
            levels: levels(&head.levels, data, len)?,
            gender: head.gender,
            model: head.model,
            skin,
            underwear,
        })
    }
}

// ------------------------------------------------ outfits

/// How far from the skin an outfit lies. The order is from the inside out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    Skin,
    Under,
    Middle,
    Outer,
    Belt,
}

/// The largest number that a dye multiplies a picture by. More than this
/// would show the picture's own steps between two shades.
pub const MOST_DYE: f32 = 4.0;

/// One part of an outfit that can have a colour of its own.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Tint {
    pub name: String,
    /// The middle colour of its picture, as a screen shows it.
    #[serde(default = "white")]
    pub color: [f32; 3],
}

impl Tint {
    /// The numbers that the picture is multiplied by, so that the cloth gets
    /// the colour `color`. Both are as a screen shows them.
    pub fn dye(&self, color: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| (color[i] / self.color[i].max(0.01)).clamp(0.0, MOST_DYE))
    }
}

impl Tint {
    /// Whether the cloth still looks even in the colour `color`. A colour far
    /// from the cloth's own makes its light and its dark places differ in hue.
    pub fn suits(&self, color: [f32; 3]) -> bool {
        let dye = self.dye(color);
        let least = dye.into_iter().fold(f32::MAX, f32::min);
        dye.into_iter().fold(0.0, f32::max) <= 2.5 * least
    }
}

fn white() -> [f32; 3] {
    [1.0; 3]
}

#[derive(Debug, Clone, Deserialize)]
struct MeshTint {
    name: String,
    tint: usize,
}

#[derive(Debug, Deserialize)]
struct LowerHead {
    triangles: usize,
    hide: ArrayAt,
}

#[derive(Debug, Deserialize)]
struct HideHead {
    skin: ArrayAt,
    underwear: ArrayAt,
    #[serde(default)]
    outfits: BTreeMap<String, LowerHead>,
}

#[derive(Debug, Deserialize)]
struct OutfitHead {
    name: String,
    label: String,
    gender: String,
    layer: Layer,
    place: String,
    #[serde(default)]
    chest_fit: Option<String>,
    model: String,
    bank: String,
    #[serde(default)]
    tints: Vec<Tint>,
    meshes: Vec<MeshTint>,
    triangles: usize,
    hide: HideHead,
    #[serde(default)]
    lift: BTreeMap<String, f32>,
    #[serde(default)]
    author: String,
    #[serde(default)]
    licence: String,
    #[serde(default)]
    looks: Vec<Look>,
    #[serde(default)]
    joints: Vec<JointHead>,
    #[serde(default)]
    arms_out: f32,
    #[serde(default)]
    cloth: Vec<GuideHead>,
    levels: Vec<Vec<MapHead>>,
}

/// A set of textures for an outfit. All looks of an outfit share its model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Look {
    pub name: String,
    pub label: String,
    /// For each texture that the outfit's model names, the texture that this
    /// look has in its place.
    pub textures: BTreeMap<String, String>,
}

/// The facts about an outfit that a list of clothes shows.
#[derive(Debug, Clone, PartialEq)]
pub struct OutfitInfo {
    pub name: String,
    pub label: String,
    pub gender: String,
    pub layer: Layer,
    /// Where it is worn: `torso`, `legs`, `feet`, `whole body` and so on.
    pub place: String,
    /// How it holds the chest. None when it does not cover the chest.
    pub chest_fit: Option<String>,
    /// Its model. The model has the skeleton of the body.
    pub model: String,
    /// The file with its movement for every slider.
    pub bank: String,
    pub tints: Vec<Tint>,
    /// The mesh names without the packer's ending, and the tint of each one.
    meshes: Vec<(String, usize)>,
    /// The outfits that can be worn below this one.
    pub over: Vec<String>,
    /// How far it lifts an object on each slot, in metres.
    pub lift: BTreeMap<String, f32>,
    pub author: String,
    pub licence: String,
    /// The first look is the usual one. An outfit without looks has the
    /// textures of its model.
    pub looks: Vec<Look>,
    /// The helper joints that carry stiff plates, such as knee guards.
    pub joints: Vec<JointHead>,
    /// By how many degrees the upper arms are turned outward while it is worn,
    /// so that they stay out of thick clothes (`arms_out::ArmsOut`).
    pub arms_out: f32,
}

impl OutfitInfo {
    fn new(head: &OutfitHead) -> Self {
        Self {
            name: head.name.clone(),
            label: head.label.clone(),
            gender: head.gender.clone(),
            layer: head.layer,
            place: head.place.clone(),
            chest_fit: head.chest_fit.clone(),
            model: head.model.to_ascii_lowercase(),
            bank: head.bank.clone(),
            tints: head.tints.clone(),
            meshes: (head.meshes.iter())
                .map(|mesh| (mesh.name.to_ascii_lowercase(), mesh.tint))
                .collect(),
            over: head.hide.outfits.keys().cloned().collect(),
            lift: head.lift.clone(),
            author: head.author.clone(),
            licence: head.licence.clone(),
            looks: head.looks.clone(),
            joints: head.joints.clone(),
            arms_out: head.arms_out,
        }
    }

    /// The look with this name, or the usual one when no look has it.
    pub fn look(&self, name: &str) -> Option<&Look> {
        (self.looks.iter())
            .find(|look| look.name.eq_ignore_ascii_case(name))
            .or(self.looks.first())
    }

    /// Reads only the facts of an outfit file. None when the file holds
    /// something else.
    pub fn of_file(path: &Path) -> Result<Option<Self>, String> {
        let failed = |e: std::io::Error| e.to_string();
        let mut file = std::fs::File::open(path).map_err(failed)?;
        let mut start = [0u8; 12];
        file.read_exact(&mut start).map_err(failed)?;
        if &start[..8] != MAGIC {
            return Err("it is not a file for clothes".into());
        }
        let len = u32::from_le_bytes([start[8], start[9], start[10], start[11]]);
        let mut text = Vec::new();
        (file.take(u64::from(len)).read_to_end(&mut text)).map_err(failed)?;
        let kind: Start = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
        if kind.kind != "outfit" {
            return Ok(None);
        }
        Ok(Some(Self::new(&head(&text, "outfit")?)))
    }

    /// The number of the tint of a mesh, by the mesh's name without the
    /// packer's ending.
    pub fn tint_of(&self, mesh: &str) -> Option<usize> {
        (self.meshes.iter())
            .find(|(name, _)| name.eq_ignore_ascii_case(mesh))
            .map(|(_, tint)| *tint)
    }

    /// Whether this outfit and another one can be worn at the same time. One
    /// of them must know what it hides of the other, and both must hold the
    /// chest in the same way.
    pub fn goes_with(&self, other: &Self) -> bool {
        self.name != other.name
            && self.gender == other.gender
            && (self.over.contains(&other.name) || other.over.contains(&self.name))
            && match (&self.chest_fit, &other.chest_fit) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            }
    }
}

/// `<outfit>.kjkgear`: the facts, the hide lists and the triangle maps of an
/// outfit.
#[derive(Debug, Clone)]
pub struct OutfitFile {
    pub info: OutfitInfo,
    skin: TriangleSet,
    underwear: TriangleSet,
    lower: BTreeMap<String, TriangleSet>,
    triangles: usize,
    pub levels: Vec<Vec<TriangleMap>>,
    /// The guides of the parts that hang loose. Empty for clothes that only
    /// follow the body.
    pub cloth: Vec<Guide>,
}

impl OutfitFile {
    /// Reads an outfit for the body `body`.
    pub fn from_bytes(bytes: &[u8], body: &BodyFile) -> Result<Self, String> {
        let (text, data) = open(bytes)?;
        let head: OutfitHead = head(text, "outfit")?;
        let set = |len: usize, ids: &ArrayAt, what: &str| {
            TriangleSet::of(len, &ids.read(data)?)
                .ok_or_else(|| format!("it hides triangles that the {what} does not have"))
        };
        let own = head.triangles;
        Ok(Self {
            info: OutfitInfo::new(&head),
            skin: set(body.skin, &head.hide.skin, "skin")?,
            underwear: set(body.underwear, &head.hide.underwear, "underwear")?,
            lower: (head.hide.outfits.iter())
                .map(|(name, lower)| {
                    Ok((name.clone(), set(lower.triangles, &lower.hide, "outfit")?))
                })
                .collect::<Result<_, String>>()?,
            triangles: own,
            cloth: guides(&head.cloth, data)?,
            levels: levels(&head.levels, data, |surface| match surface {
                Surface::Own => own,
                Surface::Skin | Surface::Underwear => 0,
            })?,
        })
    }
}

/// Everything that the worn outfits hide together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hidden {
    pub skin: TriangleSet,
    pub underwear: TriangleSet,
    outfits: BTreeMap<String, TriangleSet>,
}

impl Hidden {
    /// Joins the hide lists of the outfits `worn` on a body.
    pub fn of(body: &BodyFile, worn: &[&OutfitFile]) -> Result<Self, String> {
        let mut hidden = Self {
            skin: TriangleSet::new(body.skin),
            underwear: TriangleSet::new(body.underwear),
            outfits: (worn.iter())
                .map(|file| (file.info.name.clone(), TriangleSet::new(file.triangles)))
                .collect(),
        };
        for file in worn {
            hidden.skin.add(&file.skin);
            hidden.underwear.add(&file.underwear);
            for (name, list) in &file.lower {
                let Some(own) = hidden.outfits.get_mut(name) else {
                    continue;
                };
                if own.surface() != list.surface() {
                    return Err(format!(
                        "{} was made for another version of {name}. Write both outfits again.",
                        file.info.name
                    ));
                }
                own.add(list);
            }
        }
        Ok(hidden)
    }

    /// The hidden triangles of a surface. `outfit` names the garment that
    /// `Surface::Own` stands for.
    pub fn on(&self, surface: Surface, outfit: &str) -> Option<&TriangleSet> {
        match surface {
            Surface::Skin => Some(&self.skin),
            Surface::Underwear => Some(&self.underwear),
            Surface::Own => self.outfits.get(outfit),
        }
    }
}

/// Puts the outfit `new` on over the names in `worn`. Outfits that cannot be
/// worn with it are taken off. Returns the outfits that are worn now, from
/// the inside out, and the ones that were taken off.
pub fn put_on(all: &[OutfitInfo], worn: &[String], new: &str) -> (Vec<String>, Vec<String>) {
    let find = |name: &str| all.iter().find(|info| info.name == name);
    let Some(info) = find(new) else {
        return (worn.to_vec(), Vec::new());
    };
    let (mut kept, gone): (Vec<String>, Vec<String>) = (worn.iter())
        .filter(|name| *name != new)
        .cloned()
        .partition(|name| find(name).is_some_and(|other| info.goes_with(other)));
    kept.push(new.to_string());
    (in_order(all, &kept), gone)
}

/// Sorts outfits from the inside out. An outfit comes after all outfits that
/// it can be worn over.
pub fn in_order(all: &[OutfitInfo], worn: &[String]) -> Vec<String> {
    let find = |name: &str| all.iter().find(|info| info.name == name);
    let mut left = worn.to_vec();
    left.sort_by_key(|name| (find(name).map(|info| info.layer), name.clone()));
    left.dedup();
    let mut out: Vec<String> = Vec::with_capacity(left.len());
    while !left.is_empty() {
        // The first outfit that has none of the others below it.
        let at = (left.iter())
            .position(|name| {
                find(name).is_none_or(|info| {
                    !(left.iter()).any(|other| other != name && info.over.contains(other))
                })
            })
            .unwrap_or(0);
        out.push(left.remove(at));
    }
    out
}

/// How the outfits `worn` hold the chest. None when none of them covers it.
pub fn chest_fit<'a>(all: &'a [OutfitInfo], worn: &[String]) -> Option<&'a str> {
    (worn.iter()).find_map(|name| {
        let info = all.iter().find(|info| info.name == *name)?;
        info.chest_fit.as_deref()
    })
}

// ------------------------------------------------ hats

/// `<hat>.json`: a hat or a helmet. It is a stiff model on a bone of the
/// head, and the sliders move and scale it as one piece.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Hat {
    #[serde(default)]
    pub version: u32,
    pub name: String,
    pub label: String,
    pub gender: String,
    pub model: String,
    /// The bone that carries it.
    pub hook: String,
    /// The place of the model's own origin, in metres on our body.
    pub origin: [f32; 3],
    /// The place that the hat is scaled and tilted around.
    pub middle: [f32; 3],
    /// For each slider channel: the move in X, Y and Z, the tilt, and the
    /// change of width, height and depth.
    pub channels: BTreeMap<String, [f32; 7]>,
    /// For each hair style, the style that is pressed to fit below the hat.
    #[serde(default)]
    pub hair: BTreeMap<String, String>,
    /// The pressed style for hair that the hat does not know.
    #[serde(default)]
    pub short: Option<String>,
    #[serde(default)]
    pub tints: Vec<Tint>,
}

impl Hat {
    pub fn from_text(text: &str) -> Result<Self, String> {
        let hat: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if hat.version != VERSION {
            return Err(format!(
                "it has version {}, and only version {VERSION} can be read",
                hat.version
            ));
        }
        Ok(hat)
    }

    /// The matrix that moves the hat from the base head onto the head of a
    /// character. `weight` tells the weight of a channel. The places are in
    /// metres on our body: X to the character's left, Y up, Z to the front.
    pub fn matrix(&self, weight: impl Fn(&str) -> f32) -> Mat4 {
        let mut m = [0.0f32; 7];
        for (channel, numbers) in &self.channels {
            let w = weight(channel);
            if w != 0.0 {
                for (sum, x) in m.iter_mut().zip(numbers) {
                    *sum += w * x;
                }
            }
        }
        let [x, y, z, tilt, width, height, depth] = m;
        let turn = Mat3::from_cols(
            Vec3::new(1.0 + width, 0.0, 0.0),
            Vec3::new(0.0, 1.0 + height, tilt),
            Vec3::new(0.0, -tilt, 1.0 + depth),
        );
        let middle = Vec3::from_array(self.middle);
        let place = middle + Vec3::new(x, y, z) - turn * middle;
        Mat4::from_translation(place) * Mat4::from_mat3(turn)
    }

    /// The hair style that is drawn below the hat for a character with the
    /// style `style`. None stands for no hair.
    pub fn hair_below(&self, style: &str) -> Option<&str> {
        if style.is_empty() {
            return None;
        }
        let pressed = self.hair.get(style).or(self.short.as_ref());
        pressed.map(String::as_str)
    }
}

// ------------------------------------------------ slots

/// A place on the body for equipment: a patch of points on the skin.
#[derive(Debug, Clone, Deserialize)]
pub struct Slot {
    /// The usual distance between the skin and the object, in metres.
    pub gap: f32,
    /// Where each point lies across and up on the base body.
    pub across_and_up: Vec<[f32; 2]>,
    /// The points on the base body, in the space of the body's meshes.
    pub rest: Vec<[f32; 3]>,
    /// The four strongest bones of each point, as numbers in
    /// `SlotFile::bones`.
    pub bones: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    /// The movement of the points for each slider channel.
    #[serde(default)]
    pub moves: BTreeMap<String, Vec<[f32; 3]>>,
}

/// `slots_<gender>.json`: all slots of a body.
#[derive(Debug, Clone, Deserialize)]
pub struct SlotFile {
    pub version: u32,
    pub model: String,
    pub bones: Vec<String>,
    pub slots: BTreeMap<String, Slot>,
}

impl SlotFile {
    pub fn from_text(text: &str) -> Result<Self, String> {
        let file: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if file.version != VERSION {
            return Err(format!(
                "it has version {}, and only version {VERSION} can be read",
                file.version
            ));
        }
        for (name, slot) in &file.slots {
            let n = slot.rest.len();
            let good = n >= 3
                && [
                    slot.across_and_up.len(),
                    slot.bones.len(),
                    slot.weights.len(),
                ] == [n; 3]
                && slot.moves.values().all(|moves| moves.len() == n)
                && (slot.bones.iter().flatten()).all(|b| usize::from(*b) < file.bones.len());
            if !good {
                return Err(format!("the slot {name} is damaged"));
            }
        }
        Ok(file)
    }
}

impl Slot {
    /// The points of the patch on a shaped body at rest.
    pub fn shaped(&self, weight: impl Fn(&str) -> f32) -> Vec<Vec3> {
        let mut out: Vec<Vec3> = self.rest.iter().map(|p| Vec3::from_array(*p)).collect();
        for (channel, moves) in &self.moves {
            let w = weight(channel);
            if w != 0.0 {
                for (p, d) in out.iter_mut().zip(moves) {
                    *p += w * Vec3::from_array(*d);
                }
            }
        }
        out
    }

    /// The points in a pose. `bone` gives the matrix that takes a point from
    /// the mesh at rest to its place now, for a number in `SlotFile::bones`.
    pub fn posed(&self, shaped: &[Vec3], bone: impl Fn(usize) -> Mat4) -> Vec<Vec3> {
        let mut known: BTreeMap<u16, Mat4> = BTreeMap::new();
        (shaped.iter().zip(&self.bones).zip(&self.weights))
            .map(|((p, bones), weights)| {
                let (mut sum, mut total) = (Vec3::ZERO, 0.0);
                for (&b, &w) in bones.iter().zip(weights) {
                    if w > 0.0 {
                        let m = known.entry(b).or_insert_with(|| bone(usize::from(b)));
                        sum += w * m.transform_point3(*p);
                        total += w;
                    }
                }
                if total > 0.0 { sum / total } else { *p }
            })
            .collect()
    }

    /// The matrix of the slot for the points of its patch. X points to the
    /// side, Y up and Z away from the body. A flat plane is laid over the
    /// patch so that no point lies above it, and the object's back goes on
    /// this plane. `lift` is the thickness of the clothes at the slot.
    pub fn frame(&self, points: &[Vec3], lift: f32) -> Option<Mat4> {
        let n = points.len() as f32;
        if points.len() != self.across_and_up.len() || points.len() < 3 {
            return None;
        }
        let at = |i: usize| Vec2::from_array(self.across_and_up[i]);
        let middle = points.iter().sum::<Vec3>() / n;
        let home = (0..points.len()).map(at).sum::<Vec2>() / n;
        // The ways in which the patch grows to the side and upward, by the
        // method of least squares.
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        let (mut to_side, mut to_up) = (Vec3::ZERO, Vec3::ZERO);
        for (i, p) in points.iter().enumerate() {
            let (a, q) = (at(i) - home, *p - middle);
            xx += a.x * a.x;
            xy += a.x * a.y;
            yy += a.y * a.y;
            to_side += a.x * q;
            to_up += a.y * q;
        }
        let whole = xx * yy - xy * xy;
        if whole.abs() < 1e-14 {
            return None;
        }
        let side = (yy * to_side - xy * to_up) / whole;
        let up = (xx * to_up - xy * to_side) / whole;
        let out = side.cross(up).try_normalize()?;
        let up = (up - up.dot(out) * out).try_normalize()?;
        let side = up.cross(out);
        let high = (points.iter())
            .map(|p| (*p - points[0]).dot(out))
            .fold(0.0f32, f32::max);
        let place = points[0] + (high + self.gap + lift) * out;
        Some(Mat4::from_cols(
            side.extend(0.0),
            up.extend(0.0),
            out.extend(0.0),
            place.extend(1.0),
        ))
    }
}

// ------------------------------------------------ full sets

/// A full set of clothes that a person can choose at once.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    pub label: String,
    pub gender: String,
    pub outfits: Vec<String>,
    pub hat: String,
    /// For each outfit and hat, the colour of its parts, as `#rrggbb`.
    pub tints: BTreeMap<String, BTreeMap<String, String>>,
    /// The model on each slot.
    pub equipment: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct PresetFile {
    presets: Vec<Preset>,
}

/// Reads `presets.json`.
pub fn presets(text: &str) -> Result<Vec<Preset>, String> {
    let file: PresetFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
    Ok(file.presets)
}

/// A colour written as `#rrggbb`.
pub fn hex(text: &str) -> Option<[f32; 3]> {
    let digits = text.trim().strip_prefix('#')?;
    if digits.len() != 6 || !digits.is_ascii() {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    let [r, g, b] = [part(0)?, part(2)?, part(4)?];
    Some([r, g, b].map(|x| f32::from(x) / 255.0))
}
