//! Rock walls: the surface system's rock family on the room faces drawn
//! with some of KOTOR's cliff textures. A rock material takes over those
//! faces and is projected from the world's three axes, so the faces' own
//! UVs, which stretch KOTOR's small textures over metres of wall, are not
//! used.
//!
//! The materials are read from `surface/materials.toml` in the latest mod
//! folder that has one (`area_data`). The file is game-wide, the first part
//! of the material map that links KOTOR's textures to the surface families.
//! An area that uses none of its textures, a profile without the file, and
//! a run under Classic lighting draw KOTOR's walls exactly as before.
//!
//! The faces are drawn by the ground system's shader path (`ground`,
//! `GROUND_LAYERS`), with params of their own (`GroundParams::wall`), so
//! floors and walls share one engine.
//!
//! The file:
//!
//! ```toml
//! [[rock]]
//! name = "dxun_wet_rock"
//! # The KOTOR textures whose room faces it takes over.
//! textures = ["dxn_clif2", "dxn_clif3", "dxn_clif4"]
//! # Next to the file: its colour, and its height in alpha.
//! picture = "rock/dxun_wet_rock.png"
//! # Its normal's X and Y (OpenGL) in RG, its roughness in B and its
//! # occlusion in A, the same size as the picture.
//! pbr = "rock/dxun_wet_rock_pbr.png"
//! # The metres one repeat of the picture covers.
//! tile_m = 2.5
//! # How sharply the three projections part on a slanted face (default 4).
//! sharpness = 4.0
//! # How much the rock's height decides which projection shows where two
//! # meet (default 3).
//! height_blend = 3.0
//! # How much the colour and the roughness wander over tens of metres
//! # (default 0.25).
//! variation = 0.25
//! # Hex tiling, so the repeats do not line up (default true): the picture
//! # is cut into hexagons, each shifted and turned at random, up to `turn`
//! # of a full turn (0 to 1, default 1). A rock with layers that must keep
//! # their direction takes a small `turn`.
//! hex = true
//! turn = 1.0
//! # How many repeats of the picture a hexagon is across (default 1).
//! hex_size = 1.0
//! # Optional: a large picture, many metres to a repeat, that lays a cliff's
//! # big joints, ledges and stains over the rock. Its colour is light and
//! # dark around a mean of 0.5, which scales the rock's colour by up to
//! # `macro_colour` (default 0.6); its normal's tilt adds to the rock's by
//! # `macro_relief` (default 1). Packed like `picture` and `pbr`, the same
//! # size.
//! macro_picture = "rock/cliff_macro.png"
//! macro_pbr = "rock/cliff_macro_pbr.png"
//! macro_tile_m = 10.0
//! ```
//!
//! Only the first rock of the file is drawn for now.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use serde::Deserialize;

use crate::ground::{GroundParams, GroundView, Surfaces};

