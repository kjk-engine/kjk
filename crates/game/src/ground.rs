//! An area's ground: layers of soil, moss and litter that take over the
//! floor faces drawn with some of KOTOR's textures, placed by rules over
//! the same measures as the flora (`grass_blades::FieldMap`).
//!
//! The ground is read from `ground/<area>.toml` in the latest mod folder
//! that has one (`area_data`). An area without that file, or a run under
//! Classic lighting, draws its floors as kjk main draws them.
//!
//! When the area loads, the rules are worked out on a grid over the
//! walkmesh, the mask (`GroundMask`): one weight per layer in each cell.
//! The grid also covers the faces drawn with the file's textures that
//! nobody walks on, such as backdrop dunes, so the ground is one from the
//! feet to the horizon. There the measures are worked out from the drawn
//! face, and those that need the walkmesh read their far value: `track` 12
//! and `across` 1. The prints, the step sounds and the ground query stay on
//! the walkable cells (`GroundMask::walkable`).
//! The room shader reads it under `GROUND_LAYERS`, at each pixel's place
//! seen from above. A layer can also grow only in shade, which the shader
//! reads from the room's own lightmap at that pixel (`Layer::shade`).
//!
//! The file:
//!
//! ```toml
//! # The KOTOR textures whose floor faces the ground takes over.
//! textures = ["dxn_grs6", "dxn_dirt2"]
//! # The side of the mask's cells, in metres.
//! cell_m = 0.5
//! # Values defined from the measures, as in a flora file.
//! vars = ["worn = 1 - smooth(0.4, 1.2, track)"]
//!
//! [[layers]]
//! name = "track"
//! # A surface blends with the others by height; a cover lies on top.
//! kind = "surface"
//! # Its colour in the map view (`GroundView::Masks`).
//! map = [0.93, 0.9, 0.8]
//! when = "1.2 * worn"
//! # Optional: it grows only where the lightmap is darker than this, fully
//! # under the first value and not at all over the second (0 to 1).
//! shade = [0.15, 0.3]
//! # A surface's picture, next to the file: its colour, and its height in
//! # alpha. Every surface's picture has the same square size.
//! picture = "402dxn/track.png"
//! # Its normal's X and Y (OpenGL) in RG, its roughness in B and its
//! # occlusion in A, the same size as the picture.
//! pbr = "402dxn/track_pbr.png"
//! # The metres one repeat of the picture covers.
//! tile_m = 2.5
//! # Optional: hex tiling, so the repeats do not line up, with hexagons this
//! # many repeats of the picture across. The file's `hex_turn` (default 1)
//! # says how far each hexagon may turn, as a share of a full turn, and
//! # `hex_contrast` (default 4) how sharply the higher picture wins where
//! # hexagons meet. A layer's own `hex_turn` wins over the file's.
//! hex = 0.5
//! # Optional: the metres of the relief range (`relief_m`) its picture's
//! # height uses, from the bottom of the range. The rest of the range is
//! # room above the layer's highest grains, where a print's rim can rise
//! # (`relief_m` by default, the whole range).
//! height_m = 0.02
//! ```
//!
//! Where the surfaces meet, the one standing higher wins: each surface's
//! weight plus its height times `blend_depth` (default 0.6), and the
//! surfaces within `blend_soft` (default 0.15) of the highest are mixed.
//! Their heights also sink the pixels by parallax, up to `relief_m`
//! (default 0.04) under the face, within 16 m of the camera. The relief
//! casts its own shadows away from the main light, as dark as `shadow`
//! (0.8). Its hollows are darker by `cavity` (0.4) and wet and glossy by
//! `wet_hollows` (0.5). The colour and the roughness wander by `variation`
//! (0.12) over tens of metres: over patches of `variation_m` (9) metres,
//! with the roughness wandering by `variation_rough` (0.4 times
//! `variation`). A second, larger wander of the colour is off by default:
//! `variation_large` sets how much the colour wanders over patches of
//! `variation_large_m` (60) metres, for ground seen across hundreds of
//! metres. `far_fade` (0) flattens the relief from the first distance of
//! `far_fade_m` (6 and 15 m) to the second.
//!
//! A cover layer's pieces, such as dead leaves, are drawn from pictures
//! rendered at a few levels, each showing the pieces that fell first:
//!
//! ```toml
//! picture = "402dxn/leaves_{tile}_{level}.png"
//! # The normal's X and Y in RG, the height in B, each piece's rank in A.
//! pbr = "402dxn/leaves_{tile}_{level}_data.png"
//! levels = [6, 15, 35, 100]
//! # A second tile is turned 30 degrees and shifted, to hide the repeats.
//! tiles = ["a", "b"]
//! tile_m = 1.5
//! roughness = 0.6
//! # The height in metres the data's blue stands for at 1.
//! height_m = 0.08
//! ```
//!
//! A surface layer can take its picture and its other keys from the
//! game-wide floor material table instead (`surface_ground`):
//!
//! ```toml
//! [[layers]]
//! name = "sand"
//! kind = "surface"
//! material = "dune-sand"
//! map = [0.9, 0.8, 0.5]
//! when = "1"
//! ```
//!
//! Any key of the material may be repeated in the layer, and the layer's
//! value wins. A layer also takes the material's `soft`, `loose`, `dust`, `sound`
//! and `print` (the look of a boot's print in it, `mud` by default), or
//! gives its own.
//!
//! A file has at most `MAX_LAYERS` layers. The measure `light` is 1 in the
//! mask: shade comes from the lightmap in the shader instead. The ground
//! has one measure of its own, `plants`: the distance in metres to the
//! nearest plant of the flora above its first layer, up to `PLANTS_FAR_M`.
//!
//! A file may also define the green edge, the band where moss and low
//! plants grow over the bare mud, as one measure from 0 on the bare mud to
//! 1 where the ground is fully green (`Green`):
//!
//! ```toml
//! green = "smooth(0.7, 1.6, track + 0.5 * drift(1.5, 7))"
//! ```
//!
//! The vars and the layers read it as `green`, and so does the area's flora
//! file (`flora::Flora::green`), so the surfaces and the plants follow the
//! same line. It reads only the measures and the noises, not `light`,
//! `plants` or the vars, because the flora chooses its plants before the
//! ground knows where they stand, and ranks its light another way.
//!
//! A file may name a map of the distances to lines that covers the whole
//! area (`line_map`). The ground draws a long crack along each line, which
//! no tiled picture can hold, and may colour and lift the ground beside it:
//!
//! ```toml
//! [line_map]
//! picture = "lines.png"
//! corner = [100, 40]
//! size_m = [162, 165]
//! reach_m = 0.32
//! far_m = 2.55
//! width_m = 0.045
//! depth = 0.5
//! fill = 0.4
//! floor = [0.17, 0.11, 0.06]
//! band_m = 0.4
//! band = [1.1, 1.1, 1.15]
//! lift = 1.7
//! middle_m = 0.6
//! middle = [1.0, 1.0, 1.0]
//! dust_layer = "worn"
//! ```
//!
//! `line_map` explains each key.
//!
//! A file may also lay values over the area with a picture (`drawn_map`), for
//! what no measure knows, such as the ways people walk. The vars and the
//! layers read them by name:
//!
//! ```toml
//! [drawn_map]
//! picture = "ways.png"
//! corner = [80, 50]
//! size_m = [195, 115]
//! names = ["ways", "lee"]
//! ```
//!
//! The ground canvas (`GroundCanvasFrame`) holds the floor's relief seen from
//! above around the camera, in levels whose texel doubles from one to the
//! next, drawn on the graphics card as the camera moves
//! (`game_render::ground_canvas`). The floor's parallax and the relief's
//! shadows read it instead of the surfaces' pictures. Its design is in
//! docs/research/2026-12-17-ground-canvas.md.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, ShaderType, TextureDimension, TextureFormat, TextureViewDescriptor,
    TextureViewDimension,
};
use bevy::render::storage::ShaderBuffer;
use serde::Deserialize;

use crate::flora_rules::{Expr, MEASURES, Names};
use crate::grass_blades::{FieldMap, Gate};
use crate::video_memory::replace_shared;

/// The mask of the loaded area, bound to the floors the ground takes over.
pub const GROUND_MASK: Handle<Image> = uuid_handle!("8b2c4e61-7d3f-4a95-b0c6-2e1f9d8a7b54");
/// The surfaces' pictures of the loaded area (`Surfaces`).
pub const GROUND_SURFACES: Handle<Image> = uuid_handle!("ad4e6083-9f5b-4cb7-92e8-4a3b1fac9d76");
/// The cover's colours and data (`Cover`).
/// The water the floor shape bake's basins hold when full (`floor_bake`),
/// one byte of depth a cell seen from above, or a blank cell.
pub const GROUND_WATER: Handle<Image> = uuid_handle!("5a1c7e93-2b4d-4f86-9e07-8d3b6c1f4a52");
pub const GROUND_COVER: Handle<Image> = uuid_handle!("cf6a82a5-b17d-4ed9-b40a-6c5d31cebf98");
pub const GROUND_COVER_DATA: Handle<Image> = uuid_handle!("d07b93b6-c28e-4fea-a51b-7d6e42dfc0a9");
/// The surfaces' normals, roughness and occlusion (`Surfaces::pbr`).
pub const GROUND_SURFACES_PBR: Handle<Image> = uuid_handle!("be5f7194-a06c-4dc8-a3f9-5b4c20bdae87");
/// Where the mask lies and how its layers are drawn (`GroundParams`).
pub const GROUND_PARAMS: Handle<ShaderBuffer> =
    uuid_handle!("9c3d5f72-8e4a-4ba6-81d7-3f2a0e9b8c65");
/// The ground canvas's levels, one layer each (`GroundCanvasFrame`).
pub const GROUND_CANVAS: Handle<Image> = uuid_handle!("3e8b61c4-5d27-4f90-a1b3-6c2d9e7f0a18");
/// Where the canvas's levels lie (`CanvasParams`). Only the render world
/// writes it, in place, in the frame it draws the levels.
pub const GROUND_CANVAS_PARAMS: Handle<ShaderBuffer> =
    uuid_handle!("47c9d2e5-6f38-4a01-b2c4-7d3e0f8a1b29");

/// The side of the canvas's finest texel, in metres: about the texel of
/// today's surface pictures.
pub const CANVAS_TEXEL_M: f32 = 0.002;
/// How far from the camera the canvas must reach, in metres: the relief
/// fades out by 16 m (`ground_surface_at` in `odyssey_ground.wesl`).
const CANVAS_REACH_M: f32 = 16.4;
/// The texels across one of the canvas's levels.
const CANVAS_SIDE: u32 = 2048;
/// The most levels the canvas may have (`CanvasParams::levels`).
pub const CANVAS_MAX_LEVELS: usize = 6;
/// How far a point must stay from a level's edge to read it, in metres: the
/// farthest the parallax moves a point (4 cm of relief seen at the lowest
/// angle it runs at).
pub const CANVAS_MARGIN_M: f32 = 0.5;
/// How far ahead of the camera each level's centre moves, as a share of
/// the level's reach, when the camera looks along the floor.
pub const CANVAS_AHEAD: f32 = 0.75;
/// The canvas is drawn in tiles of this many texels a side, and its levels
/// move in steps of this many texels.
pub const CANVAS_TILE: u32 = 32;

