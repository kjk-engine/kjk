//! The flora system: the plants of an open area, in layers, as the area's
//! flora file lists them (the section "The flora system" of
//! `docs/research/2026-12-12-youtube-grass-technique.md`).
//!
//! Each area may have one file, `flora/<area>.toml` in a mod folder of the
//! profile, which the area's remaster data reads (`area_data`). It names
//! the sheet of plant pictures, the kinds of plant cut from it, and the
//! layers: per layer its plants, their size, its density per Grass Density
//! setting, where it grows (the walkmesh's grass faces, or the room meshes
//! beside the walkmesh), and the rules that choose each tuft's plant
//! (`flora_rules`). A file may instead say `same_as = "<other>"` and use
//! another area's file. The engine knows no area by name.
//!
//! An area without a file draws KOTOR's own grass. The flora is drawn only
//! on the Ultra path (`grass::GrassContact`), so Classic lighting always
//! draws KOTOR's own grass. `KJK_FLORA_VARIANT=<name>` reads
//! `<area>.<name>.toml` first, for a test.

use std::path::{Path, PathBuf};

use bevy::math::Vec2;
use serde::Deserialize;

use crate::flora_rules::{Expr, MEASURES, Names};

/// The most kinds of plant a file may list (`grass.wesl`'s `KINDS`).
pub const MOST_KINDS: usize = 32;

/// A plant whose top is above this height (metres) is "above the hip":
/// a layer's `clear_m` keeps such plants off paths, doors and triggers.
pub const HIP_M: f32 = 1.0;

/// How far a tuft's height may grow by its own variation (`grass.wesl`'s
/// `TUFT_TALLER`).
const TALLER: f32 = 1.22;

/// A tuft's chosen plant: none.
pub const NONE: u8 = 255;

/// The slot of `covered`, which every layer's rules may read after the
/// measures (`Place::covered`).
const COVERED: usize = MEASURES.len();

/// The slot of `green`, the ground's green edge measure, which every
/// layer's rules may read after `covered` (`Place::green`).
const GREEN: usize = MEASURES.len() + 1;

/// How high a layer's plants stand. It sets the colour of the layer in the
/// map pictures (`grass.wesl`'s flat colours) and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Height {
    Feet,
    Hips,
    Head,
    Above,
}

/// Where a layer grows.
#[derive(Clone, Debug, PartialEq)]
pub enum Ground {
    /// On the walkmesh's grass faces, as KOTOR's grass.
    Walkmesh,
    /// On the walkable faces of the walkmesh whose surface is one of
    /// `surfaces` (lowercase labels of surfacemat.2da, such as `dirt` and
    /// `grass`), and never on water. KOTOR's paths are such faces with no
    /// grass, so a layer that grows here can cover them (with the measure
    /// `track` to keep a worn track bare).
    Walk { surfaces: Vec<String> },
    /// On the faces of the rooms' drawn meshes whose texture starts with one
    /// of `textures`, no steeper than `min_up` (the faces' normal's height),
    /// and not over the walkmesh.
    Beside { textures: Vec<String>, min_up: f32 },
}

/// How a layer chooses a tuft's plant.
#[derive(Clone, Debug)]
pub enum Pick {
    /// The first plant whose `when` passes a number from 0 to 1 that stays
    /// with the tuft. A tuft no plant takes grows nothing.
    First,
    /// The tuft grows something with the chance `cover` gives (which may
    /// read `strongest`, the strongest plant's weight). Then the plants'
    /// weights to the `power` share the tuft out, so where two groups meet
    /// the stronger takes most of the tufts.
    Strongest { cover: Expr, power: i32 },
}

/// A kind of plant: a cell of the sheet.
#[derive(Clone, Debug)]
pub struct Kind {
    pub name: String,
    /// The sheet's cell, counted from the bottom left, row by row.
    pub cell: u32,
    /// The plant's height against the cell's (`cell_m`).
    pub scale: f32,
    /// It keeps its own colour; the area's colour sets only its brightness.
    pub pastel: bool,
    /// A card lies on the ground under it, showing the carpet seen from
    /// above (`carpet_cell`).
    pub carpet: bool,
    /// The cell its ground card shows, when not the file's `carpet_cell`.
    pub carpet_cell: Option<u32>,
    /// The cell of the plant seen from above. A card showing it lies
    /// across the plant at half its height, and fades in as the camera
    /// looks down on it.
    pub top_cell: Option<u32>,
    /// What the plant is drawn as.
    pub shape: KindShape,
    /// How much of the floor's colour under the plant it takes at its base,
    /// from 0 to 1. A piece that lies on the ground takes it all over.
    pub floor: f32,
    /// Its colour in the map pictures.
    pub map: [f32; 3],
    /// How it is shaded, so it reads as one solid plant (`Shading`).
    pub shading: Shading,
    /// How its fronds and leaves move in the wind (`Sway`).
    pub sway: Sway,
    /// How far about its point (metres, at size 1) a plant of this kind
    /// hides the soil seen from above: fully to half this distance, and not
    /// at all past it (`Flora::covers`, the rules' `covered`). 0, the
    /// default, hides none, as a grass card seen from above shows the soil
    /// between its blades.
    pub covers_m: f32,
}

