//! Built surfaces: the surface system's family for everything that people
//! made in the room meshes, such as plaster and stone walls, metal, cloth,
//! wood and rope. A `[[built]]` entry of a surface file (`surface_walls`) is
//! one material, and it takes over the room faces of the textures it names.
//! An area may hold any number of them, beside its one rock. `[[metal]]`,
//! the family's older name, is read the same way.
//!
//! The faces keep their own texture on the mesh's own texture coordinates,
//! with its companion maps. They are drawn by the ordinary path of a texture
//! with maps, so the texture and each of its maps may have a size of their
//! own and may be stored compressed (a TPC with DXT1 or DXT5). The entry
//! adds up to five layers, each a close-up picture that repeats every
//! `tile_m` metres along the world's axes:
//!
//! - `paint`: the ordinary surface, such as plaster, scratched paint or a
//!   weave.
//! - `stain`: dirt, soot or damp that has soaked into the paint. It shows
//!   where the wear map says so.
//! - `steel`: what shows where the surface is worn, such as bare steel or
//!   the stone under plaster. It shows where the texture's `_rm` map is
//!   metal (green), and where the wear map says that an edge is worn.
//! - `rust`: rust, or whatever else runs down over the surface. It shows
//!   where the alpha of the texture's `_n` map is under 1, and where the wear
//!   map says so. An `_n` map without alpha has no rust.
//! - `dust`: dust and sand. It shows where the wear map says so.
//!
//! They lie on each other in that order, with the paint at the bottom and
//! the dust on top. A worn edge or a crack cuts through the dirt, because the
//! dirt is part of the skin that broke off. Rust runs down over bare steel
//! and stone too, and dust settles on everything. Where a crack must also cut
//! through the rust or the dust, the wear map has less of them there.
//!
//! The wear map belongs to one building and not to a material. It lies on
//! the second texture coordinates, as the building's light picture does, and
//! has that picture's name with `_w` after it: `m17aa_19_lm2_w` for
//! `m17aa_19_lm2`. It is a TPC or a TGA in a mod's override folder. Its red
//! is rust, its green is dust, its blue is stains and its alpha is worn
//! edges. A mesh whose light picture has none is drawn without that
//! wear. A layer that the material does not have shows no wear either.
//!
//! The file, in `surface/<area>.materials.toml` or `surface/materials.toml`:
//!
//! ```toml
//! [[built]]
//! name = "hull"
//! # The textures whose room faces it takes over.
//! textures = ["crawl_hull"]
//! # How much the close-up's height breaks up the edge of a chip, of a rust
//! # patch, of a stain or of dust, from 0 (as soft as its map) to 1 (default
//! # 0.8). A layer may have an `edge` of its own.
//! edge = 0.8
//! # The distances in metres where the close-up starts to fade and where it
//! # is gone (default [18, 45]). Past it a layer is its picture's mean colour.
//! fade_m = [18.0, 45.0]
//! # How sharply the three projections part on a slanted face (default 6).
//! sharpness = 6.0
//! # How strongly bare metal mirrors the sky and the ground around it where
//! # it has no env map (default 1).
//! reflect = 1.0
//! # Optional: the light bounced from the ground onto faces with no baked
//! # light, linear. Without it, an area with loose sand gives the light its
//! # rock takes, and any other area gives none.
//! bounce = [0.42, 0.27, 0.145]
//!
//! # Optional: cloth that moves in the area's wind. Only meshes that carry
//! # their own movement take it (`cloth_wind`), and nothing moves without
//! # this table.
//! [built.wind]
//! # The mesh's movements are multiplied by this (from 0 to 4, default 1).
//! strength = 1.0
//!
//! # Optional: a thin skin or cloth that the suns shine through. Where a face
//! # looks away from a sun, it takes the light that falls on its other side.
//! # Whatever stands behind it throws its shadow into it. Needs ray-traced
//! # direct light and a bake without the suns' own light.
//! [built.through]
//! # The colour of the light that comes through, linear. The alpha of the
//! # texture's `_n` map says how much of it each place lets through, so such a
//! # material has no rust there. The wear map's blue makes a whole skin thicker.
//! colour = [0.55, 0.16, 0.05]
//! # The light that it throws on what lies below it, as a share of its own
//! # texture's colour (three numbers from 0 to 8, default 1). The live bounced
//! # light uses the mean of all such materials of the area.
//! below = [1.0, 1.0, 1.0]
//! # How far that light loses the texture's colour, from 0 to 1 (default 0).
//! below_pale = 0.0
//!
//! [built.paint]
//! # Next to the file: its colour, and its height in alpha.
//! picture = "crawler/paint.png"
//! # Its normal's X and Y (OpenGL) in RG, its roughness in B and its
//! # occlusion in A.
//! pbr = "crawler/paint_pbr.png"
//! # The metres one repeat covers.
//! tile_m = 1.0
//! # How strongly its light and dark change the texture's colour (default 1).
//! colour = 1.0
//! # How much its own colour takes the place of the texture's (default 0).
//! own_colour = 0.0
//! # How strong its normal and its occlusion are (default 1).
//! relief = 1.0
//! # How strongly its roughness changes the texture's (default 1).
//! roughness = 1.0
//! # Shift the repeats at random, so that they do not line up (default true).
//! vary = true
//! # How metallic it is, from 0 to 1 (default 1 for `steel`, 0 for the rest).
//! metal = 0.0
//!
//! # `stain`, `steel`, `rust` and `dust` have the same keys as `paint`, and
//! # one more.
//! [built.stain]
//! # Optional: this layer's own `edge`, in place of the material's.
//! edge = 0.1
//! [built.steel]
//! [built.rust]
//! [built.dust]
//! ```
//!
//! A mod whose surface file holds `[[built]]` entries alone leaves the rock
//! and the bark to the mods before it, and the entries of every mod are
//! drawn together. When two entries name one texture, the later mod's wins.
//!
//! Each picture is kept once, however many materials use it
//! (`PictureArray`). The load says how much memory the area's materials take
//! (`AreaBuilt::report`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::render::render_resource::ShaderType;
use bevy::render::storage::ShaderBuffer;
use serde::Deserialize;