/// The share of a cover each of its two tiles shows: a little over half,
/// so together they cover it all.
const COVER_TILE_SHARE: f32 = 0.55;
/// How dark the ground is next to a cover's pieces, under their edges.
const COVER_CONTACT: f32 = 0.7;
/// The most layers a ground file may have: one per channel of the mask.
pub const MAX_LAYERS: usize = 4;
/// The most cells a side of the mask may have; a bigger area gets bigger
/// cells.
const MAX_CELLS: usize = 2048;
/// A weight is kept from 0 to this in the mask.
const MAX_WEIGHT: f32 = 2.0;
/// How far, in cells, the mask reaches past the walkable faces, so the
/// drawn floor at the walkmesh's edge still finds its weights.
#[doc(hidden)]
pub const MARGIN_CELLS: i32 = 4;
/// The `plants` measure of a cell with no plant nearer than this.
#[doc(hidden)]
pub const PLANTS_FAR_M: f32 = 16.0;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileToml {
    textures: Vec<String>,
    #[serde(default = "default_cell")]
    cell_m: f32,
    #[serde(default)]
    vars: Vec<String>,
    green: Option<String>,
    #[serde(default)]
    layers: Vec<LayerToml>,
    #[serde(default = "default_blend_depth")]
    blend_depth: f32,
    #[serde(default = "default_blend_soft")]
    blend_soft: f32,
    #[serde(default = "default_relief")]
    relief_m: f32,
    #[serde(default = "default_shadow")]
    shadow: f32,
    #[serde(default = "default_cavity")]
    cavity: f32,
    #[serde(default = "default_variation")]
    variation: f32,
    #[serde(default = "default_wet_hollows")]
    wet_hollows: f32,
    #[serde(default = "default_hex_turn")]
    hex_turn: f32,
    #[serde(default = "default_hex_contrast")]
    hex_contrast: f32,
    #[serde(default = "default_variation_m")]
    variation_m: f32,
    variation_rough: Option<f32>,
    #[serde(default)]
    far_fade: f32,
    #[serde(default = "default_far_fade_m")]
    far_fade_m: [f32; 2],
    #[serde(default)]
    variation_large: f32,
    #[serde(default = "default_variation_large_m")]
    variation_large_m: f32,
    #[serde(default)]
    sand_wind: [f32; 2],
    #[serde(default = "sand_low_sun_deg")]
    sand_low_sun_deg: f32,
    #[serde(default)]
    specular_aa: f32,
    sand: Option<crate::sand_relief::SandToml>,
    dunes: Option<crate::dunes::Dunes>,
    #[serde(default)]
    sand_wakes: Vec<crate::sand_relief::SandWake>,
    sand_rise: Option<crate::sand_rise::SandRiseToml>,
    sand_gust: Option<crate::sand_gust::SandGustToml>,
    line_map: Option<crate::line_map::LineMapToml>,
    drawn_map: Option<crate::drawn_map::DrawnMapToml>,
    /// The floor shape bake's numbers (`floor_shape::FloorShape`), or none
    /// when the floor keeps KOTOR's flat faces.
    shape: Option<crate::floor_shape::FloorShape>,
}

fn default_variation_m() -> f32 {
    9.0
}

fn default_hex_turn() -> f32 {
    1.0
}

fn default_far_fade_m() -> [f32; 2] {
    [6.0, 15.0]
}

fn default_variation_large_m() -> f32 {
    60.0
}

fn default_hex_contrast() -> f32 {
    4.0
}

fn default_shadow() -> f32 {
    0.8
}

fn default_cavity() -> f32 {
    0.4
}

fn default_variation() -> f32 {
    0.12
}

fn default_wet_hollows() -> f32 {
    0.5
}

fn default_relief() -> f32 {
    0.04
}

fn default_blend_depth() -> f32 {
    0.6
}

fn default_blend_soft() -> f32 {
    0.15
}

fn default_tile() -> f32 {
    2.0
}

fn default_cell() -> f32 {
    0.5
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerToml {
    name: String,
    kind: Kind,
    map: [f32; 3],
    when: String,
    shade: Option<[f32; 2]>,
    picture: Option<String>,
    pbr: Option<String>,
    levels: Option<Vec<u32>>,
    tiles: Option<Vec<String>>,
    roughness: Option<f32>,
    height_m: Option<f32>,
    tile_m: Option<f32>,
    hex: Option<f32>,
    hex_turn: Option<f32>,
    material: Option<String>,
    soft: Option<f32>,
    loose: Option<bool>,
    dust: Option<String>,
    sound: Option<String>,
    print: Option<String>,
}

/// How a layer draws: blended with the others by height, or on top of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Surface,
    Cover,
}

/// One layer of the ground.
#[derive(Clone, Debug)]
pub struct Layer {
    pub name: String,
    pub kind: Kind,
    /// Its colour in the map view.
    pub map: [f32; 3],
    /// Its weight at a cell, from the measures and `Ground::vars`.
    pub when: Expr,
    /// Grows only where the lightmap is darker: fully under the first
    /// value, not at all over the second.
    pub shade: Option<[f32; 2]>,
    /// A surface's picture: its colour, and its height in alpha.
    pub picture: Option<PathBuf>,
    /// Its normal's X and Y (OpenGL) in RG, its roughness in B and its
    /// occlusion in A. For a cover, its data instead (`Cover::data`).
    pub pbr: Option<PathBuf>,
    /// A cover's levels: the percent of its pieces each level's pictures
    /// show, from the fewest to all of them.
    pub levels: Vec<u32>,
    /// A cover's tiles: each a set of pictures laid over the others, turned
    /// and shifted.
    pub tiles: Vec<String>,
    /// A cover's roughness.
    pub roughness: f32,
    /// How high a cover's pieces stand over the face at their top, in
    /// metres: the height its data's blue stands for at 1. For a surface,
    /// the metres of the relief range (`Ground::relief_m`) its picture's
    /// height uses, from the bottom of the range: the whole range by
    /// default.
    pub height_m: f32,
    /// The metres one repeat of the picture covers.
    pub tile_m: f32,
    /// A surface's hexagons, in repeats of its picture, so its repeats do
    /// not line up (`ground_hex` in `ground_compose.wesl`); none samples it
    /// plainly.
    pub hex: Option<f32>,
    /// How far each of its hexagons may turn, as a share of a full turn:
    /// its own `hex_turn`, or its material's, or the file's.
    pub hex_turn: f32,
    /// The floor material it names (`surface_ground`), whose keys it takes
    /// where it gives none of its own.
    pub material: Option<String>,
    /// How deep a boot presses into it, from 0 to 1, when it or its
    /// material says. The stamps file's `[footprints]` softness wins.
    pub soft: Option<f32>,
    /// Whether prints in it are prints in loose sand (`Ground::loose_layers`).
    /// The wind's ripples (`[sand]`) fade where a layer that is not loose
    /// covers one that is.
    pub loose: bool,
    /// The particles a landing on it throws and the sound of a step on it,
    /// when it or its material names them.
    pub dust: Option<collision::Ground>,
    pub sound: Option<collision::Ground>,
    /// The look of a boot's print in it: its place in `Ground::prints`, 0
    /// for the engine's own `mud`.
    pub print: usize,
}

/// An area's ground file.
#[derive(Clone, Debug)]
pub struct Ground {
    pub file: PathBuf,
    /// The KOTOR textures it takes over, in lower case.
    pub textures: Vec<String>,
    pub cell_m: f32,
    /// The values the file defines, in order, each into its slot.
    vars: Vec<(usize, Expr)>,
    slots: usize,
    /// The green edge measure and its slot, before the vars.
    pub green: Option<Green>,
    green_slot: usize,
    pub layers: Vec<Layer>,
    /// How much a surface's height counts against its weight where
    /// surfaces meet.
    pub blend_depth: f32,
    /// How close to the highest surface another one is still mixed in.
    pub blend_soft: f32,
    /// How deep the surfaces' relief goes under the face, in metres, seen
    /// by parallax.
    pub relief_m: f32,
    /// How dark the relief's own shadows are, from 0 to 1.
    pub shadow: f32,
    /// How much darker the relief's hollows are, from 0 to 1.
    pub cavity: f32,
    /// How much the colour and the roughness wander over tens of metres.
    pub variation: f32,
    /// How wet and glossy the relief's hollows are, from 0 to 1.
    pub wet_hollows: f32,
    /// How far each hexagon of a hex tiled layer may turn, as a share of a
    /// full turn, and how sharply the higher picture wins where hexagons
    /// meet.
    pub hex_turn: f32,
    pub hex_contrast: f32,
    /// The metres of the patches over which the colour and the roughness
    /// wander, and how far the roughness wanders (by default 0.4 times
    /// `variation`). A negative `variation_rough` makes the darker patches
    /// the slicker ones, as on a trodden, wet track.
    pub variation_m: f32,
    pub variation_rough: f32,
    /// How much the relief fades between the two distances of
    /// `far_fade_m`, from 0 (not at all, the default) to 1: the hollows
    /// darken half as much, the fine tilt flattens by 40% and the wander
    /// grows by a quarter.
    pub far_fade: f32,
    /// Where that fade starts and where it is full, in metres from the
    /// camera (6 and 15 by default).
    pub far_fade_m: [f32; 2],
    /// How much the colour wanders over the larger patches, from 0 (off,
    /// the default), and the metres of those patches (60 by default).
    pub variation_large: f32,
    pub variation_large_m: f32,
    /// Wind carrying loose grains in game XY metres per second. Zero disables drifting sand.
    pub sand_wind: [f32; 2],
    /// How much the ground's glints widen into a sheen where its relief
    /// changes faster than a pixel (specular anti-aliasing), from 0 (not at
    /// all, the default) to 1.
    pub specular_aa: f32,
    /// The sand's ripples with real height and its look
    /// (`sand_relief`), from the file's `[sand]` table, or none.
    pub sand: Option<crate::sand_relief::Sand>,
    /// The seconds the wind takes to fill a boot's print where it blows
    /// freely, and in the full shelter of a swell (`trail_s` in `[sand]`).
    pub sand_trail_s: [f32; 2],
    /// How high over the horizon a sun stands, in degrees, when the sand's
    /// ripples start to throw their own shadows from a map
    /// (`sand_relief::SAND_SUNS`). Over it their shadows are one mean value.
    /// 0 never uses the map, 90 always.
    pub sand_low_sun_deg: f32,
    /// The drawn shape of its dunes (`dunes`), from the file's `[dunes]`
    /// table, or none.
    pub dunes: Option<crate::dunes::Dunes>,
    /// The obstacles whose wind shadows the sand shows, from the file's
    /// `[[sand_wakes]]` (at most `sand_relief::MAX_WAKES`).
    pub sand_wakes: Vec<crate::sand_relief::SandWake>,
    /// The real height of the sand's swells (`sand_rise`), from the file's
    /// `[sand_rise]` table, or none.
    pub sand_rise: Option<crate::sand_rise::SandRise>,
    /// How the sand's colour changes from place to place, and the colours of
    /// the sand that flies (`shading_file`). `AreaData::ground` fills them in.
    pub sand_look: crate::shading_file::SandLook,
    pub flying_sand: crate::shading_file::FlyingSandLook,
    /// The strong gusts over the sand (`sand_gust`), or none.
    pub sand_gust: Option<crate::sand_gust::SandGust>,
    /// The map of the distances to its long cracks (`line_map`), from the
    /// file's `[line_map]` table, or none.
    pub line_map: Option<crate::line_map::LineMap>,
    /// The values a picture lays over the area for the rules (`drawn_map`),
    /// from the file's `[drawn_map]` table, or none.
    pub drawn_map: Option<crate::drawn_map::DrawnMap>,
    /// How `kjk bake-floor` shapes the floor (`floor_shape`), or none.
    pub shape: Option<crate::floor_shape::FloorShape>,
    /// The print looks its layers use, by name: first the engine's own
    /// `mud`, then each other one once (at most `MAX_PRINT_LOOKS`).
    pub prints: Vec<(String, crate::surface_ground::PrintLook)>,
}