/// How the fronds and leaves of a kind drawn as a real mesh move in the
/// wind. Each frond or leaf is found on the mesh when the kind is built: a
/// connected part of the mesh is one frond, and a part that floats, such as
/// a leaf blade apart from its stem, joins the part nearest to it and turns
/// with it as one stiff blade. Each frond turns about its own root by small
/// angles that grow toward its tip, so the plant's crown stays still. It
/// sways from side to side with its own timing and amount, dips a little in
/// the gusts, and its tip follows its base a moment later. The whole plant
/// tilts a little downwind in the gusts. Its leaflets flutter slightly
/// while a gust blows. Cards and blades keep their old motion and do not
/// read these values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sway {
    /// How far the whole plant tilts downwind in a full gust, in radians.
    pub lean: f32,
    /// How far a frond turns from side to side at its tip, in radians.
    pub bend: f32,
    /// How far a frond dips at its tip in a full gust, in radians.
    pub droop: f32,
    /// How many times a second a frond sways from side to side.
    pub speed: f32,
    /// How much one frond differs from the next in its amount and speed:
    /// 0 all alike, 1 up to half more or less.
    pub spread: f32,
    /// How far a leaflet's edge flutters in a full gust, as a share of the
    /// plant's height.
    pub flutter: f32,
    /// How many times a second a leaflet flutters.
    pub flutter_speed: f32,
    /// How far a frond tilts from side to side at its tip, in radians,
    /// mostly along the wind. `bend` turns a frond about the upright, which
    /// moves a frond that arches out, such as a fern's, but leaves an
    /// upright grass blade spinning in place. This tilt moves the blade.
    pub swing: f32,
}

impl Default for Sway {
    fn default() -> Sway {
        Sway {
            lean: 0.04,
            bend: 0.12,
            droop: 0.06,
            speed: 0.35,
            spread: 1.0,
            flutter: 0.004,
            flutter_speed: 1.6,
            swing: 0.0,
        }
    }
}

/// A kind's `sway` as the file writes it: each value it leaves out comes
/// from the file's own `sway`, then from `Sway::default`.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SwayToml {
    lean: Option<f32>,
    bend: Option<f32>,
    droop: Option<f32>,
    speed: Option<f32>,
    spread: Option<f32>,
    flutter: Option<f32>,
    flutter_speed: Option<f32>,
    swing: Option<f32>,
}

impl SwayToml {
    /// These values over `under`.
    fn over(self, under: Sway) -> Sway {
        Sway {
            lean: self.lean.unwrap_or(under.lean).clamp(0.0, 0.5),
            bend: self.bend.unwrap_or(under.bend).clamp(0.0, 0.5),
            droop: self.droop.unwrap_or(under.droop).clamp(0.0, 0.5),
            speed: self.speed.unwrap_or(under.speed).clamp(0.0, 4.0),
            spread: self.spread.unwrap_or(under.spread).clamp(0.0, 1.0),
            flutter: self.flutter.unwrap_or(under.flutter).clamp(0.0, 0.05),
            flutter_speed: self
                .flutter_speed
                .unwrap_or(under.flutter_speed)
                .clamp(0.0, 12.0),
            swing: self.swing.unwrap_or(under.swing).clamp(0.0, 0.5),
        }
    }
}

/// How a kind of plant is shaded. Each value is the strength of one trick
/// that gives a plant depth. What each trick needs from the plant (its
/// centre, height and reach) is measured on its shape when the kind is
/// built, so the same values work on meshes, blades and cards.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Shading {
    /// How dark the inside and the base of the plant are, as if the plant
    /// shaded itself, from 0 (no darkening) to 1 (black). A point keeps
    /// more light the higher it stands and the further out from the
    /// plant's middle it reaches.
    pub occlusion: f32,
    /// How much each point's normal bends outward from the plant's middle,
    /// from 0 (its own facing) to 1 (the facing of a ball the size of the
    /// plant). The whole plant then shades as one rounded mass, with a lit
    /// side and a side in shadow.
    pub round: f32,
    /// How much light passes through a leaf whose seen side faces away
    /// from the light, as through a thin leaf: 0 none, 1 as much as the
    /// light on its lit side.
    pub through: f32,
    /// How much lighter the plant's tips are, and darker its side near the
    /// stem, against its middle: 0.2 makes the tips 20% lighter and the
    /// stem side 20% darker.
    pub tips: f32,
    /// How much one plant's colour differs from the next one's: 1 is the
    /// grass's own spread of brightness, hue and dry tufts, 0 none.
    pub vary: f32,
    /// How much each leaf bulges in its middle and rolls down at its edges,
    /// from 0 (flat) to 1. The leaf's outline is the picture's alpha edge:
    /// how far each texel is from it is measured when the kind is built.
    pub relief: f32,
    /// How bright the soft highlight a leaf catches along its length is,
    /// from 0 (none) to 1. It follows the leaf's relief, and it shows under
    /// the sky's light as under a sun.
    pub sheen: f32,
    /// How much paler and greyer the back of a leaf is than its front, from
    /// 0 (the same) to 1 (grey). Only meshes have a back.
    pub back: f32,
    /// The back's brightness against the front's (1 the same), and its
    /// tint, multiplied in.
    pub back_bright: f32,
    pub back_tint: [f32; 3],
    /// How far (metres) a point of the plant looks toward the light for
    /// another plant, a rock or the ground in front of it in the picture,
    /// whose shadow it then takes: 1.5 for grass, longer for big leaves
    /// that shade each other from further away.
    pub shadow_reach: f32,
    /// How dark that shadow is at most, from 0 (none) to 1 (black).
    pub shadow: f32,
    /// How bright the plant is against its own colours, from 0 to 4: 1
    /// keeps them, 0.7 makes the plant 30% darker under the same light.
    /// Dxun's corridor (402dxn) dims its grass so that it does not glow
    /// brighter than the soil it grows on, which takes the same light.
    pub bright: f32,
}