use crate::asset_shelf::Shelf;
use crate::surface_walls::PictureStamp;

/// How many layers a material has: the paint, the steel, the rust, the dust
/// and the stain (`LAYERS` in `odyssey_built.wesl`).
pub const LAYERS: usize = 5;

/// Their names in a surface file, and how metallic each is by default.
const LAYER_NAMES: [(&str, f32); LAYERS] = [
    ("paint", 0.0),
    ("steel", 1.0),
    ("rust", 0.0),
    ("dust", 0.0),
    ("stain", 0.0),
];

/// The most pictures one texture array holds. Every graphics card kjk runs
/// on takes this many, and an area with more gets another array.
const ARRAY_PICTURES: usize = 256;

/// The graphics memory of an area's built materials past which its load
/// warns, in bytes.
pub const HEAVY_BYTES: u64 = 512 << 20;

/// The light the Dune Sea's sand bounces onto its rock without a bake
/// (`ground_bounce` in `odyssey.wesl`).
const SAND_BOUNCE: [f32; 3] = [0.42, 0.27, 0.145];

/// What a material without pictures binds, and the pipeline warm-up's stand-in.
pub const NO_PARAMS: Handle<ShaderBuffer> = uuid_handle!("7c1d9b52-3e84-4f60-a1c7-5d2096be0000");
pub const NO_PICTURES: Handle<Image> = uuid_handle!("7c1d9b52-3e84-4f60-a1c7-5d2096be0100");
/// What a mesh without a wear map binds: one texel of no wear.
pub const NO_WEAR: Handle<Image> = uuid_handle!("7c1d9b52-3e84-4f60-a1c7-5d2096be0200");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BuiltToml {
    name: String,
    textures: Vec<String>,
    #[serde(default = "default_edge")]
    edge: f32,
    #[serde(default = "default_fade")]
    fade_m: [f32; 2],
    #[serde(default = "default_sharpness")]
    sharpness: f32,
    #[serde(default = "one")]
    reflect: f32,
    #[serde(default)]
    bounce: Option<[f32; 3]>,
    #[serde(default)]
    wind: Option<WindToml>,
    #[serde(default)]
    through: Option<ThroughToml>,
    #[serde(default)]
    paint: Option<CloseToml>,
    #[serde(default)]
    steel: Option<CloseToml>,
    #[serde(default)]
    rust: Option<CloseToml>,
    #[serde(default)]
    dust: Option<CloseToml>,
    #[serde(default)]
    stain: Option<CloseToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindToml {
    #[serde(default = "one")]
    strength: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThroughToml {
    colour: [f32; 3],
    #[serde(default = "one_each")]
    below: [f32; 3],
    #[serde(default)]
    below_pale: f32,
}

fn one_each() -> [f32; 3] {
    [1.0; 3]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseToml {
    picture: String,
    pbr: String,
    tile_m: f32,
    #[serde(default = "one")]
    colour: f32,
    #[serde(default)]
    own_colour: f32,
    #[serde(default = "one")]
    relief: f32,
    #[serde(default = "one")]
    roughness: f32,
    #[serde(default = "yes")]
    vary: bool,
    #[serde(default)]
    metal: Option<f32>,
    #[serde(default)]
    edge: Option<f32>,
}

fn default_edge() -> f32 {
    0.8
}

fn default_fade() -> [f32; 2] {
    [18.0, 45.0]
}

fn default_sharpness() -> f32 {
    6.0
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

/// The close-up picture of one layer.
#[derive(Clone, Debug, PartialEq)]
pub struct CloseUp {
    pub picture: PathBuf,
    pub pbr: PathBuf,
    pub tile_m: f32,
    pub colour: f32,
    pub own_colour: f32,
    pub relief: f32,
    pub roughness: f32,
    pub vary: bool,
    /// How metallic it is, from 0 to 1.
    pub metal: f32,
    /// Its own `edge`. None takes the material's.
    pub edge: Option<f32>,
}

/// A `[[built]]` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub name: String,
    /// The textures it takes over, in lower case.
    pub textures: Vec<String>,
    pub edge: f32,
    pub fade_m: [f32; 2],
    pub sharpness: f32,
    pub reflect: f32,
    pub bounce: Option<[f32; 3]>,
    /// How strongly the wind moves its cloth (`cloth_wind`). 0 without a
    /// `[built.wind]` table.
    pub wind: f32,
    /// The colour of the suns' light that comes through it, linear. Black
    /// without a `[built.through]` table.
    pub through: [f32; 3],
    /// The light that it throws on what lies below it: a share of its own
    /// colour, and in the last number how pale that light is.
    pub below: [f32; 4],
    /// The layers' close-ups, in the order of `LAYER_NAMES`.
    pub close: [Option<CloseUp>; LAYERS],
}

impl BuiltToml {
    pub(crate) fn read(self, folder: &Path) -> Result<Built, String> {
        let name = self.name;
        if self.textures.is_empty() {
            return Err(format!("built `{name}`: `textures` names no texture"));
        }
        let [near, far] = self.fade_m;
        if !(near.is_finite() && far.is_finite() && near >= 0.0 && far > near) {
            return Err(format!(
                "built `{name}`: `fade_m` is two distances, the second larger than the first"
            ));
        }
        if (self.bounce.iter().flatten()).any(|v| !v.is_finite() || *v < 0.0) {
            return Err(format!(
                "built `{name}`: `bounce` is three numbers of 0 or more"
            ));
        }
        let wind = self.wind.map_or(0.0, |wind| wind.strength);
        if !(0.0..=4.0).contains(&wind) {
            return Err(format!(
                "built `{name}`: the wind's `strength` is from 0 to 4"
            ));
        }
        let (through, below) = self.through.map_or(([0.0; 3], [0.0; 4]), |t| {
            let [r, g, b] = t.below;
            (t.colour, [r, g, b, t.below_pale])
        });
        if below[..3].iter().any(|v| !(0.0..=8.0).contains(v)) || !(0.0..=1.0).contains(&below[3]) {
            return Err(format!(
                "built `{name}`: `below` is three numbers from 0 to 8, and `below_pale` is from 0 to 1"
            ));
        }
        if through.iter().any(|v| !(0.0..=4.0).contains(v)) {
            return Err(format!(
                "built `{name}`: the `colour` that comes through is three numbers from 0 to 4"
            ));
        }
        let tables = [self.paint, self.steel, self.rust, self.dust, self.stain];
        let mut close = [const { None }; LAYERS];
        for ((close, table), (kind, metal)) in close.iter_mut().zip(tables).zip(LAYER_NAMES) {
            let Some(c) = table else { continue };
            if !(0.02..=50.0).contains(&c.tile_m) {
                return Err(format!(
                    "built `{name}`: {kind}'s `tile_m` is from 0.02 to 50"
                ));
            }
            if kind == "paint" && c.edge.is_some() {
                return Err(format!(
                    "built `{name}`: the paint lies under the other layers and has no `edge` of its own"
                ));
            }
            *close = Some(CloseUp {
                picture: folder.join(&c.picture),
                pbr: folder.join(&c.pbr),
                tile_m: c.tile_m,
                colour: c.colour.clamp(0.0, 4.0),
                own_colour: c.own_colour.clamp(0.0, 1.0),
                relief: c.relief.clamp(0.0, 4.0),
                roughness: c.roughness.clamp(0.0, 4.0),
                vary: c.vary,
                metal: c.metal.unwrap_or(metal).clamp(0.0, 1.0),
                edge: c.edge.map(|edge| edge.clamp(0.0, 1.0)),
            });
        }
        Ok(Built {
            textures: self
                .textures
                .iter()
                .map(|t| t.to_ascii_lowercase())
                .collect(),
            edge: self.edge.clamp(0.0, 1.0),
            fade_m: self.fade_m,
            sharpness: self.sharpness.clamp(1.0, 32.0),
            reflect: self.reflect.clamp(0.0, 4.0),
            bounce: self.bounce,
            wind,
            through,
            below,
            close,
            name,
        })
    }
}

/// Whether the surface file `text` holds built materials. It is read line by
/// line, so that a file with a mistake in one of its numbers still counts.
pub(crate) fn holds_built(text: &str) -> bool {
    holds(text, "[[built]]") || holds(text, "[[metal]]")
}

/// Whether the surface file `text` holds built materials and neither a rock
/// nor a bark.
pub(crate) fn built_alone(text: &str) -> bool {
    holds_built(text) && !holds(text, "[[rock]]") && !holds(text, "[[bark]]")
}

fn holds(text: &str, table: &str) -> bool {
    text.lines()
        .any(|line| line.trim_start().starts_with(table))
}

/// One layer as the shader reads it (`odyssey_built.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct CloseParams {
    /// x: repeats to a metre. y: `colour`. z: `own_colour`. w: `relief`.
    pub look: Vec4,
    /// x: `roughness`. y: 1 with `vary`. z: the picture's mean roughness.
    /// w: `metal`.
    pub more: Vec4,
    /// xyz: the picture's mean colour, linear. w: the layer's `edge`, which
    /// is set without the layer too.
    pub mean: Vec4,
    /// x: its colour's place in the material's array of colours plus 1, 0
    /// without the layer. y: its pbr picture's place in the other array.
    pub place: UVec4,
}

/// A material's numbers as the shader reads them (`odyssey_built.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct BuiltParams {
    /// x: unused. y, z: `fade_m`. w: `reflect`.
    pub info: Vec4,
    /// xyz: the bounced light, linear. w: `sharpness`.
    pub bounce: Vec4,
    /// xyz: the suns' light that comes through, linear. w: 1 with a
    /// `[built.through]` table.
    pub through: Vec4,
    pub close: [CloseParams; LAYERS],
}

/// A picture's mean colour (linear), and the mean of its blue as stored,
/// which is a pbr picture's roughness.
type Means = ([f32; 3], f32);

fn stamp(path: &Path) -> PictureStamp {
    let meta = std::fs::metadata(path).ok();
    let stamp = meta.and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
    (path.to_path_buf(), stamp)
}

fn read_picture(path: &Path) -> Result<image::RgbaImage, String> {
    image::open(path)
        .map(|picture| picture.to_rgba8())
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn means(picture: &image::RgbaImage) -> Means {
    let linear: Vec<f64> = (0..256).map(|v| (f64::from(v) / 255.0).powf(2.2)).collect();
    let mut sum = [0.0f64; 3];
    let mut blue = 0u64;
    for pixel in picture.pixels() {
        for (sum, value) in sum.iter_mut().zip(pixel.0) {
            *sum += linear[usize::from(value)];
        }
        blue += u64::from(pixel[2]);
    }
    let count = f64::from(picture.width()) * f64::from(picture.height());
    (
        sum.map(|sum| (sum / count.max(1.0)) as f32),
        (blue as f64 / (count * 255.0).max(1.0)) as f32,
    )
}

/// Which of a layer's two pictures an array holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The colours, with the heights in alpha.
    Colour,
    /// The normals, the roughness and the occlusion.
    Pbr,
}

impl Kind {
    /// The texel of a picture that does not read.
    fn blank(self) -> [u8; 4] {
        match self {
            Kind::Colour => [128; 4],
            Kind::Pbr => [128, 128, 224, 255],
        }
    }
}

/// Pictures of one kind and one size, which share a texture array. Each file
/// is in it once, whichever materials use it. A smaller picture that a
/// material uses beside a larger one is brought to the larger one's size, so
/// a file is kept twice only when materials need it at two sizes.
pub struct PictureArray {
    pub kind: Kind,
    /// The width and height of each picture.
    pub size: u32,
    pictures: Vec<PictureStamp>,
    means: Vec<Means>,
    /// The pictures that do not read, by their place.
    failed: Vec<(usize, String)>,
    /// The pixels with their mipmaps, until the graphics card has them.
    pixels: Mutex<Option<Vec<u8>>>,
}

impl PictureArray {
    fn load(kind: Kind, size: u32, pictures: Vec<PictureStamp>) -> PictureArray {
        let (pixels, means, failed) = Self::read(kind, size, &pictures);
        PictureArray {
            kind,
            size,
            pictures,
            means,
            failed,
            pixels: Mutex::new(Some(pixels)),
        }
    }

    fn read(
        kind: Kind,
        size: u32,
        pictures: &[PictureStamp],
    ) -> (Vec<u8>, Vec<Means>, Vec<(usize, String)>) {
        let read = crate::viewer::par_map(pictures, |(path, _)| {
            let picture = read_picture(path)?;
            let means = means(&picture);
            let picture = if picture.width() == size && picture.height() == size {
                picture
            } else {
                let filter = image::imageops::FilterType::Triangle;
                image::imageops::resize(&picture, size, size, filter)
            };
            let mips =
                crate::ground::with_mips(vec![Some(picture)], size, mips(size), kind.blank());
            Ok::<_, String>((mips, means))
        });
        let mut pixels = Vec::with_capacity(array_bytes(size, pictures.len()) as usize);
        let (mut found, mut failed) = (Vec::new(), Vec::new());
        for (at, read) in read.into_iter().enumerate() {
            let (data, means) = read.unwrap_or_else(|why| {
                failed.push((at, why));
                let blank = crate::ground::with_mips(vec![None], size, mips(size), kind.blank());
                (blank, ([0.0; 3], 0.0))
            });
            pixels.extend_from_slice(&data);
            found.push(means);
        }
        (pixels, found, failed)
    }

    /// Its pictures as a texture. The pixels leave main memory with it, so a
    /// second texture of the same array reads the files again.
    fn image(&self) -> Image {
        let held = self
            .pixels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let data = held.unwrap_or_else(|| Self::read(self.kind, self.size, &self.pictures).0);
        crate::ground::TextureArray {
            size: self.size,
            mips: mips(self.size),
            layers: self.pictures.len() as u32,
            data,
        }
        .into_image()
    }

    /// How many pictures it holds.
    pub fn pictures(&self) -> usize {
        self.pictures.len()
    }

    /// The graphics memory it takes.
    pub fn bytes(&self) -> u64 {
        array_bytes(self.size, self.pictures.len())
    }
}

fn mips(size: u32) -> u32 {
    size.max(1).ilog2() + 1
}

/// The memory of `pictures` pictures of `size` by `size` texels of 4 bytes,
/// with their mipmaps.
fn array_bytes(size: u32, pictures: usize) -> u64 {
    let one: u64 = (0..mips(size))
        .map(|mip| u64::from((size >> mip).max(1)).pow(2) * 4)
        .sum();
    one * pictures as u64
}

/// An array to be loaded: its kind, its size and its files.
type Plan = (Kind, u32, Vec<PictureStamp>);

/// The array of `plans` that takes all of `files`, and each file's place in
/// it. A new array is planned when none of the same kind and size has room.
fn place(
    plans: &mut Vec<Plan>,
    kind: Kind,
    size: u32,
    files: &[PictureStamp],
) -> (usize, Vec<usize>) {
    let new = |held: &[PictureStamp]| {
        files
            .iter()
            .filter(|file| !held.contains(file))
            .collect::<BTreeSet<_>>()
            .len()
    };
    let at = (plans.iter())
        .position(|(k, s, held)| {
            *k == kind && *s == size && held.len() + new(held) <= ARRAY_PICTURES
        })
        .unwrap_or_else(|| {
            plans.push((kind, size, Vec::new()));
            plans.len() - 1
        });
    let held = &mut plans[at].2;
    let places = (files.iter())
        .map(|file| {
            held.iter().position(|h| h == file).unwrap_or_else(|| {
                held.push(file.clone());
                held.len() - 1
            })
        })
        .collect();
    (at, places)
}

/// A material and where its pictures are.
pub struct LoadedBuilt {
    pub built: Built,
    /// Its array of colours and its array of pbr pictures, by their numbers
    /// in `AreaBuilt::arrays`. None for a material without a close-up.
    pub arrays: Option<[usize; 2]>,
    /// The place of each layer's colour and pbr picture in those arrays.
    pub places: [Option<[usize; 2]>; LAYERS],
}

/// The built materials an area draws, with their pictures.
#[derive(Default)]
pub struct AreaBuilt {
    pub materials: Vec<LoadedBuilt>,
    pub arrays: Vec<Arc<PictureArray>>,
}

impl Built {
    /// The picture files it names.
    pub fn pictures(&self) -> impl Iterator<Item = &PathBuf> {
        (self.close.iter().flatten()).flat_map(|close| [&close.picture, &close.pbr])
    }

    /// The size its pictures are drawn at: the largest one's.
    fn size(&self) -> Result<u32, String> {
        let mut size = 1;
        for path in self.pictures() {
            let (width, height) = image::image_dimensions(path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if width != height {
                return Err(format!(
                    "{}: a close-up picture must be square",
                    path.display()
                ));
            }
            size = size.max(width);
        }
        Ok(size)
    }
}

impl AreaBuilt {
    /// `entries` with their pictures. An array of `held` is used again when
    /// it would hold the same files, unchanged on disk. An entry whose
    /// pictures do not read is reported and left out.
    pub fn load(entries: Vec<Built>, held: Option<&AreaBuilt>) -> AreaBuilt {
        let mut plans: Vec<Plan> = Vec::new();
        let mut materials = Vec::new();
        for built in entries {
            let size = match built.size() {
                Ok(size) => size,
                Err(why) => {
                    warn!("built: `{}` is not drawn: {why}", built.name);
                    continue;
                }
            };
            let files = |of: fn(&CloseUp) -> &PathBuf| -> Vec<PictureStamp> {
                built
                    .close
                    .iter()
                    .flatten()
                    .map(|close| stamp(of(close)))
                    .collect()
            };
            let (colours, pbrs) = (files(|c| &c.picture), files(|c| &c.pbr));
            let mut material = LoadedBuilt {
                built,
                arrays: None,
                places: [None; LAYERS],
            };
            if !colours.is_empty() {
                let (colour, colour_places) = place(&mut plans, Kind::Colour, size, &colours);
                let (pbr, pbr_places) = place(&mut plans, Kind::Pbr, size, &pbrs);
                material.arrays = Some([colour, pbr]);
                let mut found = colour_places.into_iter().zip(pbr_places);
                for (place, close) in material.places.iter_mut().zip(&material.built.close) {
                    *place = close
                        .as_ref()
                        .and_then(|_| found.next())
                        .map(|(c, p)| [c, p]);
                }
            }
            materials.push(material);
        }
        let arrays: Vec<Arc<PictureArray>> = (plans.into_iter())
            .map(|(kind, size, pictures)| {
                let same = |old: &&Arc<PictureArray>| {
                    old.kind == kind && old.size == size && old.pictures == pictures
                };
                match held.and_then(|held| held.arrays.iter().find(same)) {
                    Some(old) => Arc::clone(old),
                    None => Arc::new(PictureArray::load(kind, size, pictures)),
                }
            })
            .collect();
        materials.retain(|m| {
            let why = m.arrays.and_then(|used| {
                (m.places.iter().flatten()).find_map(|places| {
                    (used.iter().zip(places)).find_map(|(&array, &place)| {
                        (arrays[array].failed.iter())
                            .find(|(at, _)| *at == place)
                            .map(|(_, why)| why)
                    })
                })
            });
            if let Some(why) = why {
                warn!("built: `{}` is not drawn: {why}", m.built.name);
            }
            why.is_none()
        });
        AreaBuilt { materials, arrays }
    }

    /// The numbers of the material `at`, in an area whose floor is loose
    /// sand (`sand`) or not.
    pub fn params(&self, at: usize, sand: bool) -> BuiltParams {
        let LoadedBuilt {
            built,
            arrays,
            places,
        } = &self.materials[at];
        let bounce = (built.bounce).unwrap_or(if sand { SAND_BOUNCE } else { [0.0; 3] });
        let mut params = BuiltParams {
            info: Vec4::new(0.0, built.fade_m[0], built.fade_m[1], built.reflect),
            bounce: Vec3::from_array(bounce).extend(built.sharpness),
            through: Vec3::from_array(built.through)
                .extend(f32::from(u8::from(built.through.iter().any(|v| *v > 0.0)))),
            ..default()
        };
        for (out, close) in params.close.iter_mut().zip(&built.close) {
            let own = close.as_ref().and_then(|close| close.edge);
            out.mean.w = own.unwrap_or(built.edge);
        }
        let Some([colours, pbrs]) = *arrays else {
            return params;
        };
        for (out, (close, place)) in params.close.iter_mut().zip(built.close.iter().zip(places)) {
            let (Some(close), Some([colour, pbr])) = (close, *place) else {
                continue;
            };
            let (mean, _) = self.arrays[colours].means[colour];
            let (_, rough) = self.arrays[pbrs].means[pbr];
            *out = CloseParams {
                look: Vec4::new(
                    1.0 / close.tile_m,
                    close.colour,
                    close.own_colour,
                    close.relief,
                ),
                more: Vec4::new(
                    close.roughness,
                    f32::from(u8::from(close.vary)),
                    rough,
                    close.metal,
                ),
                mean: Vec3::from_array(mean).extend(out.mean.w),
                place: UVec4::new(colour as u32 + 1, pbr as u32, 0, 0),
            };
        }
        params
    }

    /// The light that the area's skins throw on what lies below them: the mean
    /// `below` of the materials that the suns shine through. `None` without one.
    pub fn light_below(&self) -> Option<Vec4> {
        let skins = (self.materials.iter())
            .filter(|m| m.built.through.iter().any(|v| *v > 0.0))
            .map(|m| Vec4::from_array(m.built.below));
        let (sum, n) = skins.fold((Vec4::ZERO, 0.0), |(sum, n), below| (sum + below, n + 1.0));
        (n > 0.0).then(|| sum / n)
    }

    /// The material that takes over `texture`: the last that names it.
    pub fn material_of(&self, texture: Option<&str>) -> Option<usize> {
        let texture = texture?;
        (self.materials.iter()).rposition(|m| {
            m.built
                .textures
                .iter()
                .any(|t| t.eq_ignore_ascii_case(texture))
        })
    }

    /// How strongly the wind moves the cloth of `texture`, 0 for a texture
    /// that is no cloth of an entry with a `[built.wind]` table.
    pub fn wind_of(&self, texture: Option<&str>) -> f32 {
        self.material_of(texture)
            .map_or(0.0, |at| self.materials[at].built.wind)
    }

    /// The graphics memory of its close-up pictures.
    pub fn bytes(&self) -> u64 {
        self.arrays.iter().map(|array| array.bytes()).sum()
    }

    /// Says in the log how much memory the area's built materials take,
    /// with its `wear` maps' number and memory, and warns when it is more
    /// than `HEAVY_BYTES`. Every material is drawn all the same.
    pub fn report(&self, wear: (usize, u64)) {
        let megabytes = |bytes: u64| bytes as f64 / f64::from(1 << 20);
        let (maps, wear) = wear;
        let total = self.bytes() + wear;
        let text = format!(
            "built: {} materials take {:.1} MB of graphics memory: {} pictures of {:.1} MB, and {maps} wear maps of {:.1} MB",
            self.materials.len(),
            megabytes(total),
            self.arrays
                .iter()
                .map(|array| array.pictures())
                .sum::<usize>(),
            megabytes(self.bytes()),
            megabytes(wear),
        );
        if total > HEAVY_BYTES {
            warn!(
                "{text}. That is more than {:.0} MB. They are all drawn, but smaller or fewer pictures would fit more graphics cards",
                megabytes(HEAVY_BYTES)
            );
        } else {
            info!("{text}");
        }
    }

    /// What the spawn of the scene reads: each material's textures and wind.
    fn spawned(&self) -> Vec<(&[String], f32)> {
        self.materials
            .iter()
            .map(|m| (m.built.textures.as_slice(), m.built.wind))
            .collect()
    }
}

/// What the graphics card holds for one built material.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltPlace {
    /// Its numbers (`BuiltParams`).
    pub params: Handle<ShaderBuffer>,
    pub colour: Handle<Image>,
    pub pbr: Handle<Image>,
}

/// The place on the graphics card of each built material of the area drawn,
/// in the order of `AreaBuilt::materials`. The spawn of the scene makes them
/// (`renew`). They are freed once the next area's scene is spawned and no
/// mesh uses them.
#[derive(Resource, Default)]
pub struct BuiltPlaces {
    pub places: Vec<BuiltPlace>,
    /// The wear maps read again since the scene was spawned, by their key in
    /// the area's textures (`material_maps::companion_key`). None for a map
    /// whose files are gone.
    pub wear: BTreeMap<String, Option<Handle<Image>>>,
    arrays: Vec<(Arc<PictureArray>, Handle<Image>)>,
}

impl BuiltPlaces {
    /// Makes the places of `built`'s materials, in an area whose floor is
    /// loose sand (`sand`) or not. An array that is on the card already is
    /// kept, and so are the buffers of the numbers, which are written again.
    pub fn renew(
        &mut self,
        built: Option<&AreaBuilt>,
        sand: bool,
        images: &mut dyn Shelf<Image>,
        buffers: &mut dyn Shelf<ShaderBuffer>,
    ) {
        let Some(built) = built else {
            *self = BuiltPlaces::default();
            return;
        };
        self.arrays = (built.arrays.iter())
            .map(|array| {
                let held = self
                    .arrays
                    .iter()
                    .find(|(held, _)| Arc::ptr_eq(held, array));
                let handle = held.map_or_else(|| images.add(array.image()), |(_, h)| h.clone());
                (Arc::clone(array), handle)
            })
            .collect();
        let old = std::mem::take(&mut self.places);
        for (at, material) in built.materials.iter().enumerate() {
            let numbers = built.params(at, sand);
            let params = match old.get(at) {
                Some(place) => {
                    buffers.change(place.params.id(), &mut |buffer| {
                        crate::shader_data::set(buffer, &numbers);
                    });
                    place.params.clone()
                }
                None => buffers.add(crate::shader_data::buffer_of(&numbers)),
            };
            let [colour, pbr] = material.arrays.map_or([NO_PICTURES; 2], |used| {
                used.map(|array| self.arrays[array].1.clone())
            });
            self.places.push(BuiltPlace {
                params,
                colour,
                pbr,
            });
        }
    }
}

/// Whether the floor of `scene`'s area is loose sand.
pub fn sandy(scene: &crate::viewer::LoadedScene) -> bool {
    (scene.ground.as_ref()).is_some_and(|g| g.ground.sand_wind != [0.0; 2])
}

/// When a redo asks (`redo::AreaUploads`), reads the area's entries again,
/// and the pictures and wear maps whose files changed.
fn redo_built(
    (mut scenes, mut slots): (
        ResMut<crate::scene::ActiveScenes>,
        Option<ResMut<crate::vram_pool::StreamSlotAllocator>>,
    ),
    mut places: ResMut<BuiltPlaces>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    uploads: Res<crate::redo::AreaUploads>,
) {
    if !uploads.is_changed() || uploads.is_added() {
        return;
    }
    let pruned = (scenes.primary_entry()).is_some_and(|entry| entry.is_pruned());
    let Some(loaded) = scenes.bypass_change_detection().primary_mut() else {
        return;
    };
    let entries = match loaded.area_data.built() {
        Ok(entries) => entries,
        Err(why) => {
            warn!("built: {why}, so the built materials are kept as they were");
            return;
        }
    };
    let held = loaded.builds.shared::<AreaBuilt>();
    if entries.is_empty() && held.is_none() {
        return;
    }
    let fresh = Arc::new(AreaBuilt::load(entries, held.as_deref()));
    for key in crate::viewer::WearMaps::reload(loaded) {
        let map = loaded.textures.get(&key);
        let handle = map.map(|map| loaded.images.renew(&key, map, &mut images));
        info!(
            "built: the wear map {key} {}",
            if handle.is_some() {
                "is read again"
            } else {
                "is gone"
            }
        );
        places.wear.insert(key, handle);
    }
    fresh.report(crate::material_maps::wear_maps(&loaded.textures));
    let before = held.as_ref().map_or_else(Vec::new, |held| held.spawned());
    let respawn = before != fresh.spawned();
    if respawn && pruned {
        warn!(
            "built: the built materials are kept as they were, because the area's textures left main memory after they reached the graphics card. Load the area again to see the change, or make it in kjk Studio, which keeps the textures"
        );
        return;
    }
    places.renew(Some(&fresh), sandy(loaded), &mut *images, &mut *buffers);
    loaded.builds.insert(fresh);
    if respawn {
        scenes.respawn_primary(slots.as_deref_mut());
    }
}

/// What a mesh binds in place of what it does not have, and the redo of the
/// built materials.
pub struct SurfaceBuiltPlugin;

impl Plugin for SurfaceBuiltPlugin {
    fn build(&self, app: &mut App) {
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        let _ = images.insert(&NO_PICTURES, crate::ground::empty_surfaces());
        let _ = images.insert(&NO_WEAR, no_wear());
        let _ = (app.world_mut())
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &NO_PARAMS,
                crate::shader_data::buffer_of(&BuiltParams::default()),
            );
        app.init_resource::<BuiltPlaces>().add_systems(
            Update,
            redo_built
                .before(crate::scene::SceneSpawn)
                .run_if(crate::scene::has_primary_scene)
                .run_if(resource_exists::<crate::redo::AreaUploads>),
        );
    }
}

fn no_wear() -> Image {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    Image::new(
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        vec![0; 4],
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    )
}