/// The most print looks one area's ground may use: `mud` and one per
/// layer.
pub const MAX_PRINT_LOOKS: usize = MAX_LAYERS + 1;

/// The green edge measure of a ground file (`green`): from 0 on the bare
/// mud to 1 where the ground is fully green, from the measures alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Green(Expr);

impl Green {
    /// Its value at `at` (game space), from the measures in the order
    /// `MEASURES` names them.
    pub fn at(&self, measures: &[f32; MEASURES.len()], at: Vec2) -> f32 {
        self.0.eval(measures, at).clamp(0.0, 1.0)
    }
}

/// The ground file of area `area` under the mod folder `root`.
pub(crate) fn file_of(root: &Path, area: &str) -> Option<PathBuf> {
    Some(
        root.join("ground")
            .join(format!("{}.toml", area.to_ascii_lowercase())),
    )
    .filter(|p| p.is_file())
}

impl Ground {
    /// The ground file `file`, whose layers can name no material.
    pub fn read(file: &Path) -> Result<Ground, String> {
        Ground::read_with(file, None)
    }

    /// The ground file `file`, with the floor material table `materials`
    /// (`surface_ground`), which is read only when a layer names a material.
    pub fn read_with(file: &Path, materials: Option<&Path>) -> Result<Ground, String> {
        let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
        Ground::parse_lazy(&text, file, || {
            materials
                .map(|m| {
                    crate::surface_ground::GroundMaterials::read(m)
                        .map_err(|why| format!("{}: {why}", m.display()))
                })
                .transpose()
        })
    }

    #[doc(hidden)]
    pub fn parse(text: &str, file: &Path) -> Result<Ground, String> {
        Ground::parse_with(text, file, None)
    }

    #[doc(hidden)]
    pub fn parse_with(
        text: &str,
        file: &Path,
        materials: Option<&crate::surface_ground::GroundMaterials>,
    ) -> Result<Ground, String> {
        Ground::parse_lazy(text, file, || Ok(materials.cloned()))
    }

