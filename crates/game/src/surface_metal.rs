//! Metal and cloth: the surface system's family for built things in the
//! room meshes, such as a vehicle's hull, its machinery and its canvas. A
//! `[[metal]]` entry of a surface file (`surface_walls`) takes over the room
//! faces of the textures it names. An area may hold up to `SLOTS` of them,
//! beside its one rock.
//!
//! The faces keep their own texture, which is the large painted picture, on
//! the mesh's own texture coordinates, with its companion maps. They are
//! drawn by the ordinary path of a texture with maps, so the large picture
//! and each of its maps may have a size of their own and may be stored
//! compressed (a TPC with DXT1 or DXT5). The entry adds up to three close-up
//! pictures that repeat every `tile_m` metres along the world's axes:
//!
//! - `paint`: the ordinary close-up, such as scratched paint or a weave.
//! - `steel`: shown where the large picture's `_rm` map is metal (green), so
//!   that chipped paint shows steel.
//! - `rust`: shown where the alpha of the large picture's `_n` map is under
//!   1. An `_n` map without alpha has no rust.
//!
//! The file, in `surface/<area>.materials.toml` or `surface/materials.toml`:
//!
//! ```toml
//! [[metal]]
//! name = "hull"
//! # The textures whose room faces it takes over.
//! textures = ["crawl_hull"]
//! # How much the close-up's height breaks up the edge of a chip or of a
//! # rust patch, from 0 (as soft as the large picture) to 1 (default 0.8).
//! edge = 0.8
//! # The distances in metres where the close-up starts to fade and where it
//! # is gone (default [18, 45]).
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
//! [metal.wind]
//! # The mesh's movements are multiplied by this (from 0 to 4, default 1).
//! strength = 1.0
//!
//! [metal.paint]
//! # Next to the file: its colour, and its height in alpha.
//! picture = "crawler/paint.png"
//! # Its normal's X and Y (OpenGL) in RG, its roughness in B and its
//! # occlusion in A.
//! pbr = "crawler/paint_pbr.png"
//! # The metres one repeat covers.
//! tile_m = 1.0
//! # How strongly its light and dark change the large picture's colour
//! # (default 1).
//! colour = 1.0
//! # How much its own colour takes the place of the large picture's
//! # (default 0).
//! own_colour = 0.0
//! # How strong its normal and its occlusion are (default 1).
//! relief = 1.0
//! # How strongly its roughness changes the large picture's (default 1).
//! roughness = 1.0
//! # Shift the repeats at random, so that they do not line up (default true).
//! vary = true
//!
//! [metal.steel]
//! # The same keys as `paint`.
//! [metal.rust]
//! # The same keys as `paint`.
//! ```
//!
//! A mod whose surface file holds `[[metal]]` entries alone leaves the rock
//! and the bark to the mods before it, and the entries of every mod are
//! drawn together. When two entries name one texture, the later mod's wins.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::asset::uuid::Uuid;
use bevy::prelude::*;
use bevy::render::render_resource::ShaderType;
use bevy::render::storage::ShaderBuffer;
use serde::Deserialize;

use crate::ground::Surfaces;
use crate::surface_walls::PictureStamp;

/// The most `[[metal]]` entries an area draws.
pub const SLOTS: usize = 8;

/// The light the Dune Sea's sand bounces onto its rock without a bake
/// (`ground_bounce` in `odyssey.wesl`).
const SAND_BOUNCE: [f32; 3] = [0.42, 0.27, 0.145];

const PARAMS_ID: u128 = 0x7c1d_9b52_3e84_4f60_a1c7_5d20_96be_0000;
const COLOUR_ID: u128 = 0x7c1d_9b52_3e84_4f60_a1c7_5d20_96be_0100;
const PBR_ID: u128 = 0x7c1d_9b52_3e84_4f60_a1c7_5d20_96be_0200;

/// The numbers of slot `slot` (`MetalParams`).
pub fn params_handle(slot: usize) -> Handle<ShaderBuffer> {
    Handle::from(Uuid::from_u128(PARAMS_ID + slot as u128))
}

