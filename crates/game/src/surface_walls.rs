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
//! # Optional: the meshes it leaves alone among those faces, by their node
//! # names, where `*` stands for any run of letters. KOTOR draws some tree
//! # trunks with a cliff texture; they keep their own look and shape.
//! except_meshes = ["*tree*"]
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
//! # Use the first mesh UVs for a baked macro atlas. This ignores macro_tile_m.
//! # A surface/<area>.materials.toml file overrides materials.toml in that mod.
//! macro_uv = false
//! # More large pictures, each a pair of colour and data like the two above.
//! # With `macro_uv`, a mesh whose first UV set lies in u 1 to 2 uses the
//! # first of these, in u 2 to 3 the second, and so on.
//! macro_pages = [["rock/arch.png", "rock/arch_pbr.png"]]
//! # How dark the stains are where rain has run down the steep faces for
//! # years, from 0 to 1 (default 0.6). The rock is wetted by the area's
//! # weather and its look file's `damp`, not by this file.
//! streaks = 0.6
//! # How much pale lichen crusts the drier rock, from 0 to 1 (default 0).
//! lichen = 0.5
//! # Optional: moss on ledges and on faces that look up, in clumps, packed
//! # like `picture` and `pbr` (the soil family's moss fits), with how much
//! # grows (0 to 2, default 0.6) and the metres a repeat covers.
//! moss_picture = "rock/moss.png"
//! moss_pbr = "rock/moss_pbr.png"
//! moss = 0.6
//! moss_tile_m = 1.5
//! # Optional: the floor's soil, packed like `picture` and `pbr` (the
//! # ground's soil fits), with the metres a repeat covers. It paints the
//! # pile of soil at the foot of the walls and the soil on their ledges;
//! # without it they take one flat soil colour.
//! soil_picture = "rock/soil.png"
//! soil_pbr = "rock/soil_pbr.png"
//! soil_tile_m = 2.5
//! # Optional: real relief (`wall_shape`). The walls' triangles are cut
//! # into pieces of `shape_step_m` metres and pushed into the rock by up to
//! # `shape_depth_m` metres (default 0, off), in bulges about `shape_size_m`
//! # across (default 3) and in layers `shape_layer_m` high (default 0.9).
//! # At the foot of the wall a small bank of soil rises `bank_height_m`
//! # metres high (default 0.26) and reaches `bank_width_m` metres out over
//! # the path (default 0.28); 0 turns the bank off.
//! shape_depth_m = 0.5
//! shape_size_m = 3.0
//! shape_layer_m = 0.9
//! shape_step_m = 0.2
//! bank_width_m = 0.28
//! bank_height_m = 0.26
//! # Break the bank into drifts and washed-out gaps (0 to 1).
//! bank_heaps = 0.0
//! ```
//!
//! Only the first rock of the file is drawn for now. The file may also hold
//! `[[built]]` entries (`surface_built`), and an area draws all of them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use serde::Deserialize;

use crate::ground::{GroundParams, GroundView, Surfaces};

/// What the head of `WALL_PARAMS` and all of `BARK_PARAMS` hold: the params in
/// `GroundParams`' layout (`wall.x` 1), then the area's colours
/// (`WallBuffer` in `odyssey_rock_wall.wesl`).
#[derive(Clone, Copy, Debug, Default, bevy::render::render_resource::ShaderType)]
pub(crate) struct WallHead {
    pub(crate) params: GroundParams,
    pub(crate) look: crate::shading_file::WallLook,
}

/// The rock's `WallHead`, and the roots' contact grid after it.
pub const WALL_PARAMS: Handle<ShaderBuffer> = uuid_handle!("4f8e2a1c-6b3d-4e7a-9c05-d2a18b7e6f31");
// The fragment stage already uses all 29 Metal buffers. Append the sparse
// contact grid after WallHead instead. Keep the GPU allocation stable
// across plant reloads so existing room bind groups remain valid.
pub const WALL_ROOT_WORDS: usize = 1 << 21;