    fn parse_lazy(
        text: &str,
        file: &Path,
        materials: impl FnOnce() -> Result<Option<crate::surface_ground::GroundMaterials>, String>,
    ) -> Result<Ground, String> {
        let parsed: FileToml = toml::from_str(text).map_err(|e| e.to_string())?;
        let table = if parsed
            .layers
            .iter()
            .any(|l| l.material.is_some() || l.print.as_ref().is_some_and(|p| p != "mud"))
        {
            materials()?
        } else {
            None
        };
        if parsed.layers.is_empty() || parsed.layers.len() > MAX_LAYERS {
            return Err(format!("a ground file has 1 to {MAX_LAYERS} layers"));
        }
        if parsed.textures.is_empty() {
            return Err("`textures` names no texture".into());
        }
        if !(0.05..=4.0).contains(&parsed.cell_m) {
            return Err("`cell_m` is from 0.05 to 4".into());
        }
        let mut names = Names::new();
        let _ = names.define("plants");
        let green = parsed
            .green
            .as_deref()
            .map(|text| {
                let expr =
                    Expr::parse(text, &Names::new()).map_err(|why| format!("`green`: {why}"))?;
                let light = MEASURES.iter().position(|m| *m == "light");
                if expr.reads(&|s| Some(s) == light) {
                    return Err(
                        "`green` cannot read `light`, which the flora ranks another way"
                            .to_string(),
                    );
                }
                Ok(Green(expr))
            })
            .transpose()?;
        let green_slot = names.define("green");
        let folder = file.parent().unwrap_or(Path::new("."));
        let drawn_map = parsed
            .drawn_map
            .map(|table| crate::drawn_map::DrawnMap::read(table, folder, &mut names))
            .transpose()?;
        let mut vars = Vec::new();
        for var in &parsed.vars {
            let (name, expr) = var
                .split_once('=')
                .ok_or_else(|| format!("`{var}`: a value is `name = expression`"))?;
            let expr = Expr::parse(expr.trim(), &names)?;
            vars.push((names.define(name.trim()), expr));
        }
        let [fade_from, fade_to] = parsed.far_fade_m;
        if !(0.0..=500.0).contains(&fade_from) || !(fade_from + 0.5..=1000.0).contains(&fade_to) {
            return Err(
                "`far_fade_m` is two distances from 0 to 1000 m, the second at least 0.5 m past the first"
                    .into(),
            );
        }
        if !(5.0..=1000.0).contains(&parsed.variation_large_m) {
            return Err("`variation_large_m` is from 5 to 1000".into());
        }
        let mut prints = vec![("mud".to_string(), crate::surface_ground::PrintLook::MUD)];
        let relief_m = parsed.relief_m.clamp(0.0, 0.3);
        let layers = parsed
            .layers
            .into_iter()
            .map(|l| {
                let material = match &l.material {
                    None => None,
                    Some(name) => {
                        if l.kind != Kind::Surface {
                            return Err(format!(
                                "layer `{}`: only a surface names a material",
                                l.name
                            ));
                        }
                        let table = table.as_ref().ok_or_else(|| {
                            format!(
                                "layer `{}` names the material `{name}`, but no mod has surface/ground.toml",
                                l.name
                            )
                        })?;
                        Some(table.get(name).ok_or_else(|| {
                            format!(
                                "layer `{}`: {} has no material `{name}`",
                                l.name,
                                table.file.display()
                            )
                        })?)
                    }
                };
                let tile_m = l
                    .tile_m
                    .or(material.and_then(|m| m.tile_m))
                    .unwrap_or_else(default_tile);
                if !(0.1..=50.0).contains(&tile_m) {
                    return Err(format!("layer `{}`: `tile_m` is from 0.1 to 50", l.name));
                }
                if l.hex_turn.is_some() && l.kind != Kind::Surface {
                    return Err(format!(
                        "layer `{}`: only a surface takes `hex_turn`",
                        l.name
                    ));
                }
                let soft = l.soft.or(material.and_then(|m| m.soft));
                if soft.is_some_and(|s| !(0.0..=1.0).contains(&s)) {
                    return Err(format!("layer `{}`: `soft` is from 0 to 1", l.name));
                }
                let loose = l.loose.or(material.and_then(|m| m.loose)).unwrap_or(false);
                if loose && l.kind != Kind::Surface {
                    return Err(format!("layer `{}`: only a surface is `loose`", l.name));
                }
                let print = match l.print.as_ref().or(material.and_then(|m| m.print.as_ref())) {
                    None => 0,
                    Some(name) => match prints.iter().position(|(n, _)| n == name) {
                        Some(i) => i,
                        None => {
                            let look = table.as_ref().and_then(|t| t.print(name)).ok_or_else(|| {
                                format!(
                                    "layer `{}`: no print look is named `{name}` (a look other than `mud` comes from surface/ground.toml)",
                                    l.name
                                )
                            })?;
                            prints.push((name.clone(), look));
                            prints.len() - 1
                        }
                    },
                };
                let kind = |own: &Option<String>, of: Option<collision::Ground>| {
                    own.as_deref()
                        .map(crate::surface_ground::ground_kind)
                        .transpose()
                        .map(|k| k.or(of))
                        .map_err(|why| format!("layer `{}`: {why}", l.name))
                };
                Ok(Layer {
                    picture: (l.picture.as_deref().map(|p| folder.join(p)))
                        .or_else(|| material.and_then(|m| m.picture.clone())),
                    pbr: (l.pbr.as_deref().map(|p| folder.join(p)))
                        .or_else(|| material.and_then(|m| m.pbr.clone())),
                    levels: l.levels.unwrap_or_else(|| vec![100]),
                    tiles: l.tiles.unwrap_or_else(|| vec![String::new()]),
                    roughness: l.roughness.unwrap_or(0.6).clamp(0.05, 1.0),
                    height_m: match l.kind {
                        Kind::Cover => l.height_m.unwrap_or(0.08).clamp(0.0, 0.3),
                        Kind::Surface => (l.height_m.or(material.and_then(|m| m.height_m)))
                            .unwrap_or(relief_m)
                            .clamp(0.0, relief_m),
                    },
                    tile_m,
                    hex: (l.hex.or(material.and_then(|m| m.hex)))
                        .filter(|h| *h > 0.0)
                        .map(|h| h.clamp(0.1, 4.0)),
                    hex_turn: (l.hex_turn.or(material.and_then(|m| m.hex_turn)))
                        .unwrap_or(parsed.hex_turn)
                        .clamp(0.0, 1.0),
                    soft,
                    loose,
                    dust: kind(&l.dust, material.and_then(|m| m.dust))?,
                    sound: kind(&l.sound, material.and_then(|m| m.sound))?,
                    print,
                    when: Expr::parse(&l.when, &names)
                        .map_err(|why| format!("layer `{}`: {why}", l.name))?,
                    material: l.material,
                    name: l.name,
                    kind: l.kind,
                    map: l.map,
                    shade: l.shade,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if !parsed.sand_wind.iter().all(|v| v.is_finite()) {
            return Err("`sand_wind` needs two finite speeds".into());
        }
        if !(0.0..=90.0).contains(&parsed.sand_low_sun_deg) {
            return Err("`sand_low_sun_deg` is from 0 to 90".into());
        }
        let sand_trail_s = (parsed.sand.as_ref())
            .map_or_else(crate::sand_relief::trail_s, |s| s.trail_s)
            .map(|s| s.max(1.0));
        let sand = parsed
            .sand
            .map(|table| crate::sand_relief::Sand::read(table, folder, parsed.sand_wind))
            .transpose()?;
        if let Some(dunes) = &parsed.dunes {
            dunes.check(parsed.sand_wind)?;
        }
        if parsed.sand_wakes.len() > crate::sand_relief::MAX_WAKES {
            return Err(format!(
                "`[[sand_wakes]]`: an area has at most {}",
                crate::sand_relief::MAX_WAKES
            ));
        }
        for wake in &parsed.sand_wakes {
            wake.check()?;
        }
        let line_map = parsed
            .line_map
            .map(|table| {
                let names: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
                let folder = file.parent().unwrap_or(Path::new(""));
                crate::line_map::LineMap::read(table, folder, &names)
            })
            .transpose()?;
        let sand_rise = parsed
            .sand_rise
            .map(|table| {
                crate::sand_rise::SandRise::read(table, sand.as_ref(), parsed.sand_wind)
            })
            .transpose()?;
        let sand_gust = match (parsed.sand_gust, sand.as_ref()) {
            (Some(table), Some(sand)) => Some(crate::sand_gust::SandGust::read(
                table,
                sand,
                parsed.sand_wind,
            )?),
            _ => None,
        };
        Ok(Ground {
            file: file.to_path_buf(),
            textures: parsed
                .textures
                .iter()
                .map(|t| t.to_ascii_lowercase())
                .collect(),
            cell_m: parsed.cell_m,
            vars,
            slots: names.len(),
            green,
            green_slot,
            layers,
            blend_depth: parsed.blend_depth,
            blend_soft: parsed.blend_soft.max(0.001),
            relief_m,
            shadow: parsed.shadow.clamp(0.0, 1.0),
            cavity: parsed.cavity.clamp(0.0, 1.0),
            variation: parsed.variation.clamp(0.0, 0.5),
            wet_hollows: parsed.wet_hollows.clamp(0.0, 1.0),
            hex_turn: parsed.hex_turn.clamp(0.0, 1.0),
            hex_contrast: parsed.hex_contrast.clamp(1.0, 12.0),
            variation_m: parsed.variation_m.clamp(1.0, 50.0),
            variation_rough: parsed
                .variation_rough
                .unwrap_or(0.4 * parsed.variation.clamp(0.0, 0.5))
                .clamp(-0.3, 0.3),
            far_fade: parsed.far_fade.clamp(0.0, 1.0),
            far_fade_m: parsed.far_fade_m,
            variation_large: parsed.variation_large.clamp(0.0, 0.5),
            variation_large_m: parsed.variation_large_m,
            sand_wind: parsed.sand_wind,
            sand_low_sun_deg: parsed.sand_low_sun_deg,
            sand_trail_s,
            specular_aa: parsed.specular_aa.clamp(0.0, 1.0),
            sand,
            dunes: parsed.dunes,
            sand_wakes: parsed.sand_wakes,
            sand_rise,
            sand_look: Default::default(),
            flying_sand: Default::default(),
            sand_gust,
            line_map,
            drawn_map,
            shape: parsed.shape,
            prints,
        })
    }

    /// The Y of the way toward a sun that stands `sand_low_sun_deg` high.
    pub fn sand_low_sun(&self) -> f32 {
        self.sand_low_sun_deg.to_radians().sin()
    }

    /// The pictures of the surface layers, one slice per layer in the
    /// layers' order (a flat grey for a layer without one), or none when no
    /// surface has a picture.
    pub fn surfaces(&self) -> Result<Option<Surfaces>, String> {
        let colour = self.read_pictures(|l| l.picture.as_ref())?;
        let pbr = self.read_pictures(|l| l.pbr.as_ref())?;
        let Some(size) = colour
            .iter()
            .chain(&pbr)
            .flatten()
            .map(|p| p.width())
            .next()
        else {
            return Ok(None);
        };
        for (layer, picture) in self.layers.iter().zip(colour.iter().zip(&pbr)) {
            for p in [picture.0, picture.1].into_iter().flatten() {
                if p.width() != size || p.height() != size {
                    return Err(format!(
                        "layer `{}`: its picture is {} x {}, the others {size} x {size}",
                        layer.name,
                        p.width(),
                        p.height()
                    ));
                }
            }
        }
        let mips = size.max(1).ilog2() + 1;
        Ok(Some(Surfaces {
            size,
            mips,
            layers: self.layers.len() as u32,
            colour: with_mips(colour, size, mips, [128, 128, 128, 128]),
            // A flat normal, rough, and nothing occluded.
            pbr: with_mips(pbr, size, mips, [128, 128, 224, 255]),
        }))
    }

    /// The pictures of the first cover layer that has them: each tile's
    /// levels, `{tile}` and `{level}` in its picture's and its data's names
    /// standing for the tile's name and the level's percent.
    pub fn cover(&self) -> Result<Option<Cover>, String> {
        let Some((index, layer)) = self
            .layers
            .iter()
            .enumerate()
            .find(|(_, l)| l.kind == Kind::Cover && l.picture.is_some() && l.pbr.is_some())
        else {
            return Ok(None);
        };
        if layer.levels.is_empty()
            || layer.levels.len() > 4
            || layer.tiles.is_empty()
            || layer.tiles.len() > 2
        {
            return Err(format!(
                "layer `{}`: a cover has 1 to 4 levels and 1 or 2 tiles",
                layer.name
            ));
        }
        let name = |path: &PathBuf, tile: &str, level: u32| {
            PathBuf::from(
                path.to_string_lossy()
                    .replace("{tile}", tile)
                    .replace("{level}", &level.to_string()),
            )
        };
        let read = |path: PathBuf| {
            image::open(&path)
                .map(|p| p.to_rgba8())
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        let (mut colour, mut data) = (Vec::new(), Vec::new());
        for tile in &layer.tiles {
            for &level in &layer.levels {
                colour.push(Some(read(name(
                    layer.picture.as_ref().unwrap(),
                    tile,
                    level,
                ))?));
                data.push(Some(read(name(layer.pbr.as_ref().unwrap(), tile, level))?));
            }
        }
        let size = colour[0].as_ref().map_or(1, |p| p.width());
        if colour
            .iter()
            .chain(&data)
            .flatten()
            .any(|p| p.width() != size || p.height() != size)
        {
            return Err(format!(
                "layer `{}`: its pictures are not all {size} x {size}",
                layer.name
            ));
        }
        let mips = size.max(1).ilog2() + 1;
        let slices = colour.len() as u32;
        Ok(Some(Cover {
            layer: index,
            levels: layer.levels.iter().map(|l| *l as f32 / 100.0).collect(),
            tiles: layer.tiles.len() as u32,
            tile_m: layer.tile_m,
            roughness: layer.roughness,
            height_m: layer.height_m,
            colour: TextureArray {
                size,
                mips,
                layers: slices,
                data: with_mips(colour, size, mips, [0; 4]),
            },
            data: TextureArray {
                size,
                mips,
                layers: slices,
                data: with_mips(data, size, mips, [128, 128, 0, 255]),
            },
        }))
    }

    /// The picture `which` names for each surface layer, if any.
    fn read_pictures(
        &self,
        which: impl Fn(&Layer) -> Option<&PathBuf>,
    ) -> Result<Vec<Option<image::RgbaImage>>, String> {
        self.layers
            .iter()
            .map(|layer| match (which(layer), layer.kind) {
                (Some(path), Kind::Surface) => image::open(path)
                    .map(|p| Some(p.to_rgba8()))
                    .map_err(|e| format!("{}: {e}", path.display())),
                _ => Ok(None),
            })
            .collect()
    }

    /// 1 for each layer where a print is one in loose sand. A file with a
    /// `sand_wind` that marks no layer `loose` is loose sand everywhere, as
    /// it was before the key.
    pub fn loose_layers(&self) -> [f32; MAX_LAYERS] {
        let marked = self.layers.iter().any(|l| l.loose);
        if !marked && self.sand_wind != [0.0; 2] {
            return [1.0; MAX_LAYERS];
        }
        std::array::from_fn(|i| f32::from(self.layers.get(i).is_some_and(|l| l.loose)))
    }

    /// Each layer's weight at `at` (game space) from its measures, in the
    /// order `MEASURES` names them, then `plants`.
    #[doc(hidden)]
    pub fn weights(&self, measures: [f32; MEASURES.len() + 1], at: Vec2) -> [f32; MAX_LAYERS] {
        let mut slots = vec![0.0; self.slots];
        slots[..measures.len()].copy_from_slice(&measures);
        if let Some(green) = &self.green {
            let own: [f32; MEASURES.len()] = std::array::from_fn(|i| measures[i]);
            slots[self.green_slot] = green.at(&own, at);
        }
        if let Some(map) = &self.drawn_map {
            map.fill(&mut slots, at);
        }
        for (slot, expr) in &self.vars {
            slots[*slot] = expr.eval(&slots, at);
        }
        let mut out = [0.0; MAX_LAYERS];
        for (i, layer) in self.layers.iter().enumerate() {
            out[i] = layer.when.eval(&slots, at).clamp(0.0, MAX_WEIGHT);
        }
        out
    }
}

/// The weights of the ground's layers on a grid seen from above: one RGBA
/// cell per `cell` metres, a layer per channel, from 0 to `MAX_WEIGHT`.
#[derive(Clone)]
pub struct GroundMask {
    /// The corner of the grid with the least X and Y (game space).
    pub min: Vec2,
    pub cell: f32,
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
    /// Whether each cell is walkable ground: on the walkmesh, or within
    /// `MARGIN_CELLS` of it. The other cells with weights lie under faces
    /// nobody walks on.
    pub walkable: Vec<bool>,
    /// Where the walkmesh's own grid lies in the mask: the cells before it
    /// along X and Y, and its cells across and along. The stamps and the
    /// boots' wet map (`ground_stamps::StampSet`) lie on it.
    pub walk_grid: [usize; 4],
}

/// The faces of `meshes` that look up enough to be floor (the mask's
/// `raster` keeps no steeper face), in game space, by texture in lower case.
pub fn floor_faces(meshes: &[crate::wall_shape::RoomMesh]) -> Vec<(String, Vec<[[f32; 3]; 3]>)> {
    let mut out: Vec<(String, Vec<[[f32; 3]; 3]>)> = Vec::new();
    for m in meshes {
        let Some(texture) = m.part.texture.as_deref() else {
            continue;
        };
        // Kept here rather than in `wall_shape`: the walls' bake is keyed
        // to that file's text, and any change to it makes the bake stale.
        let at = |i: u32| m.to_game.transform_point3(Vec3::from_array(m.part.positions[i as usize]));
        let count = m.part.positions.len();
        let up: Vec<[[f32; 3]; 3]> = m
            .part
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| t.iter().all(|&i| (i as usize) < count))
            .map(|t| [at(t[0]), at(t[1]), at(t[2])])
            .filter(|t| {
                let n = (t[1] - t[0]).cross(t[2] - t[0]);
                n.z.abs() >= 0.2 * n.length()
            })
            .map(|t| t.map(|v| v.to_array()))
            .collect();
        if up.is_empty() {
            continue;
        }
        let texture = texture.to_ascii_lowercase();
        match out.iter_mut().find(|(t, _)| *t == texture) {
            Some((_, list)) => list.extend(up),
            None => out.push((texture, up)),
        }
    }
    out
}

/// The faces of `floors` (`floor_faces`) drawn with one of `textures`: the
/// faces the ground takes over.
pub fn drawn_faces(
    textures: &[String],
    floors: &[(String, Vec<[[f32; 3]; 3]>)],
) -> Vec<[[f32; 3]; 3]> {
    floors
        .iter()
        .filter(|(t, _)| textures.iter().any(|g| g.eq_ignore_ascii_case(t)))
        .flat_map(|(_, faces)| faces.iter().copied())
        .collect()
}

/// The walkable faces of the walkmesh worked out on the mask's grid: each
/// cell's height and how upright its face is, where a face covers it.
fn raster(
    faces: &[(u32, [[f32; 3]; 3])],
    min: Vec2,
    cell: f32,
    width: usize,
    height: usize,
) -> Vec<Option<(f32, f32)>> {
    let mut out = vec![None; width * height];
    for (material, t) in faces {
        if *material == crate::grass_blades::DRAWN_WATER {
            continue;
        }
        let e1 = Vec3::from(t[1]) - Vec3::from(t[0]);
        let e2 = Vec3::from(t[2]) - Vec3::from(t[0]);
        let n = e1.cross(e2);
        let up = n.z.abs() / n.length().max(1e-9);
        if up < 0.2 {
            continue;
        }
        let lo = |i: usize| t[0][i].min(t[1][i]).min(t[2][i]);
        let hi = |i: usize| t[0][i].max(t[1][i]).max(t[2][i]);
        let to_cell = |v: f32, m: f32| ((v - m) / cell).floor() as i64;
        let (x0, x1) = (
            to_cell(lo(0), min.x).max(0),
            to_cell(hi(0), min.x).min(width as i64 - 1),
        );
        let (y0, y1) = (
            to_cell(lo(1), min.y).max(0),
            to_cell(hi(1), min.y).min(height as i64 - 1),
        );
        let d =
            (t[1][1] - t[2][1]) * (t[0][0] - t[2][0]) + (t[2][0] - t[1][0]) * (t[0][1] - t[2][1]);
        if d.abs() < 1e-9 {
            continue;
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                let p = min + (Vec2::new(x as f32, y as f32) + 0.5) * cell;
                let u = ((t[1][1] - t[2][1]) * (p.x - t[2][0])
                    + (t[2][0] - t[1][0]) * (p.y - t[2][1]))
                    / d;
                let v = ((t[2][1] - t[0][1]) * (p.x - t[2][0])
                    + (t[0][0] - t[2][0]) * (p.y - t[2][1]))
                    / d;
                let w = 1.0 - u - v;
                if u < -1e-4 || v < -1e-4 || w < -1e-4 {
                    continue;
                }
                let z = u * t[0][2] + v * t[1][2] + w * t[2][2];
                let slot = &mut out[y as usize * width + x as usize];
                // Where faces lie over one another, the higher one counts.
                if slot.is_none_or(|(old, _)| z > old) {
                    *slot = Some((z, up));
                }
            }
        }
    }
    out
}

/// The walkmesh's measures that shape the floor (`floor_shape`) on a grid
/// of `cell` metres over its walkable faces (game space, with their
/// materials): each cell's height, its distance from the track's middle
/// line and from the nearest obstacle. None when no face is walkable.
pub fn shape_grid(
    faces: &[(u32, [[f32; 3]; 3])],
    surfaces: Option<&collision_odyssey::Surfaces>,
    gates: &[Gate],
    cell: f32,
) -> Option<crate::floor_shape::ShapeGrid> {
    let mut lo = Vec2::splat(f32::MAX);
    let mut hi = Vec2::splat(f32::MIN);
    for (m, t) in faces {
        if *m == crate::grass_blades::DRAWN_WATER {
            continue;
        }
        for c in t {
            lo = lo.min(Vec2::new(c[0], c[1]));
            hi = hi.max(Vec2::new(c[0], c[1]));
        }
    }
    if lo.x > hi.x {
        return None;
    }
    let margin = 2.0 * cell;
    let min = lo - Vec2::splat(margin);
    let width = ((hi.x - lo.x + 2.0 * margin) / cell).ceil() as usize;
    let height = ((hi.y - lo.y + 2.0 * margin) / cell).ceil() as usize;
    let covered = raster(faces, min, cell, width, height);
    // The cells whose highest face is one someone walks on.
    let walked: Vec<(u32, [[f32; 3]; 3])> = faces
        .iter()
        .filter(|(m, _)| {
            surfaces.is_none_or(|s| s.rows.get(*m as usize).is_some_and(|row| row.walk))
        })
        .copied()
        .collect();
    let on_walk = raster(&walked, min, cell, width, height);
    let map = FieldMap::new(faces, surfaces, gates);
    let centre = |i: usize| min + (Vec2::new((i % width) as f32, (i / width) as f32) + 0.5) * cell;
    let points: Vec<Vec2> = (0..covered.len())
        .filter(|&i| covered[i].is_some())
        .map(centre)
        .collect();
    let track = map.track(&points);
    let cells = crate::wall_shape::on_all_cores(covered.len(), MASK_CELLS_A_TASK, |i| {
        let (z, up) = covered[i]?;
        let at = centre(i);
        let f = map.fields_at([at.x, at.y, z], up, &track);
        let walk = match on_walk[i] {
            Some((w, _)) if w >= z - 0.05 => 0.0,
            _ => f.walk.max(0.1),
        };
        Some((z, f.track, f.obstacle, walk))
    });
    let z = cells.iter().map(|c| c.map_or(f32::NAN, |c| c.0)).collect();
    let track = cells.iter().map(|c| c.map_or(f32::INFINITY, |c| c.1)).collect();
    let obstacle = cells.iter().map(|c| c.map_or(f32::INFINITY, |c| c.2)).collect();
    let walk = cells.iter().map(|c| c.map_or(f32::INFINITY, |c| c.3)).collect();
    Some(crate::floor_shape::ShapeGrid {
        min,
        cell,
        width,
        height,
        z,
        track,
        obstacle,
        walk,
    })
}

/// Each cell's distance in metres to the nearest of `points`, up to
/// `PLANTS_FAR_M`, on a grid of `width` by `height` cells of `cell` metres
/// from `min`. It is a chamfer distance: within 8% of the true one.
#[doc(hidden)]
pub fn distance_to(points: &[Vec2], min: Vec2, cell: f32, width: usize, height: usize) -> Vec<f32> {
    let far = PLANTS_FAR_M / cell;
    let mut d = vec![far; width * height];
    for p in points {
        let c = (*p - min) / cell;
        if c.x >= 0.0 && c.y >= 0.0 && (c.x as usize) < width && (c.y as usize) < height {
            d[c.y as usize * width + c.x as usize] = 0.0;
        }
    }
    let diagonal = std::f32::consts::SQRT_2;
    let steps = [
        (-1i64, 0i64, 1.0),
        (-1, -1, diagonal),
        (0, -1, 1.0),
        (1, -1, diagonal),
    ];
    let mut pass = |order: &mut dyn Iterator<Item = (usize, usize)>, sign: i64| {
        for (x, y) in order {
            let i = y * width + x;
            for (dx, dy, cost) in steps {
                let (nx, ny) = (x as i64 + dx * sign, y as i64 + dy * sign);
                if nx >= 0 && ny >= 0 && nx < width as i64 && ny < height as i64 {
                    let near = d[ny as usize * width + nx as usize] + cost;
                    if near < d[i] {
                        d[i] = near;
                    }
                }
            }
        }
    };
    pass(
        &mut (0..height).flat_map(|y| (0..width).map(move |x| (x, y))),
        1,
    );
    pass(
        &mut (0..height)
            .rev()
            .flat_map(|y| (0..width).rev().map(move |x| (x, y))),
        -1,
    );
    d.into_iter()
        .map(|v| (v * cell).min(PLANTS_FAR_M))
        .collect()
}

/// Cells of the mask that one task of `on_all_cores` works on at a time.
const MASK_CELLS_A_TASK: usize = 4096;

impl GroundMask {
    /// The mask of `ground` over every room's walkmesh faces (game space,
    /// with their materials), the faces `drawn` with the ground's textures
    /// (game space) and the flora's `plants` (game space, seen from above),
    /// or none when the area has no walkable face.
    pub fn build(
        ground: &Ground,
        faces: &[(u32, [[f32; 3]; 3])],
        drawn: &[[[f32; 3]; 3]],
        surfaces: Option<&collision_odyssey::Surfaces>,
        gates: &[Gate],
        plants: &[Vec2],
    ) -> Option<GroundMask> {
        Self::build_measured(ground, faces, drawn, surfaces, gates, plants).map(|(mask, _)| mask)
    }

    /// `build_measured`, or what it gave last when it is asked for the same
    /// again. kjk Studio loads the area again to show each new bake, which
    /// changes nothing of the ground. The Dune Sea's mask takes 16 s.
    pub fn build_kept(
        ground: &Ground,
        faces: &[(u32, [[f32; 3]; 3])],
        drawn: &[[[f32; 3]; 3]],
        surfaces: Option<&collision_odyssey::Surfaces>,
        gates: &[Gate],
        plants: &[Vec2],
    ) -> Option<(GroundMask, crate::ground_stamps::CellMeasures)> {
        use std::hash::{Hash as _, Hasher as _};
        type Made = Option<(GroundMask, crate::ground_stamps::CellMeasures)>;
        static LAST: std::sync::Mutex<Option<(u64, Made)>> = std::sync::Mutex::new(None);
        let mut key = std::hash::DefaultHasher::new();
        format!("{ground:?} {surfaces:?} {gates:?}").hash(&mut key);
        for (material, triangle) in faces {
            (material, triangle.map(|corner| corner.map(f32::to_bits))).hash(&mut key);
        }
        for triangle in drawn {
            triangle.map(|corner| corner.map(f32::to_bits)).hash(&mut key);
        }
        for plant in plants {
            plant.to_array().map(f32::to_bits).hash(&mut key);
        }
        (faces.len(), drawn.len(), plants.len()).hash(&mut key);
        let key = key.finish();
        let held = |last: &Option<(u64, Made)>| {
            last.as_ref()
                .filter(|(of, _)| *of == key)
                .map(|(_, made)| made.clone())
        };
        let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(made) = held(&last) {
            return made;
        }
        let made = Self::build_measured(ground, faces, drawn, surfaces, gates, plants);
        *last = Some((key, made.clone()));
        made
    }

    /// `build`, with each walkable cell's measures, which the ground's
    /// stamps are placed from (`ground_stamps`).
    pub fn build_measured(
        ground: &Ground,
        faces: &[(u32, [[f32; 3]; 3])],
        drawn: &[[[f32; 3]; 3]],
        surfaces: Option<&collision_odyssey::Surfaces>,
        gates: &[Gate],
        plants: &[Vec2],
    ) -> Option<(GroundMask, crate::ground_stamps::CellMeasures)> {
        let clock = std::time::Instant::now();
        let walk: Vec<&(u32, [[f32; 3]; 3])> = faces
            .iter()
            .filter(|(m, _)| *m != crate::grass_blades::DRAWN_WATER)
            .collect();
        if walk.is_empty() {
            return None;
        }
        let bounds = |faces: &mut dyn Iterator<Item = &[[f32; 3]; 3]>| {
            let mut lo = Vec2::splat(f32::MAX);
            let mut hi = Vec2::splat(f32::MIN);
            for t in faces {
                for c in t {
                    lo = lo.min(Vec2::new(c[0], c[1]));
                    hi = hi.max(Vec2::new(c[0], c[1]));
                }
            }
            (lo, hi)
        };
        let (lo, hi) = bounds(&mut walk.iter().map(|(_, t)| t));
        let (all_lo, all_hi) = bounds(&mut walk.iter().map(|(_, t)| t).chain(drawn));
        let margin = MARGIN_CELLS as f32;
        // The grid over the walkmesh is laid as it always was. Whole cells
        // are added on each side to reach the faces nobody walks on, so the
        // walkmesh's cells keep their places and their weights.
        let grid = |cell: f32| {
            let width = ((hi.x - lo.x) / cell + 2.0 * margin).ceil() as usize;
            let height = ((hi.y - lo.y) / cell + 2.0 * margin).ceil() as usize;
            let min = lo - Vec2::splat(margin * cell);
            let max = min + Vec2::new(width as f32, height as f32) * cell;
            let before = ((min - all_lo) / cell).ceil().max(Vec2::ZERO);
            let after = ((all_hi - max) / cell).ceil().max(Vec2::ZERO);
            (
                min - before * cell,
                width + before.x as usize + after.x as usize,
                height + before.y as usize + after.y as usize,
                [before.x as usize, before.y as usize, width, height],
            )
        };
        let mut cell = ground.cell_m;
        while ((hi - lo).max_element() / cell + 2.0 * margin) as usize > MAX_CELLS
            || grid(cell).1.max(grid(cell).2) > MAX_CELLS
        {
            cell *= 2.0;
        }
        let (min, width, height, walk_grid) = grid(cell);
        let covered = raster(faces, min, cell, width, height);
        let map = FieldMap::new(faces, surfaces, gates);
        let centre =
            |i: usize| min + (Vec2::new((i % width) as f32, (i / width) as f32) + 0.5) * cell;
        let points: Vec<Vec2> = (0..covered.len())
            .filter(|&i| covered[i].is_some())
            .map(centre)
            .collect();
        let track = map.track(&points);
        let near_plants = distance_to(plants, min, cell, width, height);
        // Each cell's weights depend on that cell alone, so the cells are
        // worked on every core.
        let cells = crate::wall_shape::on_all_cores(covered.len(), MASK_CELLS_A_TASK, |i| {
            let (z, up) = covered[i]?;
            let at = centre(i);
            let f = map.fields_at([at.x, at.y, z], up, &track);
            // The order of `MEASURES`, then `plants`; light is 1 (the
            // shader reads shade).
            let measures = [
                f.water,
                f.obstacle,
                f.path,
                f.up,
                1.0,
                f.walk,
                f.gate,
                f.track,
                f.across,
                f.trunk,
                near_plants[i],
            ];
            Some((ground.weights(measures, at), measures))
        });
        // The stamps are placed on the walkmesh's own grid, as they always
        // were: their randomness is seeded by its cells.
        let [ox, oy, walk_width, walk_height] = walk_grid;
        let measured: Vec<Option<[f32; MEASURES.len() + 1]>> = (0..walk_width * walk_height)
            .map(|j| cells[(oy + j / walk_width) * width + ox + j % walk_width].map(|(_, m)| m))
            .collect();
        let mut known: Vec<bool> = cells.iter().map(Option::is_some).collect();
        let mut weights: Vec<[f32; MAX_LAYERS]> = (cells.into_iter())
            .map(|cell| cell.map_or([0.0; MAX_LAYERS], |(w, _)| w))
            .collect();
        // The cells past the walkmesh's edge take their nearest known
        // neighbour's weights, so a floor that reaches past it is covered.
        for _ in 0..MARGIN_CELLS {
            let before = known.clone();
            for y in 0..height {
                for x in 0..width {
                    let i = y * width + x;
                    if before[i] {
                        continue;
                    }
                    let near =
                        [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)]
                            .iter()
                            .find_map(|(dx, dy)| {
                                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                                (nx >= 0 && ny >= 0 && nx < width as i64 && ny < height as i64)
                                    .then(|| ny as usize * width + nx as usize)
                                    .filter(|&j| before[j])
                            });
                    if let Some(j) = near {
                        weights[i] = weights[j];
                        known[i] = true;
                    }
                }
            }
        }
        // The cells that only faces nobody walks on cover get their weights
        // from the rules at the drawn face. The walkable cells and their
        // margin keep theirs.
        let walkable = known;
        let drawn: Vec<(u32, [[f32; 3]; 3])> = drawn.iter().map(|t| (0, *t)).collect();
        let under_drawn = raster(&drawn, min, cell, width, height);
        let only_drawn: Vec<usize> = (0..under_drawn.len())
            .filter(|&i| !walkable[i] && under_drawn[i].is_some())
            .collect();
        let far = crate::grass_blades::TrackField::default();
        let drawn_weights = crate::wall_shape::on_all_cores(only_drawn.len(), MASK_CELLS_A_TASK, |k| {
            let i = only_drawn[k];
            let (z, up) = under_drawn[i]?;
            let at = centre(i);
            let f = map.fields_at([at.x, at.y, z], up, &far);
            let measures = [
                f.water,
                f.obstacle,
                f.path,
                f.up,
                1.0,
                f.walk,
                f.gate,
                f.track,
                f.across,
                f.trunk,
                near_plants[i],
            ];
            Some(ground.weights(measures, at))
        });
        for (k, w) in drawn_weights.into_iter().enumerate() {
            if let Some(w) = w {
                weights[only_drawn[k]] = w;
            }
        }
        let data = weights
            .iter()
            .flat_map(|w| w.map(|v| (v / MAX_WEIGHT * 255.0).round() as u8))
            .collect();
        bevy::log::info!(
            "ground: mask of {width} x {height} cells of {cell} m, {} on the walkmesh, {} more under faces nobody walks on, {} plants, in {} ms",
            points.len(),
            only_drawn.len(),
            plants.len(),
            clock.elapsed().as_millis()
        );
        Some((
            GroundMask {
                min,
                cell,
                width,
                height,
                data,
                walkable,
                walk_grid,
            },
            crate::ground_stamps::CellMeasures {
                min: min + Vec2::new(ox as f32, oy as f32) * cell,
                cell,
                width: walk_width,
                height: walk_height,
                cells: measured,
            },
        ))
    }

    fn image(&self) -> Image {
        let mut image = Image::new_uninit(
            Extent3d {
                width: self.width as u32,
                height: self.height as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.data = Some(self.data.clone());
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::ClampToEdge,
            address_mode_v: ImageAddressMode::ClampToEdge,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            ..default()
        });
        image
    }
}

/// Each picture of `pictures` with its mipmaps, one after the other, and
/// `blank` in place of a missing one. Each picture's mipmaps are made on a
/// thread of its own.
pub(crate) fn with_mips(
    pictures: Vec<Option<image::RgbaImage>>,
    size: u32,
    mips: u32,
    blank: [u8; 4],
) -> Vec<u8> {
    let one = |picture: Option<image::RgbaImage>| {
        let mut level =
            picture.unwrap_or_else(|| image::RgbaImage::from_pixel(size, size, image::Rgba(blank)));
        let mut data = Vec::new();
        for _ in 0..mips {
            data.extend_from_slice(level.as_raw());
            let half = (level.width() / 2).max(1);
            level =
                image::imageops::resize(&level, half, half, image::imageops::FilterType::Triangle);
        }
        data
    };
    let parts: Vec<Vec<u8>> = std::thread::scope(|scope| {
        let threads: Vec<_> = pictures
            .into_iter()
            .map(|picture| scope.spawn(move || one(picture)))
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().expect("a mipmap thread panicked"))
            .collect()
    });
    parts.concat()
}

/// The surfaces' pictures as one texture array: each layer's slice with
/// its mipmaps, layer after layer. Their colours are read as they are
/// stored, as KOTOR's textures are.
pub struct Surfaces {
    pub size: u32,
    pub mips: u32,
    pub layers: u32,
    /// The colour, and the height in alpha.
    pub colour: Vec<u8>,
    /// The normal's X and Y (OpenGL) in RG, the roughness in B and the
    /// occlusion in A.
    pub pbr: Vec<u8>,
}

impl Surfaces {
    pub(crate) fn image(&self, data: &[u8]) -> Image {
        TextureArray {
            size: self.size,
            mips: self.mips,
            layers: self.layers,
            data: data.to_vec(),
        }
        .image()
    }
}

/// Square pictures of one size as a texture array, each with its mipmaps,
/// one after the other.
pub struct TextureArray {
    pub size: u32,
    pub mips: u32,
    pub layers: u32,
    pub data: Vec<u8>,
}

/// A cover layer's pictures: for each tile, its levels from the fewest
/// pieces to all of them, in a texture array of colours (with alpha) and
/// one of data: the normal's X and Y (OpenGL) in RG, the height in B and
/// each piece's rank in A, the order it fell in from 0 to 1. A level shows
/// the pieces whose rank is under its share.
pub struct Cover {
    /// Which of the ground's layers it is.
    pub layer: usize,
    /// Each level's share of the pieces, from 0 to 1.
    pub levels: Vec<f32>,
    pub tiles: u32,
    pub tile_m: f32,
    pub roughness: f32,
    pub height_m: f32,
    pub colour: TextureArray,
    pub data: TextureArray,
}

impl TextureArray {
    pub(crate) fn image(&self) -> Image {
        TextureArray { data: self.data.clone(), ..*self }.into_image()
    }