/// The close-ups' colours of slot `slot`, with their heights in alpha.
pub fn colour_handle(slot: usize) -> Handle<Image> {
    Handle::from(Uuid::from_u128(COLOUR_ID + slot as u128))
}

/// The close-ups' normals, roughness and occlusion of slot `slot`.
pub fn pbr_handle(slot: usize) -> Handle<Image> {
    Handle::from(Uuid::from_u128(PBR_ID + slot as u128))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MetalToml {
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
    paint: Option<CloseToml>,
    #[serde(default)]
    steel: Option<CloseToml>,
    #[serde(default)]
    rust: Option<CloseToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindToml {
    #[serde(default = "one")]
    strength: f32,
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

/// One close-up of a metal.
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
}

/// A `[[metal]]` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Metal {
    pub name: String,
    /// The textures it takes over, in lower case.
    pub textures: Vec<String>,
    pub edge: f32,
    pub fade_m: [f32; 2],
    pub sharpness: f32,
    pub reflect: f32,
    pub bounce: Option<[f32; 3]>,
    /// How strongly the wind moves its cloth (`cloth_wind`). 0 without a
    /// `[metal.wind]` table.
    pub wind: f32,
    /// The paint's, the steel's and the rust's close-ups.
    pub close: [Option<CloseUp>; 3],
}

impl MetalToml {
    pub(crate) fn read(self, folder: &Path) -> Result<Metal, String> {
        let name = self.name;
        if self.textures.is_empty() {
            return Err(format!("metal `{name}`: `textures` names no texture"));
        }
        let [near, far] = self.fade_m;
        if !(near.is_finite() && far.is_finite() && near >= 0.0 && far > near) {
            return Err(format!(
                "metal `{name}`: `fade_m` is two distances, the second larger than the first"
            ));
        }
        if (self.bounce.iter().flatten()).any(|v| !v.is_finite() || *v < 0.0) {
            return Err(format!("metal `{name}`: `bounce` is three numbers of 0 or more"));
        }
        let wind = self.wind.map_or(0.0, |wind| wind.strength);
        if !(0.0..=4.0).contains(&wind) {
            return Err(format!("metal `{name}`: the wind's `strength` is from 0 to 4"));
        }
        let close = |kind: &str, close: Option<CloseToml>| -> Result<Option<CloseUp>, String> {
            let Some(c) = close else { return Ok(None) };
            if !(0.02..=50.0).contains(&c.tile_m) {
                return Err(format!("metal `{name}`: {kind}'s `tile_m` is from 0.02 to 50"));
            }
            Ok(Some(CloseUp {
                picture: folder.join(&c.picture),
                pbr: folder.join(&c.pbr),
                tile_m: c.tile_m,
                colour: c.colour.clamp(0.0, 4.0),
                own_colour: c.own_colour.clamp(0.0, 1.0),
                relief: c.relief.clamp(0.0, 4.0),
                roughness: c.roughness.clamp(0.0, 4.0),
                vary: c.vary,
            }))
        };
        let close = [
            close("paint", self.paint)?,
            close("steel", self.steel)?,
            close("rust", self.rust)?,
        ];
        Ok(Metal {
            textures: self.textures.iter().map(|t| t.to_ascii_lowercase()).collect(),
            edge: self.edge.clamp(0.0, 1.0),
            fade_m: self.fade_m,
            sharpness: self.sharpness.clamp(1.0, 32.0),
            reflect: self.reflect.clamp(0.0, 4.0),
            bounce: self.bounce,
            wind,
            close,
            name,
        })
    }
}

/// Whether the surface file `text` holds metals and neither a rock nor a
/// bark. It is read line by line, so that a file with a mistake in one of
/// its numbers still counts.
pub(crate) fn metals_alone(text: &str) -> bool {
    let has = |table: &str| text.lines().any(|line| line.trim_start().starts_with(table));
    has("[[metal]]") && !has("[[rock]]") && !has("[[bark]]")
}

/// One close-up as the shader reads it (`odyssey_metal.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct CloseParams {
    /// x: repeats to a metre. y: `colour`. z: `own_colour`. w: `relief`.
    pub look: Vec4,
    /// x: `roughness`. y: 1 with `vary`. z: the picture's mean roughness.
    /// w: its layer in the arrays plus 1, 0 without the close-up.
    pub more: Vec4,
    /// xyz: the picture's mean colour, linear.
    pub mean: Vec4,
}