pub fn upload_root_contacts(buffers: &mut Assets<ShaderBuffer>, contacts: &[u32]) {
    if let Some(mut buffer) = buffers.get_mut(&WALL_PARAMS) {
        let header = crate::shader_data::encoded(&WallHead::default()).len();
        let mut bytes = crate::shader_data::bytes(&buffer).expect("wall params")[..header].to_vec();
        if contacts.is_empty() {
            bytes.extend_from_slice(&0u32.to_le_bytes());
        } else {
            bytes.extend(contacts.iter().flat_map(|x| x.to_le_bytes()));
        }
        let _ = crate::shader_data::replace_bytes(&mut buffer, bytes);
        buffer.resize_buffer((header + WALL_ROOT_WORDS * 4) as u64);
    }
}

/// The rock's colour, with its height in alpha.
pub const WALL_SURFACES: Handle<Image> = uuid_handle!("5a9f3b2d-7c4e-4f8b-8d16-e3b29c8f7a42");
/// The rock's normal, roughness and occlusion.
pub const WALL_SURFACES_PBR: Handle<Image> = uuid_handle!("6b0a4c3e-8d5f-4a9c-9e27-f4c3ad907b53");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileToml {
    #[serde(default)]
    rock: Vec<RockToml>,
    #[serde(default)]
    bark: Vec<crate::surface_bark::BarkToml>,
    #[serde(default)]
    built: Vec<crate::surface_built::BuiltToml>,
    /// The older name of `built`.
    #[serde(default)]
    metal: Vec<crate::surface_built::BuiltToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RockToml {
    name: String,
    textures: Vec<String>,
    #[serde(default)]
    except_meshes: Vec<String>,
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
    #[serde(default)]
    macro_uv: bool,
    #[serde(default)]
    macro_pages: Vec<[String; 2]>,
    #[serde(default = "default_macro_relief")]
    macro_relief: f32,
    #[serde(default = "default_turn")]
    turn: f32,
    /// No longer read: the area's weather and its look file's `damp` wet
    /// the rock. Still accepted, so an older file is not refused.
    #[serde(default)]
    wet: Option<f32>,
    #[serde(default = "default_streaks")]
    streaks: f32,
    #[serde(default)]
    lichen: f32,
    #[serde(default)]
    moss_picture: Option<String>,
    #[serde(default)]
    moss_pbr: Option<String>,
    #[serde(default = "default_moss")]
    moss: f32,
    #[serde(default = "default_moss_tile")]
    moss_tile_m: f32,
    #[serde(default)]
    soil_picture: Option<String>,
    #[serde(default)]
    soil_pbr: Option<String>,
    #[serde(default = "default_soil_tile")]
    soil_tile_m: f32,
    #[serde(default)]
    shape_depth_m: f32,
    #[serde(default = "default_shape_size")]
    shape_size_m: f32,
    #[serde(default = "default_shape_layer")]
    shape_layer_m: f32,
    #[serde(default = "default_shape_step")]
    shape_step_m: f32,
    #[serde(default = "default_bank_width")]
    bank_width_m: f32,
    #[serde(default = "default_bank_height")]
    bank_height_m: f32,
    #[serde(default)]
    bank_heaps: f32,
}

fn default_soil_tile() -> f32 {
    2.5
}

fn default_shape_size() -> f32 {
    3.0
}

fn default_shape_layer() -> f32 {
    0.9
}

fn default_shape_step() -> f32 {
    0.2
}

fn default_bank_width() -> f32 {
    crate::wall_shape::SOIL_OUT_M
}

fn default_bank_height() -> f32 {
    crate::wall_shape::SOIL_HEIGHT_M
}

fn default_streaks() -> f32 {
    0.6
}

fn default_moss() -> f32 {
    0.6
}

fn default_moss_tile() -> f32 {
    1.5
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
    /// The node names of the meshes among those it leaves alone, in lower
    /// case, `*` standing for any run of letters (`except_meshes`).
    pub except: Vec<String>,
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
    /// Sample the large picture on the mesh UVs instead of projecting it.
    pub macro_uv: bool,
    /// More large pictures and their pbr pictures, chosen by the whole part
    /// of the mesh UV's u.
    pub macro_pages: Vec<[PathBuf; 2]>,
    pub macro_relief: f32,
    /// How dark the stains are where rain has run down, and how much
    /// lichen crusts the drier rock, from 0 to 1.
    pub streaks: f32,
    pub lichen: f32,
    /// Moss on its ledges: its pictures, how much grows, and the metres
    /// one repeat covers.
    pub moss_picture: Option<PathBuf>,
    pub moss_pbr: Option<PathBuf>,
    pub moss: f32,
    pub moss_tile_m: f32,
    /// The floor's soil, for the foot of the walls and their ledges, and
    /// the metres one repeat covers.
    pub soil_picture: Option<PathBuf>,
    pub soil_pbr: Option<PathBuf>,
    pub soil_tile_m: f32,
    /// Real relief (`wall_shape`): how deep the walls are pushed in, the
    /// size of the bulges, the height of the layers and the size of the
    /// pieces the triangles are cut into, in metres. A depth of 0 leaves
    /// the walls flat.
    pub shape_depth_m: f32,
    pub shape_size_m: f32,
    pub shape_layer_m: f32,
    pub shape_step_m: f32,
    /// The soil bank at the foot of the walls: its average outward reach
    /// and height in metres (0 turns the bank off).
    pub bank_width_m: f32,
    pub bank_height_m: f32,
    pub bank_heaps: f32,
}

/// Whether the node name `node` matches one of `except`'s patterns (lower
/// case, `*` standing for any run of letters): a mesh the rock leaves alone.
pub fn excepted(except: &[String], node: &str) -> bool {
    let node = node.to_ascii_lowercase();
    except.iter().any(|pattern| glob_matches(pattern, &node))
}

fn glob_matches(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

/// Whether a room mesh with `texture` and the node name `node` is a rock
/// wall of the rock with `textures` and `except`.
pub fn takes(textures: &[String], except: &[String], texture: Option<&str>, node: &str) -> bool {
    texture.is_some_and(|t| textures.iter().any(|w| w.eq_ignore_ascii_case(t)))
        && !excepted(except, node)
}

/// The file of rock materials.
#[derive(Clone, Debug)]
pub struct Materials {
    pub file: PathBuf,
    pub rocks: Vec<Rock>,
    /// Its barks (`surface_bark`).
    pub barks: Vec<crate::surface_bark::Bark>,
    /// Its built materials (`surface_built`), those named `[[metal]]` first.
    pub built: Vec<crate::surface_built::Built>,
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

    #[doc(hidden)]
    pub fn parse(text: &str, file: &Path) -> Result<Materials, String> {
        let parsed: FileToml = toml::from_str(text).map_err(|e| e.to_string())?;
        let folder = file.parent().unwrap_or(Path::new("."));
        let rocks = parsed
            .rock
            .into_iter()
            .map(|r| {
                if r.wet.is_some() {
                    bevy::log::warn!(
                        "rock `{}`: `wet` is no longer read. The area's weather and its look file's `damp` wet the rock",
                        r.name
                    );
                }
                if r.textures.is_empty() {
                    return Err(format!("rock `{}`: `textures` names no texture", r.name));
                }
                if !(0.1..=50.0).contains(&r.tile_m) {
                    return Err(format!("rock `{}`: `tile_m` is from 0.1 to 50", r.name));
                }
                Ok(Rock {
                    textures: r.textures.iter().map(|t| t.to_ascii_lowercase()).collect(),
                    except: r.except_meshes.iter().map(|t| t.to_ascii_lowercase()).collect(),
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
                    macro_uv: r.macro_uv,
                    macro_pages: (r.macro_pages.iter())
                        .map(|pair| pair.each_ref().map(|p| folder.join(p)))
                        .collect(),
                    macro_colour: r.macro_colour.clamp(0.0, 1.0),
                    macro_relief: r.macro_relief.clamp(0.0, 4.0),
                    streaks: r.streaks.clamp(0.0, 1.0),
                    lichen: r.lichen.clamp(0.0, 1.0),
                    moss_picture: r.moss_picture.as_deref().map(|p| folder.join(p)),
                    moss_pbr: r.moss_pbr.as_deref().map(|p| folder.join(p)),
                    moss: r.moss.clamp(0.0, 2.0),
                    moss_tile_m: r.moss_tile_m.clamp(0.1, 50.0),
                    soil_picture: r.soil_picture.as_deref().map(|p| folder.join(p)),
                    soil_pbr: r.soil_pbr.as_deref().map(|p| folder.join(p)),
                    soil_tile_m: r.soil_tile_m.clamp(0.1, 50.0),
                    shape_depth_m: r.shape_depth_m.clamp(0.0, 3.0),
                    shape_size_m: r.shape_size_m.clamp(0.5, 50.0),
                    shape_layer_m: r.shape_layer_m.clamp(0.1, 10.0),
                    shape_step_m: r.shape_step_m.clamp(0.05, 2.0),
                    bank_width_m: r.bank_width_m.clamp(0.0, 2.0),
                    bank_height_m: r.bank_height_m.clamp(0.0, 2.0),
                    bank_heaps: r.bank_heaps.clamp(0.0, 1.0),
                    name: r.name,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let barks = parsed
            .bark
            .into_iter()
            .map(|b| b.read(folder))
            .collect::<Result<Vec<_>, String>>()?;
        let built = (parsed.metal.into_iter().chain(parsed.built))
            .map(|m| m.read(folder))
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Materials {
            file: file.to_path_buf(),
            rocks,
            barks,
            built,
        })
    }
}

/// The rock an area draws: its material and its pictures.
#[derive(Clone)]
pub struct AreaWalls {
    pub rock: Rock,
    /// Whether the rock has its large picture (the second surface).
    pub has_macro: bool,
    /// Which surface the moss is, when the rock has moss.
    pub moss_layer: Option<u32>,
    /// Which surface the soil is, when the rock has it.
    pub soil_layer: Option<u32>,
    /// The array layer of the first of the rock's `macro_pages`.
    pub pages_layer: Option<u32>,
    /// Shared, so new shapes or numbers (`redo`) keep the pictures.
    pub surfaces: Arc<Surfaces>,
    /// The pictures' files as they were read (`picture_stamps`).
    pub pictures: Vec<PictureStamp>,
    /// The walls' shapes from the area's bake (`wall_bake`), when the rock
    /// asks for shaping. The scene loader fills it in.
    pub shapes: Option<std::sync::Arc<crate::wall_bake::WallShapes>>,
    /// The glow that lights the floors the ground covers, when they have
    /// no baked light of their own, as in `402dxn`'s corridor
    /// (`wall_bake::floor_glow`). The soil bank at the walls' foot is then
    /// lit by that glow, as those floors are, not by the walls' baked
    /// light. The scene loader fills it in.
    pub floor_glow: Option<[f32; 3]>,
    /// The colours of the rock and the bark in this area (`shading_file`).
    pub look: crate::shading_file::WallLook,
    /// The area's bark (`surface_bark`), loaded with the rock, when the
    /// file has one and its pictures read.
    pub bark: Option<Arc<crate::surface_bark::AreaBark>>,
}

/// A picture file of a rock, with its size and time when it reads.
pub type PictureStamp = (PathBuf, Option<(u64, std::time::SystemTime)>);

/// The picture files `rock` names, each with its size and time.
pub fn picture_stamps(rock: &Rock) -> Vec<PictureStamp> {
    let optional = [
        &rock.macro_picture,
        &rock.macro_pbr,
        &rock.moss_picture,
        &rock.moss_pbr,
        &rock.soil_picture,
        &rock.soil_pbr,
    ];
    [&rock.picture, &rock.pbr]
        .into_iter()
        .chain(optional.into_iter().flatten())
        .chain(rock.macro_pages.iter().flatten())
        .map(|path| {
            let meta = std::fs::metadata(path).ok();
            let stamp = meta.and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
            (path.clone(), stamp)
        })
        .collect()
}

impl AreaWalls {
    /// These walls with `rock`'s numbers, when `rock` names the same
    /// picture files as these walls were read from, unchanged on disk. None
    /// when its pictures must be read again (`load`).
    pub fn with_rock(&self, rock: Rock) -> Option<AreaWalls> {
        if picture_stamps(&rock) != self.pictures {
            return None;
        }
        Some(AreaWalls {
            rock,
            ..self.clone()
        })
    }

    /// These walls with `bark`'s numbers, when the bark is the same picture
    /// files as before, unchanged on disk, or there was and is no bark.
    pub fn with_bark(&self, bark: Option<crate::surface_bark::Bark>) -> Option<AreaWalls> {
        let bark = match (&self.bark, bark) {
            (None, None) => None,
            (Some(held), Some(bark)) => Some(Arc::new(held.with_bark(bark)?)),
            _ => return None,
        };
        Some(AreaWalls {
            bark,
            ..self.clone()
        })
    }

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
        let mut walls = AreaWalls::load_rock(rock)?;
        if let Some(bark) = materials.barks.first() {
            if materials.barks.len() > 1 {
                bevy::log::warn!(
                    "surface: {} has {} barks; only the first, `{}`, is drawn for now",
                    materials.file.display(),
                    materials.barks.len(),
                    bark.rock.name
                );
            }
            match crate::surface_bark::AreaBark::load(bark) {
                Ok(bark) => walls.bark = Some(Arc::new(bark)),
                Err(why) => {
                    bevy::log::warn!("surface: bark `{}` is not drawn: {why}", bark.rock.name)
                }
            }
        }
        Ok(Some(walls))
    }

    /// `rock` with its pictures, when they read.
    pub fn load_rock(rock: &Rock) -> Result<AreaWalls, String> {
        let pictures = picture_stamps(rock);
        let read = |path: &PathBuf| {
            image::open(path)
                .map(|p| p.to_rgba8())
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        let colour = read(&rock.picture)?;
        let size = colour.width();
        if colour.height() != size {
            return Err(format!("rock `{}`: its picture must be square", rock.name));
        }
        // Every other picture is brought to the rock's size, so all of them
        // share one texture array.
        let fit = |p: image::RgbaImage| {
            if p.width() == size && p.height() == size {
                p
            } else {
                image::imageops::resize(&p, size, size, image::imageops::FilterType::Triangle)
            }
        };
        // The other pictures in pairs of colour and data, in the array's
        // order: the rock's data, then the macro, moss and soil layers that
        // the rock has. Each is read and fitted on a thread of its own.
        let mut paths: Vec<&PathBuf> = vec![&rock.pbr];
        let mut layers_of = [None; 3];
        let pairs = [
            (&rock.macro_picture, &rock.macro_pbr),
            (&rock.moss_picture, &rock.moss_pbr),
            (&rock.soil_picture, &rock.soil_pbr),
        ];
        for (layer, pair) in layers_of.iter_mut().zip(pairs) {
            if let (Some(c), Some(p)) = pair {
                paths.extend([c, p]);
                *layer = Some(paths.len() as u32 / 2);
            }
        }
        // The further macro pages come last, one layer each.
        let pages_layer = (layers_of[0].is_some() && !rock.macro_pages.is_empty()).then(|| {
            let first = paths.len() as u32 / 2 + 1;
            paths.extend(rock.macro_pages.iter().flatten());
            first
        });
        let [macro_layer, moss_layer, soil_layer] = layers_of;
        let read_and_fit = |path: &PathBuf| read(path).map(fit);
        let others: Vec<Result<image::RgbaImage, String>> = std::thread::scope(|scope| {
            let threads: Vec<_> = paths
                .iter()
                .map(|path| scope.spawn(move || read_and_fit(path)))
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().expect("a picture thread panicked"))
                .collect()
        });
        let mut others = others.into_iter();
        let mut colours = vec![Some(colour)];
        let mut pbrs = vec![Some(others.next().expect("the rock's data")?)];
        while let (Some(c), Some(p)) = (others.next(), others.next()) {
            colours.push(Some(c?));
            pbrs.push(Some(p?));
        }
        let mips = size.max(1).ilog2() + 1;
        let layers = colours.len() as u32;
        let (colour, pbr) = std::thread::scope(|scope| {
            let colour = scope.spawn(|| crate::ground::with_mips(colours, size, mips, [128; 4]));
            let pbr = crate::ground::with_mips(pbrs, size, mips, [128, 128, 224, 255]);
            (colour.join().expect("a mipmap thread panicked"), pbr)
        });
        Ok(AreaWalls {
            rock: rock.clone(),
            has_macro: macro_layer.is_some(),
            moss_layer,
            soil_layer,
            pages_layer,
            surfaces: Arc::new(Surfaces {
                size,
                mips,
                layers,
                colour,
                pbr,
            }),
            pictures,
            shapes: None,
            floor_glow: None,
            look: crate::shading_file::WallLook::default(),
            bark: None,
        })
    }

    /// Its params. Of the ground's views only KOTOR's own texture
    /// (`GroundView::Kotor`) applies to walls; the others are the floor
    /// mask's.
    pub(crate) fn params(&self, view: GroundView) -> GroundParams {
        let view = if view == GroundView::Kotor {
            view
        } else {
            GroundView::Off
        };
        let mut params = GroundParams {
            info: Vec4::new(1.0, 1.0, view as u32 as f32, 1.0),
            // Wall-only X controls loose debris on the heaped soil.
            blend: Vec4::new(self.rock.bank_heaps, 0.0, 1.0, 0.0),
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
        params.look.x = if self.rock.macro_uv { 1.0 } else { 0.0 };
        params.look.y = self.pages_layer.unwrap_or(0) as f32;
        params.tiles[0] = 1.0 / self.rock.tile_m;
        params.tiles[1] = 1.0 / self.rock.macro_tile_m;
        params.tiles[2] = 1.0 / self.rock.moss_tile_m;
        // Two values the walls do not otherwise use carry the soil: its
        // repeat, and its surface plus one (0 when the rock has none).
        params.tiles[3] = 1.0 / self.rock.soil_tile_m;
        params.look.w = self.soil_layer.map_or(0.0, |layer| layer as f32 + 1.0);
        // The cover's look, which walls have no use for, carries the
        // floors' glow (`floor_glow`), with 1 in w when there is one.
        params.cover_look = self
            .floor_glow
            .map_or(Vec4::ZERO, |[r, g, b]| Vec4::new(r, g, b, 1.0));
        params.wall_wet = Vec4::new(
            self.rock.lichen,
            self.rock.streaks,
            if self.moss_layer.is_some() {
                self.rock.moss
            } else {
                0.0
            },
            self.moss_layer.unwrap_or(0) as f32,
        );
        params.wall_macro = Vec4::new(
            if self.has_macro { 1.0 } else { 0.0 },
            self.rock.macro_colour,
            self.rock.macro_relief,
            self.rock.hex_size,
        );
        params
    }
}

/// Uploads the loaded area's rock pictures and params, when the scene
/// changes, when a redo asks (`redo::AreaUploads`), and the params again
/// when the view changes.
fn update_walls(
    primary: crate::scene::PrimaryScene,
    view: Res<GroundView>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut uploaded: Local<crate::ground::Uploaded<Surfaces>>,
    uploads: Option<Res<crate::redo::AreaUploads>>,
) {
    let Some(scene) = primary.get() else { return };
    let again = primary.is_changed() || uploads.is_some_and(|uploads| uploads.is_changed());
    if !(again || view.is_changed()) {
        return;
    }
    let walls: Option<&Arc<AreaWalls>> = scene.walls.as_ref();
    if again && uploaded.renew(walls.map(|w| &w.surfaces)) {
        let colour = walls.map_or_else(crate::ground::empty_surfaces, |w| {
            w.surfaces.image(&w.surfaces.colour)
        });
        let pbr = walls.map_or_else(crate::ground::empty_surfaces, |w| {
            w.surfaces.image(&w.surfaces.pbr)
        });
        crate::video_memory::replace_shared(&mut images, &WALL_SURFACES, colour);
        crate::video_memory::replace_shared(&mut images, &WALL_SURFACES_PBR, pbr);
    }
    let params = walls.map_or_else(WallHead::default, |w| WallHead {
        params: w.params(*view),
        look: w.look,
    });
    if let Some(mut buffer) = buffers.get_mut(&WALL_PARAMS) {
        let bytes = crate::shader_data::encoded(&params);
        buffer.cast_slice_mut::<u8>().expect("wall params")[..bytes.len()].copy_from_slice(&bytes);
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
                crate::shader_data::buffer_of(&WallHead::default()),
            );
        upload_root_contacts(&mut app.world_mut().resource_mut::<Assets<ShaderBuffer>>(), &[]);
        app.add_systems(
            Update,
            update_walls.run_if(crate::scene::has_primary_scene),
        );
    }
}