    pub(crate) fn into_image(self) -> Image {
        let mut image = Image::new_uninit(
            Extent3d {
                width: self.size,
                height: self.size,
                depth_or_array_layers: self.layers,
            },
            TextureDimension::D2,
            TextureFormat::Rgba8Unorm,
            // Only the graphics card reads it. The area keeps its own copy
            // of the pixels (`Surfaces`, `Cover`), from which it is made
            // again when the scene changes or a redo asks, so a copy kept
            // in the main world too held about 1 GB for nothing in 402dxn.
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.mip_level_count = self.mips;
        image.data = Some(self.data);
        image.texture_view_descriptor = Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..default()
        });
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            anisotropy_clamp: 8,
            ..default()
        });
        image
    }
}

/// An area's ground as the loader made it: the file, its mask and its
/// surfaces' pictures.
pub struct AreaGround {
    pub ground: Ground,
    pub mask: GroundMask,
    pub surfaces: Option<Surfaces>,
    pub cover: Option<Cover>,
    /// The stamps pressed into the floor (`ground_stamps`), when a mod has a
    /// stamps file for the area.
    pub stamps: Option<crate::ground_stamps::StampSet>,
}

impl AreaGround {
    fn params(&self, view: GroundView) -> GroundParams {
        let mut params = GroundParams {
            bounds: Vec4::new(
                self.mask.min.x,
                self.mask.min.y,
                1.0 / self.mask.cell,
                self.mask.cell,
            ),
            info: Vec4::new(
                self.mask.width as f32,
                self.mask.height as f32,
                view as u32 as f32,
                self.ground.layers.len() as f32,
            ),
            blend: Vec4::new(
                self.ground.blend_depth,
                self.ground.blend_soft,
                if self.surfaces.is_some() { 1.0 } else { 0.0 },
                self.ground.relief_m,
            ),
            cover: self
                .cover
                .as_ref()
                .map_or(Vec4::new(-1.0, 0.0, 0.0, 1.0), |c| {
                    Vec4::new(
                        c.layer as f32,
                        c.levels.len() as f32,
                        c.tiles as f32,
                        1.0 / c.tile_m,
                    )
                }),
            cover_levels: self.cover.as_ref().map_or(Vec4::ONE, |c| {
                let mut levels = Vec4::ONE;
                for (i, l) in c.levels.iter().enumerate() {
                    levels[i] = *l;
                }
                levels
            }),
            cover_look: Vec4::new(
                self.cover.as_ref().map_or(0.6, |c| c.roughness),
                COVER_TILE_SHARE,
                COVER_CONTACT,
                self.cover.as_ref().map_or(0.0, |c| c.height_m),
            ),
            look: Vec4::new(
                self.ground.shadow,
                self.ground.cavity,
                self.ground.variation,
                self.ground.wet_hollows,
            ),
            stamps: match &self.stamps {
                Some(s) if !s.stamps.is_empty() || s.boots.is_some() => Vec4::new(
                    1.0,
                    self.cover
                        .as_ref()
                        .map_or(0.0, |c| c.height_m)
                        .max(s.piece_top_m + s.rest_m.max(0.0) + 0.5 * self.ground.relief_m)
                        .max(1.0e-3),
                    s.rest_m,
                    // A debug view: `KJK_GROUND_STAMPS_DEBUG=1` paints each
                    // stamp in a bright colour by its slice of the atlas, and
                    // `2` draws every piece over the mud, none covered.
                    std::env::var("KJK_GROUND_STAMPS_DEBUG")
                        .ok()
                        .and_then(|v| v.parse::<f32>().ok())
                        .unwrap_or(0.0),
                ),
                _ => Vec4::ZERO,
            },
            ..GroundParams::default()
        };
        for (i, layer) in self.ground.layers.iter().enumerate() {
            params.colours[i] = Vec4::new(
                layer.map[0],
                layer.map[1],
                layer.map[2],
                if layer.kind == Kind::Cover { 1.0 } else { 0.0 },
            );
            if let Some([a, b]) = layer.shade {
                params.shade[i] = Vec4::new(a, b, 1.0, 0.0);
            }
            params.tiles[i] = 1.0 / layer.tile_m;
            if layer.kind == Kind::Surface {
                params.hex[i] = layer.hex.unwrap_or(0.0);
                params.hex_turns[i] = layer.hex_turn;
                if layer.height_m < self.ground.relief_m {
                    params.relief_room[i] = 1.0 - layer.height_m / self.ground.relief_m;
                }
            }
        }
        params.loose = Vec4::from_array(self.ground.loose_layers());
        params.sand_look = self.ground.sand_look;
        params.hex_look = Vec4::new(
            self.ground.hex_turn,
            self.ground.hex_contrast,
            self.ground.sand_wind[0],
            self.ground.sand_wind[1],
        );
        params.wander = Vec4::new(
            self.ground.variation_m,
            self.ground.variation_rough,
            self.ground.far_fade,
            self.ground.specular_aa,
        );
        for (i, (_, look)) in self.ground.prints.iter().enumerate() {
            for (k, row) in look.rows().into_iter().enumerate() {
                params.print_looks[i * crate::surface_ground::PRINT_ROWS + k] =
                    Vec4::from_array(row);
            }
        }
        params.far = Vec4::new(
            self.ground.far_fade_m[0],
            self.ground.far_fade_m[1],
            self.ground.variation_large_m,
            self.ground.variation_large,
        );
        if let Some(sand) = &self.ground.sand {
            [
                params.sand_field,
                params.sand_reach,
                params.sand_shape,
                params.sand_light,
                params.sand_grain,
                params.sand_colour,
                params.sand_print,
                params.sand_spill,
            ] = sand.params();
            params.sand_layer = sand.layer();
            params.sand_sun = Vec4::new(self.ground.sand_low_sun(), 0.0, 0.0, 0.0);
        }
        if let Some(turn) = self.ground.dunes.as_ref().and_then(|d| d.turn) {
            params.dune_turn = turn.rows();
        }
        for (row, wake) in params.sand_wakes.iter_mut().zip(&self.ground.sand_wakes) {
            *row = wake.row();
        }
        if let Some(rise) = &self.ground.sand_rise {
            params.sand_rise = rise.rows();
        }
        if let Some(lines) = &self.ground.line_map {
            params.lines = lines.rows();
        }
        params
    }
}