impl Default for Shading {
    fn default() -> Shading {
        Shading {
            occlusion: 0.65,
            round: 0.7,
            through: 0.4,
            tips: 0.25,
            vary: 1.0,
            relief: 0.8,
            sheen: 0.2,
            back: 0.4,
            back_bright: 1.15,
            back_tint: [1.0; 3],
            shadow_reach: 1.5,
            shadow: 0.7,
            bright: 1.0,
        }
    }
}

/// A kind's `shading` as the file writes it: each value it leaves out comes
/// from the file's own `shading`, then from `Shading::default`.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ShadingToml {
    occlusion: Option<f32>,
    round: Option<f32>,
    through: Option<f32>,
    tips: Option<f32>,
    vary: Option<f32>,
    relief: Option<f32>,
    sheen: Option<f32>,
    back: Option<f32>,
    back_bright: Option<f32>,
    back_tint: Option<[f32; 3]>,
    shadow_reach: Option<f32>,
    shadow: Option<f32>,
    bright: Option<f32>,
}

impl ShadingToml {
    /// These values over `under`.
    fn over(self, under: Shading) -> Shading {
        Shading {
            occlusion: self.occlusion.unwrap_or(under.occlusion).clamp(0.0, 1.0),
            round: self.round.unwrap_or(under.round).clamp(0.0, 1.0),
            through: self.through.unwrap_or(under.through).clamp(0.0, 1.0),
            tips: self.tips.unwrap_or(under.tips).clamp(0.0, 0.9),
            vary: self.vary.unwrap_or(under.vary).clamp(0.0, 4.0),
            relief: self.relief.unwrap_or(under.relief).clamp(0.0, 1.0),
            sheen: self.sheen.unwrap_or(under.sheen).clamp(0.0, 1.0),
            back: self.back.unwrap_or(under.back).clamp(0.0, 1.0),
            back_bright: self
                .back_bright
                .unwrap_or(under.back_bright)
                .clamp(0.0, 4.0),
            back_tint: self
                .back_tint
                .unwrap_or(under.back_tint)
                .map(|c| c.clamp(0.0, 4.0)),
            shadow_reach: self
                .shadow_reach
                .unwrap_or(under.shadow_reach)
                .clamp(0.1, 6.0),
            shadow: self.shadow.unwrap_or(under.shadow).clamp(0.0, 1.0),
            bright: self.bright.unwrap_or(under.bright).clamp(0.0, 4.0),
        }
    }
}

/// What a kind of plant is drawn as.
#[derive(Clone, Debug, PartialEq)]
pub enum KindShape {
    /// Three curved cards cut from its cell of the sheet.
    Cards,
    /// A real mesh: each object of an OBJ file (Z up, metres, standing on
    /// its origin) is one variant, with its picture. `height_m` is the
    /// tallest variant's height. With `lie`, the piece lies on the ground
    /// and follows its slope, as a leaf, a twig or a pebble does.
    Mesh {
        obj: PathBuf,
        picture: PathBuf,
        height_m: f32,
        lie: bool,
        maps: LeafMaps,
    },
    /// Blades made here, with no picture, coloured as its cell of the sheet
    /// is: `count` blades to a plant, each `width` of the plant's height
    /// wide at its root.
    Blades { count: u32, width: f32 },
}

/// The maps of a mesh's leaves that its file names, each a picture laid
/// out as the mesh's colour picture is. A map left out leaves its part of
/// the look as it is without maps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LeafMaps {
    /// A tangent-space normal map (OpenGL's way: green points up the
    /// picture). It bends the leaf's normal on top of its relief.
    pub normal: Option<PathBuf>,
    /// How rough the leaf is, from black (glossy) to white (matte). A
    /// glossier leaf catches more sheen.
    pub roughness: Option<PathBuf>,
    /// How much light the leaf lets through, from black (none) to white
    /// (all of its kind's `through`).
    pub translucency: Option<PathBuf>,
}

impl LeafMaps {
    /// Whether it names any map.
    pub fn any(&self) -> bool {
        self.normal.is_some() || self.roughness.is_some() || self.translucency.is_some()
    }
}

impl KindShape {
    /// Whether it is drawn from the sheet's cells (`Cards`).
    pub fn is_cards(&self) -> bool {
        matches!(self, KindShape::Cards)
    }
}