/// The rock's params, in `GroundParams`' layout (`wall.x` 1).
pub const WALL_PARAMS: Handle<ShaderBuffer> = uuid_handle!("4f8e2a1c-6b3d-4e7a-9c05-d2a18b7e6f31");
/// The rock's colour, with its height in alpha.
pub const WALL_SURFACES: Handle<Image> = uuid_handle!("5a9f3b2d-7c4e-4f8b-8d16-e3b29c8f7a42");
/// The rock's normal, roughness and occlusion.
pub const WALL_SURFACES_PBR: Handle<Image> = uuid_handle!("6b0a4c3e-8d5f-4a9c-9e27-f4c3ad907b53");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileToml {
    #[serde(default)]
    rock: Vec<RockToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RockToml {
    name: String,
    textures: Vec<String>,
    picture: String,
    pbr: String,
    tile_m: f32,
    #[serde(default = "default_sharpness")]
    sharpness: f32,
    #[serde(default = "default_height_blend")]
    height_blend: f32,
    #[serde(default = "default_variation")]
    variation: f32,
    #[serde(default = "default_hex")]
    hex: bool,
    #[serde(default = "default_hex_size")]
    hex_size: f32,
    #[serde(default)]
    macro_picture: Option<String>,
    #[serde(default)]
    macro_pbr: Option<String>,
    #[serde(default = "default_macro_tile")]
    macro_tile_m: f32,
    #[serde(default = "default_macro_colour")]
    macro_colour: f32,
    #[serde(default = "default_macro_relief")]
    macro_relief: f32,
    #[serde(default = "default_turn")]
    turn: f32,
}

fn default_hex() -> bool {
    true
}

fn default_turn() -> f32 {
    1.0
}

fn default_hex_size() -> f32 {
    1.0
}

fn default_macro_tile() -> f32 {
    10.0
}

fn default_macro_colour() -> f32 {
    0.6
}

fn default_macro_relief() -> f32 {
    1.0
}

fn default_sharpness() -> f32 {
    4.0
}

fn default_height_blend() -> f32 {
    3.0
}

fn default_variation() -> f32 {
    0.25
}

/// A rock material of the file.
#[derive(Clone, Debug)]
pub struct Rock {
    pub name: String,
    /// The KOTOR textures it takes over, in lower case.
    pub textures: Vec<String>,
    pub picture: PathBuf,
    pub pbr: PathBuf,
    pub tile_m: f32,
    pub sharpness: f32,
    pub height_blend: f32,
    pub variation: f32,
    /// Hex tiling: the picture cut into hexagons, each shifted and turned.
    pub hex: bool,
    /// How far a hexagon may turn, from 0 (not at all) to 1 (any angle).
    pub turn: f32,
    /// How many repeats of the picture a hexagon is across.
    pub hex_size: f32,
    /// The large picture laid over the rock, and its pbr picture.
    pub macro_picture: Option<PathBuf>,
    pub macro_pbr: Option<PathBuf>,
    pub macro_tile_m: f32,
    pub macro_colour: f32,
    pub macro_relief: f32,
}

/// The file of rock materials.
#[derive(Clone, Debug)]
pub struct Materials {
    pub file: PathBuf,
    pub rocks: Vec<Rock>,
}

/// The material file under the mod folder `root`.
pub(crate) fn file_of(root: &Path) -> Option<PathBuf> {
    Some(root.join("surface").join("materials.toml")).filter(|p| p.is_file())
}

impl Materials {
    pub fn read(file: &Path) -> Result<Materials, String> {
        let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
        Materials::parse(&text, file)
    }

    fn parse(text: &str, file: &Path) -> Result<Materials, String> {
        let parsed: FileToml = toml::from_str(text).map_err(|e| e.to_string())?;
        let folder = file.parent().unwrap_or(Path::new("."));
        let rocks = parsed
            .rock
            .into_iter()
            .map(|r| {
                if r.textures.is_empty() {
                    return Err(format!("rock `{}`: `textures` names no texture", r.name));
                }
                if !(0.1..=50.0).contains(&r.tile_m) {
                    return Err(format!("rock `{}`: `tile_m` is from 0.1 to 50", r.name));
                }
                Ok(Rock {
                    textures: r.textures.iter().map(|t| t.to_ascii_lowercase()).collect(),
                    picture: folder.join(&r.picture),
                    pbr: folder.join(&r.pbr),
                    tile_m: r.tile_m,
                    sharpness: r.sharpness.clamp(1.0, 32.0),
                    height_blend: r.height_blend.clamp(0.0, 16.0),
                    variation: r.variation.clamp(0.0, 1.0),
                    hex: r.hex,
                    turn: r.turn.clamp(0.0, 1.0),
                    hex_size: r.hex_size.clamp(0.1, 4.0),
                    macro_picture: r.macro_picture.as_deref().map(|p| folder.join(p)),
                    macro_pbr: r.macro_pbr.as_deref().map(|p| folder.join(p)),
                    macro_tile_m: r.macro_tile_m.clamp(1.0, 200.0),
                    macro_colour: r.macro_colour.clamp(0.0, 1.0),
                    macro_relief: r.macro_relief.clamp(0.0, 4.0),
                    name: r.name,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Materials {
            file: file.to_path_buf(),
            rocks,
        })
    }
}

/// The rock an area draws: its material and its pictures.
pub struct AreaWalls {
    pub rock: Rock,
    /// Whether the rock has its large picture (the second surface).
    pub has_macro: bool,
    pub surfaces: Surfaces,
}

impl AreaWalls {
    /// The first rock of `materials` with its pictures, when it has one
    /// and its pictures read.
    pub fn load(materials: &Materials) -> Result<Option<AreaWalls>, String> {
        let Some(rock) = materials.rocks.first() else {
            return Ok(None);
        };
        if materials.rocks.len() > 1 {
            bevy::log::warn!(
                "surface: {} has {} rocks; only the first, `{}`, is drawn for now",
                materials.file.display(),
                materials.rocks.len(),
                rock.name
            );
        }
        let read = |path: &PathBuf| {
            image::open(path)
                .map(|p| p.to_rgba8())
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        let colour = read(&rock.picture)?;
        let pbr = read(&rock.pbr)?;
        let big = match (&rock.macro_picture, &rock.macro_pbr) {
            (Some(c), Some(p)) => Some((read(c)?, read(p)?)),
            _ => None,
        };
        let size = colour.width();
        for p in [&colour, &pbr]
            .into_iter()
            .chain(big.iter().flat_map(|(c, p)| [c, p]))
        {
            if p.width() != size || p.height() != size {
                return Err(format!(
                    "rock `{}`: its pictures must be square and the same size",
                    rock.name
                ));
            }
        }
        let mips = size.max(1).ilog2() + 1;
        let layers = if big.is_some() { 2 } else { 1 };
        let (big_colour, big_pbr) = big.map_or((None, None), |(c, p)| (Some(c), Some(p)));
        Ok(Some(AreaWalls {
            rock: rock.clone(),
            has_macro: layers == 2,
            surfaces: Surfaces {
                size,
                mips,
                layers,
                colour: crate::ground::with_mips(
                    [Some(colour), big_colour]
                        .into_iter()
                        .take(layers as usize)
                        .collect(),
                    size,
                    mips,
                    [128; 4],
                ),
                pbr: crate::ground::with_mips(
                    [Some(pbr), big_pbr]
                        .into_iter()
                        .take(layers as usize)
                        .collect(),
                    size,
                    mips,
                    [128, 128, 224, 255],
                ),
            },
        }))
    }

    /// Its params. Of the ground's views only KOTOR's own texture
    /// (`GroundView::Kotor`) applies to walls; the others are the floor
    /// mask's.
    fn params(&self, view: GroundView) -> GroundParams {
        let view = if view == GroundView::Kotor {
            view
        } else {
            GroundView::Off
        };
        let mut params = GroundParams {
            info: Vec4::new(1.0, 1.0, view as u32 as f32, 1.0),
            blend: Vec4::new(0.0, 0.0, 1.0, 0.0),
            look: Vec4::new(0.0, 0.0, self.rock.variation, 0.0),
            cover: Vec4::new(-1.0, 0.0, 0.0, 1.0),
            wall: Vec4::new(
                1.0,
                self.rock.sharpness,
                self.rock.height_blend,
                if self.rock.hex { self.rock.turn } else { -1.0 },
            ),
            ..GroundParams::default()
        };
        params.tiles[0] = 1.0 / self.rock.tile_m;
        params.tiles[1] = 1.0 / self.rock.macro_tile_m;
        params.wall_macro = Vec4::new(
            if self.has_macro { 1.0 } else { 0.0 },
            self.rock.macro_colour,
            self.rock.macro_relief,
            self.rock.hex_size,
        );
        params
    }
}

/// Uploads the loaded area's rock pictures and params.
fn update_walls(
    scene: Res<crate::scene::SceneContent>,
    view: Res<GroundView>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    if !(scene.is_changed() || view.is_changed()) {
        return;
    }
    let walls: Option<&Arc<AreaWalls>> = scene.0.walls.as_ref();
    if scene.is_changed() {
        let colour = walls.map_or_else(crate::ground::empty_surfaces, |w| {
            w.surfaces.image(&w.surfaces.colour)
        });
        let pbr = walls.map_or_else(crate::ground::empty_surfaces, |w| {
            w.surfaces.image(&w.surfaces.pbr)
        });
        let _ = images.insert(&WALL_SURFACES, colour);
        let _ = images.insert(&WALL_SURFACES_PBR, pbr);
    }
    let params = walls.map_or_else(GroundParams::default, |w| w.params(*view));
    if let Some(mut buffer) = buffers.get_mut(&WALL_PARAMS) {
        crate::shader_data::set(&mut buffer, &params);
    }
}

/// The rock's placeholders and its upload.
pub struct SurfaceWallsPlugin;

impl Plugin for SurfaceWallsPlugin {
    fn build(&self, app: &mut App) {
        for handle in [&WALL_SURFACES, &WALL_SURFACES_PBR] {
            let _ = app
                .world_mut()
                .resource_mut::<Assets<Image>>()
                .insert(handle, crate::ground::empty_surfaces());
        }
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &WALL_PARAMS,
                crate::shader_data::buffer_of(&GroundParams::default()),
            );
        app.add_systems(
            Update,
            update_walls.run_if(resource_exists::<crate::scene::SceneContent>),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_rock() {
        let text = r#"
[[rock]]
name = "wet"
textures = ["DXN_CLIF3"]
picture = "rock/wet.png"
pbr = "rock/wet_pbr.png"
tile_m = 2.5
"#;
        let m = Materials::parse(text, Path::new("/mod/surface/materials.toml")).unwrap();
        assert_eq!(m.rocks[0].textures, ["dxn_clif3"]);
        assert_eq!(m.rocks[0].picture, Path::new("/mod/surface/rock/wet.png"));
        assert_eq!(m.rocks[0].sharpness, 4.0);
    }

    #[test]
    fn refuses_a_rock_without_textures() {
        let text =
            "[[rock]]\nname = \"x\"\ntextures = []\npicture = \"a\"\npbr = \"b\"\ntile_m = 2\n";
        assert!(Materials::parse(text, Path::new("m.toml")).is_err());
    }
}