fn sand_low_sun_deg() -> f32 {
    35.0
}

/// What the main surface shader reads of the ground (`GroundParams` in
/// `odyssey_ground.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct GroundParams {
    /// xy: the mask's corner (game X and Y), z: 1 over the cell's side,
    /// w: the cell's side in metres.
    pub bounds: Vec4,
    /// x, y: the mask's cells across and along, z: the view
    /// (`GroundView`), w: how many layers there are.
    pub info: Vec4,
    /// Each layer's colour in the map view, and in w 1 for a cover layer.
    pub colours: [Vec4; MAX_LAYERS],
    /// Each layer's shade: x, y the lightmap's brightness where it grows
    /// fully and where it stops, z 1 when it grows only in shade.
    pub shade: [Vec4; MAX_LAYERS],
    /// One over the metres each layer's picture covers.
    pub tiles: Vec4,
    /// x: how much a surface's height counts where surfaces meet, y: how
    /// close to the highest surface another is still mixed in, z: 1 when
    /// the surfaces have pictures, w: how deep the relief goes in metres.
    pub blend: Vec4,
    /// x: how dark the relief's shadows are, y: how much darker its
    /// hollows are, z: how much the colour wanders, w: how wet its hollows
    /// are.
    pub look: Vec4,
    /// The cover's pictures: x which layer they are (-1 for none), y how
    /// many levels, z how many tiles, w one over the metres a tile covers.
    pub cover: Vec4,
    /// Each level's share of the cover's pieces.
    pub cover_levels: Vec4,
    /// x the cover's roughness, y the share of the cover each tile shows,
    /// z how dark the cover's shadow on the ground under it is, w how high
    /// its pieces stand over the face in metres.
    pub cover_look: Vec4,
    /// Rock walls (`surface_walls`): x 1 when the faces are rock walls,
    /// whose first surface is projected from the world's three axes, y how
    /// sharply the projections part, z how much their heights decide where
    /// one gives way to another, w how far each hex tile may turn (under 0
    /// without hex tiling). All 0 on floors.
    pub wall: Vec4,
    /// A rock wall's large picture (the second surface, `tiles.y` repeats a
    /// metre): x 1 when it has one, y how much its light and dark scale the
    /// colour, z how much its tilt adds to the normal; w how many of the
    /// rock's repeats its hex tiles are across. All 0 on floors.
    pub wall_macro: Vec4,
    /// A rock wall's stains, lichen and moss: x how much lichen crusts its
    /// drier rock, y how dark its rain stains are, z how much moss grows on its
    /// ledges, w which surface the moss is (`tiles.z` its repeats a metre).
    /// All 0 on floors.
    pub wall_wet: Vec4,
    /// Each layer's hexagons, in repeats of its picture (`Layer::hex`), 0
    /// for a picture sampled plainly.
    pub hex: Vec4,
    /// x the file's share of a full turn each hexagon may turn
    /// (`Ground::hex_turn`; the shader reads `hex_turns`), y how sharply the higher picture wins where
    /// hexagons meet (`Ground::hex_contrast`). The last two components hold `Ground::sand_wind`.
    pub hex_look: Vec4,
    /// x the metres of the patches over which the colour and the roughness
    /// wander (`Ground::variation_m`), y how far the roughness wanders
    /// (`Ground::variation_rough`), z how much the relief fades far away
    /// (`Ground::far_fade`, between the distances of `far`), w how much its glints widen with the pixel's
    /// footprint (`Ground::specular_aa`).
    pub wander: Vec4,
    /// The floor shape bake's water map (`GROUND_WATER`): x and y the game
    /// X and Y of its first cell's corner, z and w one over its width and
    /// height in metres. All 0 without one.
    pub water: Vec4,
    /// x the metres of water a texel of 1 stands for, y 1 where a water map
    /// is bound, z and w its width and height in cells.
    pub water_look: Vec4,
    /// The stamps (`ground_stamps`): x 1 when the floor has some, y the
    /// metres the canvas's piece height (its G) stands for at 1, the highest
    /// of the cover's pieces and the stamps' pieces, z how far over the mud's
    /// mean height the pieces rest. All 0 without stamps.
    pub stamps: Vec4,
    /// How far each surface layer's hexagons may turn, as a share of a full
    /// turn (`Layer::hex_turn`).
    pub hex_turns: Vec4,
    /// x and y the metres from the camera where the relief's far fade
    /// starts and where it is full (`Ground::far_fade_m`), z the metres of
    /// the colour's larger wandering patches and w how much it wanders over
    /// them (`Ground::variation_large`, 0 for off). All 0 without a ground.
    pub far: Vec4,
    /// The print looks of `Ground::prints`, five rows each
    /// (`PrintLook::rows`): the first is the engine's own `mud`. All 0
    /// without a ground.
    pub print_looks: [Vec4; crate::surface_ground::PRINT_ROWS * MAX_PRINT_LOOKS],
    /// The share of the relief range over each surface layer's highest
    /// grains (`Layer::height_m`): its picture's height is multiplied by
    /// one minus it. 0 by default, so the picture uses the whole range.
    pub relief_room: Vec4,
    /// The sand's ripples and look (`sand_relief::Sand::params`): its
    /// field's place, its fades, its shape, its light, its grain, its
    /// colour and its prints. All 0 without a `[sand]` table.
    pub sand_field: Vec4,
    pub sand_reach: Vec4,
    pub sand_shape: Vec4,
    pub sand_light: Vec4,
    pub sand_grain: Vec4,
    pub sand_colour: Vec4,
    pub sand_print: Vec4,
    pub sand_spill: Vec4,
    /// The second wind that turns the dunes (`dunes::Turn::rows`): x and y
    /// its direction, z and w a game X and Y near the line where the winds
    /// meet; then x the metres that line is moved, y the square of the
    /// metres of the change, z 1 where there is a second wind. All 0
    /// without one.
    pub dune_turn: [Vec4; 2],
    /// Each obstacle's wind shadow on the sand
    /// (`sand_relief::SandWake::row`): x and y its game X and Y, z the
    /// wake's half width, w its length, 0 for no wake.
    pub sand_wakes: [Vec4; crate::sand_relief::MAX_WAKES],
    /// The real height of the sand's swells (`sand_rise::SandRise::rows`):
    /// x the highest crest in metres, y and z where they fade out; then two
    /// rows for each flat place. All 0 without a `[sand_rise]` table.
    pub sand_rise: [Vec4; 1 + 2 * crate::sand_rise::MAX_CLEAR],
    /// Where the sand's maps lie and how high they reach
    /// (`sand_relief::Sand::layer`).
    pub sand_layer: Vec4,
    /// x `Ground::sand_low_sun`.
    pub sand_sun: Vec4,
    /// The map of the distances to lines (`line_map::LineMap::rows`). All 0
    /// without a `[line_map]` table.
    pub lines: [Vec4; 6],
    /// `Ground::loose_layers`.
    pub loose: Vec4,
    /// `Ground::sand_look`.
    pub sand_look: crate::shading_file::SandLook,
}