/// A layer of plants.
#[derive(Clone, Debug)]
pub struct Layer {
    pub name: String,
    pub height: Height,
    /// Tufts per KOTOR tuft at the current Grass Density setting.
    pub count: f32,
    /// The tufts' size against KOTOR's.
    pub size: f32,
    /// The placement's seed: each layer has its own, so its tufts stand
    /// apart from the other layers'.
    pub seed: u32,
    pub ground: Ground,
    /// The values the rules define, in order, each into its slot.
    vars: Vec<(usize, Expr)>,
    /// How many slots the rules read.
    slots: usize,
    strongest: usize,
    pub pick: Pick,
    /// Each plant of the layer (an index of `Flora::kinds`) and its rule.
    grow: Vec<(u8, Expr)>,
    /// Per entry of `grow`: the chance (`keep`) that its plant, once
    /// chosen, stays. The tuft grows nothing where it does not. `None` keeps
    /// it always.
    keep: Vec<Option<Expr>>,
    /// Whole to `fade_m.0` metres from the camera, gone at `fade_m.1`.
    pub fade_m: (f32, f32),
    /// Past this distance (metres) each plant is drawn as one flat card
    /// turned to the camera.
    pub flat_from_m: Option<f32>,
    /// It casts shadows in the sun's shadow map (`flora_shadow`).
    pub shadows: bool,
    /// It fades out with a dither where it stands between the camera and
    /// the main character.
    pub camera_fade: bool,
    /// Its plants are as wide as their cells against their height, at every
    /// size. Off, their cards are one of KOTOR's quads wide at any height,
    /// as the first layers were drawn.
    pub widen: bool,
    /// Plants of this layer whose top is above the hip (`HIP_M`) keep this
    /// many metres from paths, doors and trigger zones.
    pub clear_m: f32,
    /// Keep these plants out of puddles deeper than this many metres.
    /// Omit for plants that can stand in shallow water.
    pub max_puddle_m: Option<f32>,
    /// Radius around the root to check against max_puddle_m, in metres.
    pub puddle_clearance_m: f32,
    /// Its rules read `covered`, so its plants are chosen after the plants
    /// of the layers taller than it (`Place::covered`).
    pub reads_covered: bool,
}

/// An area's flora, read from its file.
#[derive(Clone, Debug)]
pub struct Flora {
    /// The file it was read from.
    pub file: PathBuf,
    pub sheet: PathBuf,
    pub columns: u32,
    pub cell_m: f32,
    pub carpet_cell: u32,
    /// How much of the way each plant's colour turns toward the mean colour
    /// of the area's own grass texture (1 all the way).
    pub toward_area: f32,
    /// How much brighter than the area's colour the pastel kinds are.
    pub pastel_lift: f32,
    pub kinds: Vec<Kind>,
    pub layers: Vec<Layer>,
    pub wind: Wind,
    /// The area's ground file's green edge measure (`ground::Green`), which
    /// the rules read as `green`: 0 on the bare mud, 1 where the ground is
    /// fully green. With none, `green` reads 0.
    pub green: Option<crate::ground::Green>,
    /// Whether any rule reads `green`.
    pub reads_green: bool,
}

/// How the plants move in the wind at a distance. The motion of a plant
/// has two parts. The first is its lean and bend with the gusts that come
/// and go over the ground: the whole plant tilts downwind and its fronds
/// dip as a gust passes, and cards and blades are pushed along the wind.
/// The gusts are the same for neighbours a few metres apart, so a field
/// shows them as waves. This part goes on at every distance, to where the
/// plant fades out. The second part is each plant's own motion: its
/// fronds swaying from side to side and tilting with their own timing,
/// its leaflets fluttering, and its cards swinging on their own. This
/// part fades out between the two distances of `own_fade_m`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    /// Each plant's own motion is whole to the first distance (metres
    /// from the camera) and gone at the second.
    pub own_fade_m: (f32, f32),
    /// How strongly the plants past `own_fade_m` lean with the gusts, as a
    /// share of the lean that near plants have: 1 the same, 0 still.
    /// Between the two distances it changes from the near plants' lean to
    /// this as the own motion fades, slowly at both ends.
    pub far_lean: f32,
    /// Whether the plants feel the gusts of the area's wind (`area_wind`), as
    /// the trees and the cloth do, or gusts of their own. Without a value they
    /// do where the area's look or ground file sets its wind.
    pub shared: Option<bool>,
}

impl Default for Wind {
    fn default() -> Wind {
        Wind {
            own_fade_m: (10.0, 20.0),
            far_lean: 1.0,
            shared: None,
        }
    }
}

/// The file's `wind` table: each value it leaves out comes from
/// `Wind::default`.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WindToml {
    own_fade_m: Option<[f32; 2]>,
    far_lean: Option<f32>,
    shared: Option<bool>,
}