/// A metal's numbers as the shader reads them (`odyssey_metal.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct MetalParams {
    /// x: `edge`. y, z: `fade_m`. w: `reflect`.
    pub info: Vec4,
    /// xyz: the bounced light, linear. w: `sharpness`.
    pub bounce: Vec4,
    pub close: [CloseParams; 3],
}

/// A picture's mean colour (linear) and mean roughness.
type Means = ([f32; 3], f32);

/// A metal with its pictures.
pub struct LoadedMetal {
    pub metal: Metal,
    pub surfaces: Arc<Surfaces>,
    means: [Means; 3],
    pictures: Vec<PictureStamp>,
}

/// The metals an area draws, by slot.
pub struct AreaMetals {
    pub metals: Vec<LoadedMetal>,
}

impl Metal {
    fn stamps(&self) -> Vec<PictureStamp> {
        self.pictures()
            .map(|path| {
                let meta = std::fs::metadata(path).ok();
                let stamp = meta.and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
                (path.clone(), stamp)
            })
            .collect()
    }

    /// The picture files it names.
    pub fn pictures(&self) -> impl Iterator<Item = &PathBuf> {
        (self.close.iter().flatten()).flat_map(|close| [&close.picture, &close.pbr])
    }
}

fn read_picture(path: &Path) -> Result<image::RgbaImage, String> {
    image::open(path)
        .map(|picture| picture.to_rgba8())
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn means(colour: &image::RgbaImage, pbr: &image::RgbaImage) -> Means {
    let linear: Vec<f64> = (0..256).map(|v| (f64::from(v) / 255.0).powf(2.2)).collect();
    let mut sum = [0.0f64; 3];
    for pixel in colour.pixels() {
        for (sum, value) in sum.iter_mut().zip(pixel.0) {
            *sum += linear[usize::from(value)];
        }
    }
    let count = f64::from(colour.width()) * f64::from(colour.height());
    let rough: u64 = pbr.pixels().map(|pixel| u64::from(pixel[2])).sum();
    let texels = f64::from(pbr.width()) * f64::from(pbr.height()) * 255.0;
    (
        sum.map(|sum| (sum / count.max(1.0)) as f32),
        (rough as f64 / texels.max(1.0)) as f32,
    )
}

impl LoadedMetal {
    /// `metal` with its close-up pictures. They share one texture array, so
    /// the smaller ones are brought to the size of the largest. The large
    /// picture is no part of it.
    fn load(metal: Metal) -> Result<LoadedMetal, String> {
        let pictures = metal.stamps();
        let read: Vec<Result<image::RgbaImage, String>> = std::thread::scope(|scope| {
            let threads: Vec<_> = (metal.pictures())
                .map(|path| scope.spawn(move || read_picture(path)))
                .collect();
            (threads.into_iter())
                .map(|thread| thread.join().expect("a picture thread panicked"))
                .collect()
        });
        let read = read.into_iter().collect::<Result<Vec<_>, String>>()?;
        if let Some((path, _)) = (metal.pictures().zip(&read))
            .find(|(_, picture)| picture.width() != picture.height())
        {
            return Err(format!("{}: a close-up picture must be square", path.display()));
        }
        let size = read.iter().map(image::RgbaImage::width).max().unwrap_or(1);
        let mut found = Vec::new();
        let (mut colours, mut pbrs) = (Vec::new(), Vec::new());
        let mut read = read.into_iter();
        while let (Some(colour), Some(pbr)) = (read.next(), read.next()) {
            found.push(means(&colour, &pbr));
            let fit = |picture: image::RgbaImage| {
                if picture.width() == size {
                    return picture;
                }
                let filter = image::imageops::FilterType::Triangle;
                image::imageops::resize(&picture, size, size, filter)
            };
            colours.push(Some(fit(colour)));
            pbrs.push(Some(fit(pbr)));
        }
        if colours.is_empty() {
            colours.push(None);
            pbrs.push(None);
        }
        let mut found = found.into_iter();
        let means = (metal.close.each_ref()).map(|close| {
            let read = close.as_ref().and_then(|_| found.next());
            read.unwrap_or(([0.0; 3], 0.0))
        });
        let mips = size.max(1).ilog2() + 1;
        let layers = colours.len() as u32;
        let (colour, pbr) = std::thread::scope(|scope| {
            let colour = scope.spawn(|| crate::ground::with_mips(colours, size, mips, [128; 4]));
            let pbr = crate::ground::with_mips(pbrs, size, mips, [128, 128, 224, 255]);
            (colour.join().expect("a mipmap thread panicked"), pbr)
        });
        Ok(LoadedMetal {
            metal,
            surfaces: Arc::new(Surfaces { size, mips, layers, colour, pbr }),
            means,
            pictures,
        })
    }

    /// Its numbers, in an area whose floor is loose sand (`sand`) or not.
    pub fn params(&self, sand: bool) -> MetalParams {
        let metal = &self.metal;
        let bounce = (metal.bounce).unwrap_or(if sand { SAND_BOUNCE } else { [0.0; 3] });
        let mut params = MetalParams {
            info: Vec4::new(metal.edge, metal.fade_m[0], metal.fade_m[1], metal.reflect),
            bounce: Vec3::from_array(bounce).extend(metal.sharpness),
            ..default()
        };
        let mut layer = 0.0;
        for (at, close) in metal.close.iter().enumerate() {
            let Some(close) = close else { continue };
            layer += 1.0;
            let (mean, rough) = self.means[at];
            params.close[at] = CloseParams {
                look: Vec4::new(1.0 / close.tile_m, close.colour, close.own_colour, close.relief),
                more: Vec4::new(close.roughness, f32::from(u8::from(close.vary)), rough, layer),
                mean: Vec3::from_array(mean).extend(0.0),
            };
        }
        params
    }
}

impl AreaMetals {
    /// `metals` with their pictures. The pictures of `held` are used again
    /// for an entry that names the same files, unchanged on disk. An entry
    /// whose pictures do not read is reported and left out.
    pub fn load(metals: Vec<Metal>, held: Option<&AreaMetals>) -> AreaMetals {
        if metals.len() > SLOTS {
            warn!(
                "metal: the area has {} metals, and only the first {SLOTS} are drawn",
                metals.len()
            );
        }
        let mut loaded = Vec::new();
        for metal in metals.into_iter().take(SLOTS) {
            let stamps = metal.stamps();
            let same = |old: &&LoadedMetal| {
                old.pictures == stamps
                    && (old.metal.close.iter().map(Option::is_some))
                        .eq(metal.close.iter().map(Option::is_some))
            };
            if let Some(old) = held.and_then(|held| held.metals.iter().find(same)) {
                loaded.push(LoadedMetal {
                    metal,
                    surfaces: Arc::clone(&old.surfaces),
                    means: old.means,
                    pictures: stamps,
                });
                continue;
            }
            let name = metal.name.clone();
            match LoadedMetal::load(metal) {
                Ok(metal) => {
                    info!(
                        "metal: `{name}` on {:?}, {} close-ups of {} by {}",
                        metal.metal.textures,
                        metal.metal.close.iter().flatten().count(),
                        metal.surfaces.size,
                        metal.surfaces.size
                    );
                    loaded.push(metal);
                }
                Err(why) => warn!("metal: `{name}` is not drawn: {why}"),
            }
        }
        AreaMetals { metals: loaded }
    }

    /// The slot of the metal that takes over `texture`: the last that names
    /// it.
    pub fn slot_of(&self, texture: Option<&str>) -> Option<usize> {
        let texture = texture?;
        (self.metals.iter())
            .rposition(|m| m.metal.textures.iter().any(|t| t.eq_ignore_ascii_case(texture)))
    }

    /// How strongly the wind moves the cloth of `texture`, 0 for a texture
    /// that is no cloth of an entry with a `[metal.wind]` table.
    pub fn wind_of(&self, texture: Option<&str>) -> f32 {
        self.slot_of(texture).map_or(0.0, |slot| self.metals[slot].metal.wind)
    }

    /// What the spawn of the scene reads: each slot's textures and wind.
    fn spawned(&self) -> Vec<(&[String], f32)> {
        self.metals.iter().map(|m| (m.metal.textures.as_slice(), m.metal.wind)).collect()
    }
}

/// Uploads the area's metals when the scene changes. When a redo asks
/// (`redo::AreaUploads`), it first reads their entries again, and the
/// pictures whose files changed.
fn update_metals(
    mut scene: ResMut<crate::scene::SceneContent>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut uploaded: Local<[crate::ground::Uploaded<Surfaces>; SLOTS]>,
    uploads: Option<Res<crate::redo::AreaUploads>>,
) {
    let asked = uploads.is_some_and(|uploads| uploads.is_changed() && !uploads.is_added());
    if !(scene.is_changed() || asked) {
        return;
    }
    let mut respawn = false;
    if asked {
        let loaded = &mut scene.bypass_change_detection().0;
        match loaded.area_data.metals() {
            Ok(metals) => {
                let held = loaded.builds.shared::<AreaMetals>();
                let fresh = AreaMetals::load(metals, held.as_deref());
                let before = held.as_ref().map_or_else(Vec::new, |held| held.spawned());
                respawn = before != fresh.spawned();
                loaded.builds.insert(Arc::new(fresh));
            }
            Err(why) => warn!("metal: {why}, so the metals are kept as they were"),
        }
    }
    let loaded = &scene.bypass_change_detection().0;
    let metals = loaded.builds.get::<AreaMetals>();
    let sand = (loaded.ground.as_ref()).is_some_and(|g| g.ground.sand_wind != [0.0; 2]);
    for (slot, uploaded) in uploaded.iter_mut().enumerate() {
        let metal = metals.and_then(|metals| metals.metals.get(slot));
        if uploaded.renew(metal.map(|m| &m.surfaces)) {
            let image = |data: fn(&Surfaces) -> &Vec<u8>| {
                metal.map_or_else(crate::ground::empty_surfaces, |m| {
                    m.surfaces.image(data(&m.surfaces))
                })
            };
            let _ = images.insert(&colour_handle(slot), image(|s| &s.colour));
            let _ = images.insert(&pbr_handle(slot), image(|s| &s.pbr));
        }
        let params = metal.map_or_else(MetalParams::default, |m| m.params(sand));
        if let Some(mut buffer) = buffers.get_mut(&params_handle(slot)) {
            crate::shader_data::set(&mut buffer, &params);
        }
    }
    if respawn {
        scene.set_changed();
    }
}

/// The metals' placeholders and their upload.
pub struct SurfaceMetalPlugin;

impl Plugin for SurfaceMetalPlugin {
    fn build(&self, app: &mut App) {
        for slot in 0..SLOTS {
            let mut images = app.world_mut().resource_mut::<Assets<Image>>();
            for handle in [colour_handle(slot), pbr_handle(slot)] {
                let _ = images.insert(&handle, crate::ground::empty_surfaces());
            }
            let _ = (app.world_mut())
                .resource_mut::<Assets<ShaderBuffer>>()
                .insert(
                    &params_handle(slot),
                    crate::shader_data::buffer_of(&MetalParams::default()),
                );
        }
        app.add_systems(
            Update,
            update_metals.run_if(resource_exists::<crate::scene::SceneContent>),
        );
    }
}