/// Where the canvas's levels lie (`GroundCanvas` in `odyssey_ground.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct CanvasParams {
    /// x how many levels there are (0 with no canvas), y the texels across a
    /// level, z the margin in metres a point keeps from a level's edge.
    pub info: Vec4,
    /// Each level: xy the game X and Y of its square's corner, z its
    /// texel's side in metres, w one over the metres it covers.
    pub levels: [Vec4; CANVAS_MAX_LEVELS],
}

/// What the canvas's update pass needs from the main world each frame
/// (`game_render::ground_canvas`).
#[derive(Resource, Clone, Debug, Default, bevy::render::extract_resource::ExtractResource)]
#[extract_app(bevy::render::RenderApp)]
pub struct GroundCanvasFrame {
    pub prints: crate::footprints::Changes,
    /// Whether the floor reads a canvas: the area has a ground whose
    /// surfaces have pictures, and none of its layers grows only in shade.
    pub on: bool,
    /// The texels across a level, and how many levels there are.
    pub side: u32,
    pub levels: u32,
    /// The camera's place seen from above (game X and Y), and its direction
    /// seen from above, as long as the cosine of its pitch.
    pub camera: Vec2,
    pub ahead: Vec2,
    /// Counts the ground's uploads, so the levels are drawn again after one.
    pub generation: u32,
}

impl GroundCanvasFrame {
    /// The finest level's texel and the coarser ones', in metres.
    pub fn texel(level: u32) -> f32 {
        CANVAS_TEXEL_M * (1u32 << level) as f32
    }

    /// The corner of level `level`'s square, in that level's texels of the
    /// world: its centre lies ahead of the camera (`CANVAS_AHEAD`), snapped
    /// to steps of `CANVAS_TILE` texels.
    pub fn corner(&self, level: u32) -> IVec2 {
        let texel = Self::texel(level);
        let half = 0.5 * self.side as f32 * texel;
        let centre = self.camera + self.ahead * (CANVAS_AHEAD * half);
        let tile = CANVAS_TILE as f32;
        let corner = (centre / texel - Vec2::splat(0.5 * self.side as f32)) / tile;
        corner.floor().as_ivec2() * CANVAS_TILE as i32
    }

    /// The params the floor reads for levels with corners `corners`.
    pub fn params(&self, corners: &[IVec2]) -> CanvasParams {
        let mut params = CanvasParams {
            info: Vec4::new(corners.len() as f32, self.side as f32, CANVAS_MARGIN_M, 0.0),
            ..CanvasParams::default()
        };
        for (level, corner) in corners.iter().enumerate() {
            let texel = Self::texel(level as u32);
            params.levels[level] = Vec4::new(
                corner.x as f32 * texel,
                corner.y as f32 * texel,
                texel,
                1.0 / (self.side as f32 * texel),
            );
        }
        params
    }
}