impl WindToml {
    fn wind(self) -> Wind {
        let base = Wind::default();
        let [near, far] = self
            .own_fade_m
            .unwrap_or([base.own_fade_m.0, base.own_fade_m.1]);
        // A value that is not a number takes the default's.
        let or = |value: f32, default: f32| if value.is_finite() { value } else { default };
        let near = or(near, base.own_fade_m.0).clamp(0.0, 199.9);
        let far = or(far, base.own_fade_m.1).max(near + 0.1).min(200.0);
        let far_lean = or(self.far_lean.unwrap_or(base.far_lean), base.far_lean);
        Wind {
            own_fade_m: (near, far),
            far_lean: far_lean.clamp(0.0, 2.0),
            shared: self.shared,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileToml {
    same_as: Option<String>,
    sheet: Option<String>,
    columns: Option<u32>,
    cell_m: Option<f32>,
    carpet_cell: Option<u32>,
    toward_area: Option<f32>,
    pastel_lift: Option<f32>,
    #[serde(default)]
    shading: ShadingToml,
    #[serde(default)]
    sway: SwayToml,
    #[serde(default)]
    wind: WindToml,
    #[serde(default)]
    vars: Vec<String>,
    #[serde(default)]
    kinds: Vec<KindToml>,
    #[serde(default)]
    layers: Vec<LayerToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KindToml {
    name: String,
    cell: u32,
    #[serde(default = "one")]
    scale: f32,
    #[serde(default)]
    pastel: bool,
    #[serde(default)]
    carpet: bool,
    carpet_cell: Option<u32>,
    top_cell: Option<u32>,
    /// An OBJ file under the remaster's root, and its picture.
    mesh: Option<String>,
    picture: Option<String>,
    /// A mesh's leaf maps (`LeafMaps`), under the remaster's root.
    normal_map: Option<String>,
    roughness_map: Option<String>,
    translucency_map: Option<String>,
    #[serde(default)]
    lie: bool,
    blades: Option<BladesToml>,
    #[serde(default)]
    floor: f32,
    #[serde(default = "white")]
    map: [f32; 3],
    #[serde(default)]
    shading: ShadingToml,
    #[serde(default)]
    sway: SwayToml,
    #[serde(default)]
    covers_m: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BladesToml {
    count: u32,
    #[serde(default = "blade_width")]
    width: f32,
}

fn blade_width() -> f32 {
    0.02
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DensityToml {
    normal: f32,
    dense: Option<f32>,
    very_dense: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GrowToml {
    kind: String,
    when: String,
    /// The chance from 0 to 1 that the plant, once chosen, stays. It can
    /// leave a piece out where the soil is hidden (`covered`) without
    /// moving the layer's other plants.
    keep: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerToml {
    name: String,
    height: Height,
    density: DensityToml,
    #[serde(default = "one")]
    size: f32,
    #[serde(default)]
    seed: u32,
    #[serde(default)]
    beside: Option<Vec<String>>,
    #[serde(default)]
    walk: Option<Vec<String>>,
    #[serde(default = "steepest_beside")]
    beside_min_up: f32,
    #[serde(default)]
    vars: Vec<String>,
    pick: String,
    cover: Option<String>,
    #[serde(default = "four")]
    power: i32,
    grow: Vec<GrowToml>,
    #[serde(default = "kotor_fade")]
    fade_m: [f32; 2],
    flat_from_m: Option<f32>,
    #[serde(default)]
    shadows: bool,
    #[serde(default)]
    camera_fade: bool,
    #[serde(default = "yes")]
    widen: bool,
    #[serde(default)]
    clear_m: f32,
    max_puddle_m: Option<f32>,
    #[serde(default)]
    puddle_clearance_m: f32,
}

fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.0
}
fn four() -> i32 {
    4
}
fn white() -> [f32; 3] {
    [1.0; 3]
}
fn steepest_beside() -> f32 {
    0.75
}
/// KOTOR's grass fades from 15 m to 30 m (`grass::NEAR_M`, `FAR_M`).
fn kotor_fade() -> [f32; 2] {
    [15.0, 30.0]
}

/// The file of area `area` under `root`, following `same_as`, with
/// `variant` (`KJK_FLORA_VARIANT`) tried first.
pub(crate) fn file_of(root: &Path, area: &str, variant: Option<&str>) -> Option<PathBuf> {
    let folder = root.join("flora");
    let area = area.to_ascii_lowercase();
    variant
        .map(|v| folder.join(format!("{area}.{v}.toml")))
        .filter(|p| p.is_file())
        .or_else(|| Some(folder.join(format!("{area}.toml"))).filter(|p| p.is_file()))
}

impl Flora {
    /// Reads `file` (under the remaster's `root`).
    pub fn read(root: &Path, file: &Path, density: f32) -> Result<Flora, String> {
        let mut file = file.to_path_buf();
        for _ in 0..4 {
            let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
            let parsed: FileToml = toml::from_str(&text).map_err(|e| e.to_string())?;
            if let Some(other) = &parsed.same_as {
                file = file.with_file_name(format!("{other}.toml"));
                continue;
            }
            return Flora::from_toml(root, file, parsed, density);
        }
        Err("`same_as` goes round in a circle".into())
    }

    fn from_toml(root: &Path, file: PathBuf, t: FileToml, density: f32) -> Result<Flora, String> {
        let sheet = root.join(t.sheet.ok_or("no `sheet`")?);
        if t.kinds.len() > MOST_KINDS {
            return Err(format!("{} kinds, at most {MOST_KINDS}", t.kinds.len()));
        }
        let columns = t.columns.unwrap_or(4).max(1);
        let cells = columns * columns;
        let shading = t.shading.over(Shading::default());
        let sway = t.sway.over(Sway::default());
        let kinds: Vec<Kind> = t
            .kinds
            .into_iter()
            .map(|k| {
                if k.cell >= cells {
                    return Err(format!("kind `{}`: cell {} of {cells}", k.name, k.cell));
                }
                if k.carpet_cell.is_some_and(|c| c >= cells) {
                    return Err(format!("kind `{}`: carpet cell of {cells}", k.name));
                }
                if k.top_cell.is_some_and(|c| c >= cells) {
                    return Err(format!("kind `{}`: top cell of {cells}", k.name));
                }
                let maps = LeafMaps {
                    normal: k.normal_map.as_ref().map(|m| root.join(m)),
                    roughness: k.roughness_map.as_ref().map(|m| root.join(m)),
                    translucency: k.translucency_map.as_ref().map(|m| root.join(m)),
                };
                if maps.any() && k.mesh.is_none() {
                    return Err(format!("kind `{}`: only a mesh takes leaf maps", k.name));
                }
                let shape = match (k.mesh, k.blades) {
                    (Some(_), Some(_)) => {
                        return Err(format!("kind `{}`: a mesh or blades, not both", k.name));
                    }
                    (Some(mesh), None) => {
                        let obj = root.join(mesh);
                        let picture = root.join(
                            k.picture
                                .ok_or(format!("kind `{}`: a mesh needs a `picture`", k.name))?,
                        );
                        let height_m = obj_height(&obj)
                            .map_err(|e| format!("kind `{}`: {}: {e}", k.name, obj.display()))?;
                        KindShape::Mesh {
                            obj,
                            picture,
                            height_m,
                            lie: k.lie,
                            maps,
                        }
                    }
                    (None, Some(b)) => KindShape::Blades {
                        count: b.count.clamp(1, 256),
                        width: b.width.max(0.001),
                    },
                    (None, None) => KindShape::Cards,
                };
                Ok(Kind {
                    name: k.name,
                    cell: k.cell,
                    scale: k.scale,
                    pastel: k.pastel,
                    carpet: k.carpet,
                    carpet_cell: k.carpet_cell,
                    top_cell: k.top_cell,
                    shape,
                    floor: k.floor.clamp(0.0, 1.0),
                    map: k.map,
                    shading: k.shading.over(shading),
                    sway: k.sway.over(sway),
                    covers_m: if k.covers_m.is_finite() {
                        k.covers_m.clamp(0.0, 10.0)
                    } else {
                        0.0
                    },
                })
            })
            .collect::<Result<_, _>>()?;
        let kind_of = |name: &str| {
            kinds
                .iter()
                .position(|k| k.name == name)
                .map(|i| i as u8)
                .ok_or(format!("no kind named `{name}`"))
        };
        let mut shared = Names::new();
        let covered = shared.define("covered");
        debug_assert_eq!(covered, COVERED);
        let green = shared.define("green");
        debug_assert_eq!(green, GREEN);
        let mut reads_green = false;
        let mut shared_vars = Vec::new();
        for line in &t.vars {
            shared_vars.push(definition(line, &mut shared)?);
        }
        let layers = t
            .layers
            .into_iter()
            .map(|l| {
                let mut names = shared.clone();
                let mut vars = shared_vars.clone();
                for line in &l.vars {
                    vars.push(definition(line, &mut names)?);
                }
                let strongest = names.define("strongest");
                let grow = l
                    .grow
                    .iter()
                    .map(|g| {
                        Ok((
                            kind_of(&g.kind)?,
                            Expr::parse(&g.when, &names)
                                .map_err(|e| format!("layer `{}`: {e}", l.name))?,
                        ))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let keep = l
                    .grow
                    .iter()
                    .map(|g| {
                        g.keep
                            .as_deref()
                            .map(|k| {
                                Expr::parse(k, &names)
                                    .map_err(|e| format!("layer `{}`: {e}", l.name))
                            })
                            .transpose()
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let pick = match l.pick.as_str() {
                    "first" => Pick::First,
                    "strongest" => Pick::Strongest {
                        cover: Expr::parse(l.cover.as_deref().unwrap_or("strongest"), &names)
                            .map_err(|e| format!("layer `{}`: {e}", l.name))?,
                        power: l.power,
                    },
                    other => return Err(format!("layer `{}`: no pick `{other}`", l.name)),
                };
                let count = if density <= 1.0 {
                    l.density.normal * density
                } else if density <= 2.0 {
                    l.density.dense.unwrap_or(l.density.normal * 2.0) * density / 2.0
                } else {
                    l.density.very_dense.unwrap_or(l.density.normal * 4.0) * density / 4.0
                };
                let ground = match (l.beside, l.walk) {
                    (Some(_), Some(_)) => {
                        return Err(format!("layer `{}`: `beside` or `walk`, not both", l.name));
                    }
                    (None, Some(surfaces)) => Ground::Walk {
                        surfaces: surfaces.iter().map(|t| t.to_ascii_lowercase()).collect(),
                    },
                    (None, None) => Ground::Walkmesh,
                    (Some(textures), None) => Ground::Beside {
                        textures: textures.iter().map(|t| t.to_ascii_lowercase()).collect(),
                        min_up: l.beside_min_up,
                    },
                };
                // The slots whose value depends on `covered`.
                let mut on_cover = vec![false; names.len()];
                on_cover[COVERED] = true;
                for (slot, expr) in &vars {
                    if expr.reads(&|s| on_cover.get(s).copied().unwrap_or(false)) {
                        on_cover[*slot] = true;
                    }
                }
                let reads = |e: &Expr| e.reads(&|s| on_cover.get(s).copied().unwrap_or(false));
                let reads_covered = grow.iter().any(|(_, when)| reads(when))
                    || keep.iter().flatten().any(reads)
                    || matches!(&pick, Pick::Strongest { cover, .. } if reads(cover));
                let on_green = |e: &Expr| e.reads(&|s| s == GREEN);
                reads_green |= vars.iter().any(|(_, e)| on_green(e))
                    || grow.iter().any(|(_, when)| on_green(when))
                    || keep.iter().flatten().any(on_green)
                    || matches!(&pick, Pick::Strongest { cover, .. } if on_green(cover));
                Ok(Layer {
                    name: l.name,
                    reads_covered,
                    height: l.height,
                    count,
                    size: l.size,
                    seed: l.seed,
                    ground,
                    vars,
                    slots: names.len(),
                    strongest,
                    pick,
                    grow,
                    keep,
                    fade_m: (l.fade_m[0], l.fade_m[1].max(l.fade_m[0] + 0.1)),
                    flat_from_m: l.flat_from_m,
                    shadows: l.shadows,
                    camera_fade: l.camera_fade,
                    widen: l.widen,
                    clear_m: l.clear_m,
                    max_puddle_m: l.max_puddle_m,
                    puddle_clearance_m: l.puddle_clearance_m.max(0.0),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if layers.len() > 255 {
            return Err("too many layers".into());
        }
        Ok(Flora {
            file,
            sheet,
            columns,
            cell_m: t.cell_m.unwrap_or(1.25),
            carpet_cell: t.carpet_cell.unwrap_or(u32::MAX),
            toward_area: t.toward_area.unwrap_or(0.6),
            pastel_lift: t.pastel_lift.unwrap_or(1.25),
            kinds,
            layers,
            wind: t.wind.wind(),
            green: None,
            reads_green,
        })
    }

    /// The flora of the file text `text`, as if read from `file` under
    /// `root`, without following `same_as`.
    #[doc(hidden)]
    pub fn parse(root: &Path, file: PathBuf, text: &str, density: f32) -> Result<Flora, String> {
        let parsed: FileToml = toml::from_str(text).map_err(|e| e.to_string())?;
        Flora::from_toml(root, file, parsed, density)
    }

    /// Whether any layer grows beside the walkmesh.
    pub fn grows_beside(&self) -> bool {
        self.layers
            .iter()
            .any(|l| matches!(l.ground, Ground::Beside { .. }))
    }

    /// How far about its point a plant of `kind` on a tuft of size `size`
    /// hides the soil, in metres: fully to half this distance, and not at
    /// all past it (`Kind::covers_m`, the rules' `covered`).
    pub fn covers(&self, kind: u8, size: f32) -> f32 {
        self.kinds
            .get(usize::from(kind))
            .map_or(0.0, |k| k.covers_m * size)
    }

    /// The tallest a plant of `kind` can stand, in metres, on a tuft of
    /// size `size` (KOTOR's 0.8 to 1.2 times its layer's `size`).
    pub fn top_m(&self, kind: u8, size: f32) -> f32 {
        let Some(k) = self.kinds.get(usize::from(kind)) else {
            return self.cell_m * size * TALLER;
        };
        k.height_m(self.cell_m) * size * TALLER
    }
}

impl Kind {
    /// The plant's height at size 1, in metres: its cell's, or its mesh's,
    /// times its scale.
    pub fn height_m(&self, cell_m: f32) -> f32 {
        match &self.shape {
            KindShape::Mesh { height_m, .. } => height_m * self.scale,
            _ => cell_m * self.scale,
        }
    }
}

/// The height of the tallest object of an OBJ file (Z up), in its units.
fn obj_height(path: &Path) -> Result<f32, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for line in text.lines() {
        let mut words = line.split_whitespace();
        if words.next() == Some("v") {
            let z = words.nth(2).and_then(|w| w.parse::<f32>().ok());
            if let Some(z) = z {
                low = low.min(z);
                high = high.max(z);
            }
        }
    }
    if high < low {
        return Err("no vertices".into());
    }
    Ok((high - low.min(0.0)).max(0.01))
}

/// An area's flora as a scene holds it: shared, and equal to another when
/// it is the same.
#[derive(Clone, Debug)]
pub struct Shared(pub std::sync::Arc<Flora>);

impl Shared {
    pub fn new(flora: Flora) -> Shared {
        Shared(std::sync::Arc::new(flora))
    }
}

impl PartialEq for Shared {
    fn eq(&self, other: &Shared) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::ops::Deref for Shared {
    type Target = Flora;
    fn deref(&self) -> &Flora {
        &self.0
    }
}

/// `name = expression`, defined into `names`.
fn definition(line: &str, names: &mut Names) -> Result<(usize, Expr), String> {
    let (name, text) = line.split_once('=').ok_or(format!("`{line}`: no `=`"))?;
    let name = name.trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!(
            "`{line}`: a value's name is letters, digits and `_`"
        ));
    }
    let expr = Expr::parse(text.trim(), names)?;
    Ok((names.define(name), expr))
}

/// What a tuft's plant is chosen from: its measures, in `MEASURES`'s order,
/// and where it stands (game space, metres).
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub measures: [f32; MEASURES.len()],
    pub at: [f32; 3],
    /// How much the plants of the layers that stand taller than the tuft's
    /// layer (`Layer::height`) hide the soil at its point, from 0 to 1
    /// (`Flora::covers`). The rules read it as `covered`.
    pub covered: f32,
    /// The ground's green edge measure at its point (`Flora::green`). The
    /// rules read it as `green`.
    pub green: f32,
    /// No plant grows here: under drawn water, or a beside layer's tuft over
    /// the walkmesh.
    pub barred: bool,
}

/// A number from 0 to 1 that stays with the point `p`.
pub fn point_dice(p: [f32; 3], salt: u32) -> f32 {
    let h = (p[0].to_bits() ^ p[1].to_bits().rotate_left(13) ^ salt)
        .wrapping_mul(0x85eb_ca6b)
        .rotate_left(7)
        .wrapping_mul(0xc2b2_ae35);
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// A number from 0 to 1 that stays with the point `p`, for a plant's
/// `keep`. It is mixed fully, so it does not follow `point_dice`'s numbers,
/// which choose the plant.
fn keep_dice(p: [f32; 3]) -> f32 {
    let mut h = p[0].to_bits().wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    h ^= p[1].to_bits().rotate_left(16).wrapping_mul(0x85eb_ca6b);
    // MurmurHash3's finaliser.
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

impl Layer {
    /// The plants the layer grows (indices of `Flora::kinds`), each once,
    /// in the file's order.
    pub fn plants(&self) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        for (kind, _) in &self.grow {
            if !out.contains(kind) {
                out.push(*kind);
            }
        }
        out
    }

    /// The plant (an index of `Flora::kinds`) a tuft of this layer grows at
    /// `place`, or `NONE`.
    pub fn choose(&self, place: &Place) -> u8 {
        if place.barred {
            return NONE;
        }
        let at = Vec2::new(place.at[0], place.at[1]);
        // An area asks this for millions of tufts on every core at once, and
        // Windows' allocator makes such threads wait for each other.
        thread_local! {
            static VALUES: std::cell::RefCell<[Vec<f32>; 2]> = const {
                std::cell::RefCell::new([Vec::new(), Vec::new()])
            };
        }
        VALUES.with_borrow_mut(|[slots, weights]| {
            let Some(entry) = self.entry(place, slots, weights) else {
                return NONE;
            };
            if let Some(Some(keep)) = self.keep.get(entry)
                && keep_dice(place.at) >= keep.eval(slots, at)
            {
                return NONE;
            }
            self.grow[entry].0
        })
    }

    /// The entry of `grow` a tuft at `place` takes, if any. `slots` is given
    /// the values its rules read, and `weights` is overwritten.
    fn entry(&self, place: &Place, slots: &mut Vec<f32>, weights: &mut Vec<f32>) -> Option<usize> {
        let at = Vec2::new(place.at[0], place.at[1]);
        slots.clear();
        slots.resize(self.slots, 0.0);
        slots[..MEASURES.len()].copy_from_slice(&place.measures);
        slots[COVERED] = place.covered;
        slots[GREEN] = place.green;
        for (slot, expr) in &self.vars {
            slots[*slot] = expr.eval(slots, at);
        }
        match &self.pick {
            Pick::First => {
                let dice = point_dice(place.at, 1);
                for (entry, (_, when)) in self.grow.iter().enumerate() {
                    if dice < when.eval(slots, at) {
                        return Some(entry);
                    }
                }
                None
            }
            Pick::Strongest { cover, power } => {
                weights.clear();
                weights.extend(self.grow.iter().map(|(_, when)| when.eval(slots, at)));
                slots[self.strongest] = weights.iter().copied().fold(0.0, f32::max);
                if point_dice(place.at, 2) >= cover.eval(slots, at) {
                    return None;
                }
                let total: f32 = weights.iter().map(|w| w.powi(*power)).sum();
                let mut pick = point_dice(place.at, 3) * total;
                for (entry, weight) in weights.iter().enumerate() {
                    let weight = weight.powi(*power);
                    if weight > 0.0 && pick < weight {
                        return Some(entry);
                    }
                    pick -= weight;
                }
                None
            }
        }
    }
}