/// The texels across a level of the canvas, 0 for none, and how many levels
/// reach `CANVAS_REACH_M`.
fn canvas_size() -> (u32, u32) {
    // A debug switch: `KJK_GROUND_CANVAS=1024`, `2048` or `off`.
    let side = match std::env::var("KJK_GROUND_CANVAS").as_deref() {
        Ok("off" | "0") => 0,
        Ok("1024") => 1024,
        Ok("2048") => 2048,
        _ => CANVAS_SIDE,
    };
    if side == 0 {
        return (0, 0);
    }
    let mut levels = 1;
    while 0.5 * side as f32 * GroundCanvasFrame::texel(levels - 1) < CANVAS_REACH_M
        && (levels as usize) < CANVAS_MAX_LEVELS
    {
        levels += 1;
    }
    (side, levels)
}

impl AreaGround {
    /// Whether the floor may read a canvas: its surfaces have pictures, and
    /// no layer grows only in shade, which the canvas's pass, seeing the
    /// floor from above, cannot read from the rooms' lightmaps.
    pub fn canvas_allowed(&self) -> bool {
        self.surfaces.is_some() && self.ground.layers.iter().all(|l| l.shade.is_none())
    }
}

/// The canvas's levels as one array image, or one texel when there is none.
fn canvas_image(side: u32, levels: u32) -> Image {
    use bevy::render::render_resource::TextureUsages;
    let (side, levels) = if side == 0 { (1, 1) } else { (side, levels) };
    let mut image = Image::new_uninit(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: levels,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING | TextureUsages::COPY_DST;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image
}

/// Where the camera is for the canvas, and the canvas's image when its size
/// changes. Runs once the camera's transform is final for the frame.
fn plan_canvas(
    primary: crate::scene::PrimaryScene,
    cameras: Query<&GlobalTransform, With<crate::scene::FlyCamera>>,
    mut frame: ResMut<GroundCanvasFrame>,
    mut images: ResMut<Assets<Image>>,
    mut made: Local<Option<(u32, u32)>>,
) {
    let allowed = primary
        .get()
        .and_then(|s| s.ground.as_ref())
        .is_some_and(|g| g.canvas_allowed());
    let (side, levels) = if allowed { canvas_size() } else { (0, 0) };
    if *made != Some((side, levels)) {
        replace_shared(&mut images, &GROUND_CANVAS, canvas_image(side, levels));
        *made = Some((side, levels));
    }
    let camera = cameras.iter().next();
    frame.on = side > 0 && camera.is_some();
    frame.side = side;
    frame.levels = levels;
    if let Some(camera) = camera {
        // Seen from above: game X is Bevy X, game Y is Bevy -Z.
        let at = camera.translation();
        let forward = camera.forward();
        frame.camera = Vec2::new(at.x, -at.z);
        frame.ahead = Vec2::new(forward.x, -forward.z);
    }
}

/// How the floors the ground takes over are drawn.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum GroundView {
    /// The ground's layers drawn as they are meant to be.
    #[default]
    Off = 0,
    /// Each cell in the colour of its strongest layer, unlit.
    Masks = 1,
    /// The lightmap's brightness under the ground, as a ramp of colours
    /// from blue (dark) to red (0.5 and over), to set the layers' shade by.
    Shade = 2,
    /// KOTOR's own texture, to compare with.
    Kotor = 3,
}

impl GroundView {
    pub fn parse(word: &str) -> Option<GroundView> {
        match word {
            "off" => Some(GroundView::Off),
            "masks" | "map" => Some(GroundView::Masks),
            "shade" => Some(GroundView::Shade),
            "kotor" => Some(GroundView::Kotor),
            _ => None,
        }
    }
}

/// A placeholder for the surfaces' pictures: one grey texel.
pub(crate) fn empty_surfaces() -> Image {
    Surfaces {
        size: 1,
        mips: 1,
        layers: 1,
        colour: Vec::new(),
        pbr: Vec::new(),
    }
    .image(&[128; 4])
}

/// A blank water map.
fn empty_water() -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::R8Unorm,
        RenderAssetUsages::default(),
    );
    image.data = Some(vec![0]);
    image
}

/// The floor shape bake's water map as a texture, blended between cells.
fn water_image(water: &crate::floor_bake::Water) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: water.place.width,
            height: water.place.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::R8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(water.depth.clone());
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// A placeholder mask: one empty cell.
pub fn empty_image() -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.data = Some(vec![0; 4]);
    image
}

/// The pictures a system uploaded last, known by the `Arc` that holds
/// them, so a scene spawned again with the same pictures (`redo`) does not
/// upload them again.
pub(crate) struct Uploaded<T>(Option<Option<std::sync::Weak<T>>>);

impl<T> Default for Uploaded<T> {
    fn default() -> Self {
        Uploaded(None)
    }
}

impl<T> Uploaded<T> {
    /// Whether `now` holds other pictures than the last upload. They are
    /// then noted as uploaded. The `Weak` keeps the last allocation, so a
    /// new `Arc` cannot take its address.
    pub(crate) fn renew(&mut self, now: Option<&Arc<T>>) -> bool {
        let same = self.0.as_ref().is_some_and(|last| match (last, now) {
            (None, None) => true,
            (Some(last), Some(now)) => std::ptr::eq(last.as_ptr(), Arc::as_ptr(now)),
            _ => false,
        });
        if !same {
            self.0 = Some(now.map(Arc::downgrade));
        }
        !same
    }
}

/// Uploads the loaded area's mask and its params, when the scene changes
/// or a redo asks (`redo::AreaUploads`), and the params again when the view
/// changes.
fn update_ground(
    primary: crate::scene::PrimaryScene,
    view: Res<GroundView>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut uploaded: Local<Uploaded<AreaGround>>,
    uploads: Option<Res<crate::redo::AreaUploads>>,
    mut canvas: ResMut<GroundCanvasFrame>,
) {
    let Some(scene) = primary.get() else { return };
    let again = primary.is_changed() || uploads.is_some_and(|uploads| uploads.is_changed());
    if !(again || view.is_changed()) {
        return;
    }
    let ground: Option<&Arc<AreaGround>> = scene.ground.as_ref();
    if again {
        // The canvas is drawn again from what is uploaded now.
        canvas.generation = canvas.generation.wrapping_add(1);
    }
    if again && uploaded.renew(ground) {
        let image = ground.map_or_else(empty_image, |g| g.mask.image());
        replace_shared(&mut images, &GROUND_MASK, image);
        let cover = ground.and_then(|g| g.cover.as_ref());
        replace_shared(
            &mut images,
            &GROUND_COVER,
            cover.map_or_else(empty_surfaces, |c| c.colour.image()),
        );
        replace_shared(
            &mut images,
            &GROUND_COVER_DATA,
            cover.map_or_else(empty_surfaces, |c| c.data.image()),
        );
        let surfaces = ground.and_then(|g| g.surfaces.as_ref());
        let colour = surfaces.map_or_else(empty_surfaces, |s| s.image(&s.colour));
        let pbr = surfaces.map_or_else(empty_surfaces, |s| s.image(&s.pbr));
        replace_shared(&mut images, &GROUND_SURFACES, colour);
        replace_shared(&mut images, &GROUND_SURFACES_PBR, pbr);
        let stamps = ground.and_then(|g| g.stamps.as_ref());
        replace_shared(
            &mut images,
            &crate::ground_stamps::GROUND_STAMP_PICTURES,
            stamps.map_or_else(empty_surfaces, |s| s.colour.image()),
        );
        replace_shared(
            &mut images,
            &crate::ground_stamps::GROUND_STAMP_DATA,
            stamps.map_or_else(empty_surfaces, |s| s.data.image()),
        );
        let ripples = ground.and_then(|g| g.ground.sand.as_ref());
        replace_shared(
            &mut images,
            &crate::sand_relief::SAND_RIPPLES,
            ripples.map_or_else(crate::sand_relief::no_ripples, |s| s.field.image()),
        );
        for (handle, image) in crate::sand_relief::maps(ripples.map(|s| s.field.width)) {
            replace_shared(&mut images, &handle, image);
        }
        let lines = ground.and_then(|g| g.ground.line_map.as_ref());
        replace_shared(
            &mut images,
            &crate::line_map::GROUND_LINES,
            lines.map_or_else(crate::line_map::no_lines, |l| l.image()),
        );
        if let Some(mut buffer) = buffers.get_mut(&crate::ground_stamps::GROUND_STAMPS) {
            let bytes = stamps.map_or_else(crate::ground_stamps::no_stamps, |s| s.buffer());
            let _ = crate::shader_data::replace_bytes(&mut buffer, bytes);
        }
    }
    let water = scene.floor_shapes.as_ref().and_then(|f| f.water.as_ref());
    if again {
        replace_shared(&mut images, &GROUND_WATER, water.map_or_else(empty_water, water_image));
    }
    let mut params = ground.map_or_else(GroundParams::default, |g| g.params(*view));
    if let Some(w) = water {
        let p = w.place;
        params.water = Vec4::new(
            p.min[0],
            p.min[1],
            1.0 / (p.cell_m * p.width as f32),
            1.0 / (p.cell_m * p.height as f32),
        );
        params.water_look = Vec4::new(p.step_m * 255.0, 1.0, p.width as f32, p.height as f32);
    }
    if let Some(mut buffer) = buffers.get_mut(&GROUND_PARAMS) {
        crate::shader_data::set(&mut buffer, &params);
    }
}

/// The ground's placeholders and its upload.
pub struct GroundPlugin;

impl Plugin for GroundPlugin {
    fn build(&self, app: &mut App) {
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&GROUND_MASK, empty_image());
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&GROUND_SURFACES, empty_surfaces());
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&GROUND_SURFACES_PBR, empty_surfaces());
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&GROUND_WATER, empty_water());
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&crate::line_map::GROUND_LINES, crate::line_map::no_lines());
        let _ = app.world_mut().resource_mut::<Assets<Image>>().insert(
            &crate::sand_relief::SAND_RIPPLES,
            crate::sand_relief::no_ripples(),
        );
        for (handle, image) in crate::sand_relief::maps(None) {
            let _ = app
                .world_mut()
                .resource_mut::<Assets<Image>>()
                .insert(&handle, image);
        }
        for handle in [
            &GROUND_COVER,
            &GROUND_COVER_DATA,
            &crate::ground_stamps::GROUND_STAMP_PICTURES,
            &crate::ground_stamps::GROUND_STAMP_DATA,
        ] {
            let _ = app
                .world_mut()
                .resource_mut::<Assets<Image>>()
                .insert(handle, empty_surfaces());
        }
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &GROUND_PARAMS,
                crate::shader_data::buffer_of(&GroundParams::default()),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &GROUND_CANVAS_PARAMS,
                crate::shader_data::buffer_of(&CanvasParams::default()),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &crate::ground_stamps::GROUND_STAMPS,
                ShaderBuffer::new(
                    crate::ground_stamps::no_stamps(),
                    RenderAssetUsages::default(),
                ),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&GROUND_CANVAS, canvas_image(0, 0));
        app.init_resource::<GroundView>()
            .init_resource::<GroundCanvasFrame>()
            .init_resource::<crate::sand_relief::SandPrints>()
            .init_resource::<crate::sand_gust::SandGustNow>()
            .add_plugins(crate::creature_prints::CreaturePrintsPlugin)
            .add_plugins(bevy::render::extract_resource::ExtractResourcePlugin::<
                GroundCanvasFrame,
            >::default())
            .add_systems(
                Update,
                update_ground.run_if(crate::scene::has_primary_scene),
            )
            .add_systems(
                PostUpdate,
                (
                    plan_canvas.after(bevy::transform::TransformSystems::Propagate),
                    crate::footprints::update,
                )
                    .chain(),
            );
    }
}
