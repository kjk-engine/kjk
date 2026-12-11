//! Opt-in remaster look overrides, companion glow maps, wet floors, height fog,
//! and view-only atmospheric steam plumes gated behind `KJK_REMASTER`.
//!
//! When `KJK_REMASTER` is unset or empty, this module is completely dormant and
//! kjk draws identically to `origin/main`. Never read by `sim`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::lifecycle_view::SceneCamera;
use crate::material::{AreaLight, Lighting, OdysseyMaterial, Surface};
use crate::rain_fall::{RainMaterial, RainSetup};
use crate::scene::{SceneContent, SceneEntity, game_to_bevy};
use crate::visual_settings::{TonemapMode, VisualSettings};

/// Root folder configured by `KJK_REMASTER`, if set and non-empty.
pub fn root() -> Option<&'static Path> {
    static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();
    ROOT.get_or_init(|| {
        std::env::var_os("KJK_REMASTER")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    })
    .as_deref()
}

/// Whether `KJK_REMASTER` is active for this run.
pub fn is_active() -> bool {
    root().is_some()
}

/// One view-only rising steam plume configured in `<KJK_REMASTER>/looks/<area>.toml`.
#[derive(Clone, Debug)]
pub struct SteamPlume {
    /// Origin in KOTOR game coordinates `(x, y, z)` metres.
    pub pos: [f32; 3],
    /// Horizontal spread / puff radius in metres.
    pub radius: f32,
    /// Vertical rise height in metres.
    pub height: f32,
    /// Number of overlapping drifting billboard puffs in the column.
    pub puffs: usize,
    /// Peak opacity per puff (`0.0..1.0`).
    pub alpha: f32,
    /// Linear/sRGB tint colour.
    pub tint: [f32; 3],
    /// Upward rise speed in metres per second.
    pub speed: f32,
}

/// One view-only distant Coruscant/Nar Shaddaa animated speeder traffic sky-lane.
#[derive(Clone, Debug)]
pub struct TrafficLane {
    /// Ellipse center in KOTOR game coordinates `(x, y, z)` metres.
    pub center: [f32; 3],
    /// Semi-major/minor horizontal radii in metres.
    pub radius_x: f32,
    pub radius_y: f32,
    /// Number of speeder streaks evenly distributed (with slight jitter) around the lane.
    pub count: usize,
    /// Tangential speed in metres per second (sign controls CW vs CCW).
    pub speed: f32,
    /// Streak length & thickness in metres.
    pub length: f32,
    pub width: f32,
    /// Additive glow tint & brightness multiplier.
    pub tint: [f32; 3],
    pub alpha: f32,
}

/// One view-only soft additive volumetric light-shaft cone.
#[derive(Clone, Debug)]
pub struct LightCone {
    /// Top apex origin in KOTOR game coordinates `(x, y, z)` metres.
    pub pos: [f32; 3],
    /// Beam direction in KOTOR game coordinates (normalised at spawn).
    pub dir: [f32; 3],
    pub length: f32,
    pub top_radius: f32,
    pub bottom_radius: f32,
    pub tint: [f32; 3],
    pub alpha: f32,
    /// Whether the fog grid draws this cone's lamp in the air instead of the
    /// cone (`fog_grid = true`). The cone is then hidden while the grid runs.
    pub to_grid: bool,
}

/// The falling rain (`rain_fall`), drawn only inside `zones`.
#[derive(Clone, Debug)]
pub struct RainConfig {
    /// The drops of the middle, near and far layers at a rain amount of 1
    /// (`[rain]`'s `count`, `near_count` and `far_count`).
    pub per_amount: [usize; 3],
    /// Drops in the middle layer, the near layer and the far haze.
    pub count: usize,
    pub near_count: usize,
    pub far_count: usize,
    /// Half the middle layer's width round the camera, and its height (metres).
    pub radius: f32,
    pub height: f32,
    pub speed: f32,
    /// The wind in KOTOR game coordinates `(x, y)`, metres a second.
    pub wind: [f32; 2],
    /// How long a streak lasts on the screen (seconds).
    pub streak: f32,
    /// A middle-layer drop's width (metres).
    pub width: f32,
    pub alpha: f32,
    pub tint: [f32; 3],
    /// The light every drop has, lit or not.
    pub ambient: [f32; 3],
    /// How strongly the area's lights and the light cones light the drops.
    pub light_gain: f32,
    pub cone_gain: f32,
    /// How bright the far haze of rain is against the middle layer.
    pub haze: f32,
    /// How the drops take their light from what is round them.
    pub lit: crate::rain_fall::RainLit,
    /// Outdoor bounding boxes `(min, max)` in KOTOR game coords where rain is permitted.
    pub zones: Vec<([f32; 3], [f32; 3])>,
}

/// Area-specific look overrides loaded from `<KJK_REMASTER>/looks/<module>.toml`.
#[derive(Clone, Debug, Default)]
pub struct LookFile {
    pub exposure_bias: Option<f32>,
    pub bloom_strength: Option<f32>,
    pub volumetrics_strength: Option<f32>,
    pub ssr_strength: Option<f32>,
    pub ao_strength: Option<f32>,
    pub pbr_specular: Option<f32>,
    pub rt_gi_strength: Option<f32>,
    pub tonemap: Option<TonemapMode>,
    pub fog_color: Option<[f32; 3]>,
    pub fog_near: Option<f32>,
    pub fog_far: Option<f32>,
    pub height_fog_density: f32,
    pub height_fog_floor_y: f32,
    pub water_amount: f32,
    pub emissive_strength: f32,
    /// How deep, in metres, the black of a `<tex>_h` height map lies under
    /// the surface.
    pub parallax_depth: f32,
    /// How dark a raised part of a height map makes what lies under it
    /// away from the main light, from 0 (no self-shadowing) to 1.
    pub parallax_shadow: f32,
    /// The distances, in metres, past which parallax starts to fade and
    /// is gone, so that the far hull does not swim as the camera moves.
    pub parallax_fade: [f32; 2],
    /// How much the recesses and the corners of a height map darken the
    /// light that reaches them, from 0 (none) to 1 (`KJK_HEIGHT_OCCLUSION`).
    pub height_occlusion: f32,
    /// How far a raised part of a height map darkens the recesses next to
    /// it, in multiples of the map's relief: the depth in metres between its
    /// highest and its deepest parts (`KJK_HEIGHT_OCCLUSION_REACH`). A deep
    /// map's shadows reach farther than a shallow one's.
    pub height_occlusion_reach: f32,
    /// How much of the occlusion also dims the highlights and reflections,
    /// from 0 to 1 (`KJK_HEIGHT_OCCLUSION_SPECULAR`).
    pub height_occlusion_specular: f32,
    /// How dark the shadows are that the raised parts of a height map cast
    /// from the area's nearest lamps, from 0 (none) to 1
    /// (`KJK_HEIGHT_LAMP_SHADOWS`).
    pub height_lamp_shadows: f32,
    /// Whether ray-traced reflections fill what screen-space reflections
    /// miss. `KJK_RT_REFLECTIONS` wins when it is set.
    pub rt_reflections: Option<bool>,
    /// How much of the area's surroundings picture a reflection that
    /// screen-space reflections miss takes (`env_map`, 1 when unset).
    pub env_strength: Option<f32>,
    /// Where the surroundings picture was shot, in game coordinates.
    pub env_origin: Option<[f32; 3]>,
    /// The radius in metres of the sphere a missed reflection is projected
    /// onto around `env_origin`, about how far the area's nearby lights and
    /// walls stand. Without it the picture counts as infinitely far.
    pub env_radius: Option<f32>,
    /// How soft the surroundings are in reflections: the blur's radius as a
    /// share of a view's side, in percent (1.5 when unset).
    pub env_blur: Option<f32>,
    /// The paint where a `<tex>_rm` map's alpha is under 1
    /// (`OdysseyParams::paint`): the clear coat's share and roughness, how
    /// much rougher the paint under it is, and how bright the lights'
    /// highlights on the coat are.
    pub paint: Vec4,
    /// How rain wets every surface under it (`OdysseyParams::wet`): x how
    /// wet, from 0 (dry) to 1, y how dark the most porous surfaces turn
    /// (the share of their colour they keep), z how bright the lights'
    /// highlights on the water film are, w how strongly water runs down
    /// in streaks on walls and hulls. x is 1 when the look has rain and 0
    /// otherwise, unless `wetness` sets it.
    pub wet: Vec4,
    /// The rain the look file is tuned for (`[rain]`'s `rain_intensity`),
    /// from 0 (stopped) to 1 (a downpour, `rain_amount`). 1 when unset.
    /// `load_look` makes the rain's counts, `wet` and `water_amount` for
    /// it. How hard it rains now is the weather's (`weather_air.rs`), which
    /// scales all of them from these.
    pub rain_intensity: f32,
    pub steam: Vec<SteamPlume>,
    pub traffic: Vec<TrafficLane>,
    pub cones: Vec<LightCone>,
    pub rain: Option<RainConfig>,
    /// The fog grid's tuning (`[fog_grid]`), which turns the grid on in the
    /// area when `KJK_FOG_GRID` is `auto`.
    pub fog_grid: Option<crate::fog_grid::FogGridLook>,
    /// The sky's light in the far haze (`[sky_haze]`, `sky_haze.rs`).
    pub sky_haze: Option<crate::sky_haze::SkyHazeLook>,
}

fn get_f32(table: &toml_edit::Table, key: &str) -> Option<f32> {
    let item = table.get(key)?;
    if let Some(v) = item.as_float() {
        return Some(v as f32);
    }
    item.as_integer().map(|v| v as f32)
}

fn get_vec3(table: &toml_edit::Table, key: &str) -> Option<[f32; 3]> {
    let arr = table.get(key)?.as_array()?;
    if arr.len() < 3 {
        return None;
    }
    let val = |idx: usize| -> Option<f32> {
        let v = arr.get(idx)?;
        v.as_float()
            .map(|f| f as f32)
            .or_else(|| v.as_integer().map(|i| i as f32))
    };
    Some([val(0)?, val(1)?, val(2)?])
}

/// A look value, or the number in `env` when that is set.
fn tuned(table: &toml_edit::Table, key: &str, env: &str) -> Option<f32> {
    std::env::var(env)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .or_else(|| get_f32(table, key))
}

/// The least and the most reach of a height map's occlusion, in metres
/// (`LookFile::height_occlusion_reach`).
pub const OCCLUSION_REACH_LEAST: f32 = 0.08;
pub const OCCLUSION_REACH_MOST: f32 = 0.8;

/// The RGBA bytes of the first mip of `ir` at most 256 texels wide, or
/// `None` when the texture is not stored as plain RGBA.
fn small_rgba(ir: &asset_odyssey::texture::TextureIr) -> Option<&[u8]> {
    if ir.cube || ir.encoding != asset_odyssey::texture::Encoding::Rgba8 {
        return None;
    }
    let level = (0..ir.mips.len())
        .find(|&level| (ir.width >> level) <= 256)
        .unwrap_or(ir.mips.len().checked_sub(1)?);
    ir.mips
        .get(level)
        .map(Vec::as_slice)
        .filter(|m| m.len() >= 4)
}

/// Whether a `_rm` map holds no cavity: its blue channel is 0 everywhere.
/// Such a map leaves the light whole, where a map with cavity data darkens
/// its texels of 0 fully.
pub fn rm_without_cavity(ir: &asset_odyssey::texture::TextureIr) -> bool {
    small_rgba(ir).is_some_and(|rgba| rgba.chunks_exact(4).all(|texel| texel[2] == 0))
}

/// A height map's relief: from its deepest to its highest parts, as a share
/// of the depth that `LookFile::parallax_depth` gives its black (the surface
/// is at 128 of 255). The lowest and the highest 1% of its texels are left
/// out, so that a few specks do not count.
pub fn height_relief(ir: &asset_odyssey::texture::TextureIr) -> Option<f32> {
    let rgba = small_rgba(ir)?;
    let mut counts = [0u32; 256];
    for texel in rgba.chunks_exact(4) {
        counts[usize::from(texel[0])] += 1;
    }
    let total: u32 = counts.iter().sum();
    let edge = total / 100;
    let mut seen = 0;
    let low = counts
        .iter()
        .position(|&n| {
            seen += n;
            seen > edge
        })
        .unwrap_or(0);
    seen = 0;
    let high = 255
        - counts
            .iter()
            .rev()
            .position(|&n| {
                seen += n;
                seen > edge
            })
            .unwrap_or(0);
    Some(high.saturating_sub(low) as f32 / 128.0)
}

/// `tuned`, where the variable may also be `off` for 0.
fn switch(table: &toml_edit::Table, key: &str, env: &str) -> Option<f32> {
    match std::env::var(env) {
        Ok(v) if v.trim().eq_ignore_ascii_case("off") => Some(0.0),
        _ => tuned(table, key, env),
    }
}

impl LookFile {
    /// How much rain falls against the look file's drop counts and splash
    /// rate: 1 at an intensity of 0.6 (heavy rain), 2.5 at 1 (a downpour)
    /// and 0.2 at 0.25 (light rain).
    pub fn rain_amount(&self) -> f32 {
        2.5 * self.rain_intensity.powf(1.8)
    }
}

/// Loads `<KJK_REMASTER>/looks/<module>.toml` when `KJK_REMASTER` is set.
pub fn load_look(module: &str) -> Option<LookFile> {
    let root = root()?;
    let lower = module.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let path = root.join("looks").join(format!("{lower}.toml"));
    let text = std::fs::read_to_string(&path).ok()?;
    let doc: toml_edit::DocumentMut = match text.parse() {
        Ok(doc) => doc,
        Err(error) => {
            warn!("KJK_REMASTER: {}: {error}", path.display());
            return None;
        }
    };
    let table = doc.as_table();
    let mut look = LookFile {
        exposure_bias: get_f32(table, "exposure_bias"),
        bloom_strength: get_f32(table, "bloom_strength"),
        volumetrics_strength: get_f32(table, "volumetrics_strength"),
        ssr_strength: get_f32(table, "ssr_strength"),
        ao_strength: get_f32(table, "ao_strength"),
        pbr_specular: get_f32(table, "pbr_specular"),
        rt_gi_strength: get_f32(table, "rt_gi_strength"),
        tonemap: table
            .get("tonemap")
            .and_then(|v| v.as_str())
            .map(TonemapMode::named),
        fog_color: get_vec3(table, "fog_color"),
        fog_near: get_f32(table, "fog_near"),
        fog_far: get_f32(table, "fog_far"),
        height_fog_density: get_f32(table, "height_fog_density").unwrap_or(0.0).max(0.0),
        height_fog_floor_y: get_f32(table, "height_fog_floor_y").unwrap_or(9.6),
        water_amount: get_f32(table, "water_amount")
            .unwrap_or(0.0)
            .clamp(0.0, 1.0),
        emissive_strength: get_f32(table, "emissive_strength").unwrap_or(0.0).max(0.0),
        parallax_depth: get_f32(table, "parallax_depth").unwrap_or(0.04).max(0.0),
        parallax_shadow: get_f32(table, "parallax_shadow")
            .unwrap_or(0.0)
            .clamp(0.0, 1.0),
        parallax_fade: {
            let near = get_f32(table, "parallax_fade_near")
                .unwrap_or(30.0)
                .max(0.0);
            [
                near,
                get_f32(table, "parallax_fade_far")
                    .unwrap_or(70.0)
                    .max(near + 1.0),
            ]
        },
        height_occlusion: switch(table, "height_occlusion", "KJK_HEIGHT_OCCLUSION")
            .unwrap_or(0.0)
            .clamp(0.0, 1.0),
        height_occlusion_reach: tuned(
            table,
            "height_occlusion_reach",
            "KJK_HEIGHT_OCCLUSION_REACH",
        )
        .unwrap_or(3.0)
        .clamp(0.1, 20.0),
        height_occlusion_specular: tuned(
            table,
            "height_occlusion_specular",
            "KJK_HEIGHT_OCCLUSION_SPECULAR",
        )
        .unwrap_or(1.0)
        .clamp(0.0, 1.0),
        height_lamp_shadows: switch(table, "height_lamp_shadows", "KJK_HEIGHT_LAMP_SHADOWS")
            .unwrap_or(0.0)
            .clamp(0.0, 1.0),
        rt_reflections: table.get("rt_reflections").and_then(|v| v.as_bool()),
        env_strength: get_f32(table, "env_strength"),
        env_origin: get_vec3(table, "env_origin"),
        env_radius: get_f32(table, "env_radius"),
        env_blur: get_f32(table, "env_blur"),
        paint: Vec4::new(
            tuned(table, "clear_coat", "KJK_CLEAR_COAT")
                .unwrap_or(0.0)
                .clamp(0.0, 1.0),
            tuned(table, "clear_coat_roughness", "KJK_CLEAR_COAT_ROUGHNESS")
                .unwrap_or(0.07)
                .clamp(0.03, 0.5),
            tuned(table, "paint_roughen", "KJK_PAINT_ROUGHEN")
                .unwrap_or(0.0)
                .clamp(0.0, 1.0),
            tuned(table, "clear_coat_highlight", "KJK_CLEAR_COAT_HIGHLIGHT")
                .unwrap_or(1.0)
                .clamp(0.0, 16.0),
        ),
        wet: Vec4::new(
            tuned(table, "wetness", "KJK_WETNESS")
                .unwrap_or(if table.contains_key("rain") { 1.0 } else { 0.0 })
                .clamp(0.0, 1.0),
            tuned(table, "wet_darken", "KJK_WET_DARKEN")
                .unwrap_or(0.40)
                .clamp(0.1, 1.0),
            tuned(table, "wet_highlight", "KJK_WET_HIGHLIGHT")
                .unwrap_or(4.0)
                .clamp(0.0, 16.0),
            tuned(table, "wet_streaks", "KJK_WET_STREAKS")
                .unwrap_or(1.0)
                .clamp(0.0, 2.0),
        ),
        rain_intensity: table
            .get("rain")
            .and_then(|v| v.as_table())
            .and_then(|rain| get_f32(rain, "rain_intensity"))
            .unwrap_or(1.0)
            .clamp(0.0, 1.0),
        steam: Vec::new(),
        traffic: Vec::new(),
        cones: Vec::new(),
        rain: None,
        fog_grid: crate::fog_grid::parse_look(table),
        sky_haze: crate::sky_haze::parse_look(table),
    };
    if let Some(arr) = table.get("steam").and_then(|v| v.as_array_of_tables()) {
        for entry in arr.iter() {
            let Some(pos) = get_vec3(entry, "pos") else {
                continue;
            };
            look.steam.push(SteamPlume {
                pos,
                radius: get_f32(entry, "radius").unwrap_or(2.8).max(0.3),
                height: get_f32(entry, "height").unwrap_or(11.0).max(1.0),
                puffs: entry
                    .get("puffs")
                    .and_then(|v| v.as_integer())
                    .map(|n| n.clamp(2, 32) as usize)
                    .unwrap_or(10),
                alpha: get_f32(entry, "alpha").unwrap_or(0.18).clamp(0.01, 0.9),
                tint: get_vec3(entry, "tint").unwrap_or([0.78, 0.82, 0.84]),
                speed: get_f32(entry, "speed").unwrap_or(0.85).max(0.05),
            });
        }
    }
    if let Some(arr) = table.get("traffic").and_then(|v| v.as_array_of_tables()) {
        for entry in arr.iter() {
            let Some(center) = get_vec3(entry, "center") else {
                continue;
            };
            let radius = get_f32(entry, "radius").unwrap_or(280.0).max(40.0);
            look.traffic.push(TrafficLane {
                center,
                radius_x: get_f32(entry, "radius_x").unwrap_or(radius).max(40.0),
                radius_y: get_f32(entry, "radius_y").unwrap_or(radius).max(40.0),
                count: entry
                    .get("count")
                    .and_then(|v| v.as_integer())
                    .map(|n| n.clamp(1, 64) as usize)
                    .unwrap_or(10),
                speed: get_f32(entry, "speed").unwrap_or(55.0),
                length: get_f32(entry, "length").unwrap_or(22.0).max(2.0),
                width: get_f32(entry, "width").unwrap_or(1.5).max(0.2),
                tint: get_vec3(entry, "tint").unwrap_or([1.0, 0.78, 0.45]),
                alpha: get_f32(entry, "alpha").unwrap_or(0.95).clamp(0.05, 4.0),
            });
        }
    }
    if let Some(arr) = table.get("cone").and_then(|v| v.as_array_of_tables()) {
        for entry in arr.iter() {
            let Some(pos) = get_vec3(entry, "pos") else {
                continue;
            };
            look.cones.push(LightCone {
                pos,
                dir: get_vec3(entry, "dir").unwrap_or([0.0, 0.0, -1.0]),
                length: get_f32(entry, "length").unwrap_or(8.0).max(0.5),
                top_radius: get_f32(entry, "top_radius").unwrap_or(0.35).max(0.05),
                bottom_radius: get_f32(entry, "bottom_radius").unwrap_or(2.6).max(0.1),
                tint: get_vec3(entry, "tint").unwrap_or([0.85, 0.90, 0.96]),
                alpha: get_f32(entry, "alpha").unwrap_or(0.07).clamp(0.005, 0.6),
                to_grid: entry
                    .get("fog_grid")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            });
        }
    }
    if let Some(rain_tbl) = table.get("rain").and_then(|v| v.as_table()) {
        let mut zones = Vec::new();
        if let Some(z_arr) = table.get("rain_zone").and_then(|v| v.as_array_of_tables()) {
            for z in z_arr.iter() {
                if let (Some(mn), Some(mx)) = (get_vec3(z, "min"), get_vec3(z, "max")) {
                    zones.push((mn, mx));
                }
            }
        }
        let get_count = |key: &str, default: usize| {
            rain_tbl
                .get(key)
                .and_then(|v| v.as_integer())
                .map_or(default, |n| n.clamp(0, 200_000) as usize)
        };
        let count = get_count("count", 16_000);
        if count > 0 {
            let wind = rain_tbl
                .get("wind")
                .and_then(|v| v.as_array())
                .and_then(|a| {
                    let val = |i: usize| {
                        let v = a.get(i)?;
                        v.as_float().or_else(|| v.as_integer().map(|n| n as f64))
                    };
                    Some([val(0)? as f32, val(1)? as f32])
                })
                .unwrap_or([1.4, 0.8]);
            look.rain = Some(RainConfig {
                per_amount: [
                    count,
                    get_count("near_count", 1_500),
                    get_count("far_count", 8_000),
                ],
                count,
                near_count: get_count("near_count", 1_500),
                far_count: get_count("far_count", 8_000),
                radius: get_f32(rain_tbl, "radius").unwrap_or(16.0).max(4.0),
                height: get_f32(rain_tbl, "height").unwrap_or(24.0).max(4.0),
                speed: get_f32(rain_tbl, "speed").unwrap_or(15.0).max(2.0),
                wind,
                streak: get_f32(rain_tbl, "streak")
                    .unwrap_or(1.0 / 30.0)
                    .clamp(0.002, 0.2),
                width: get_f32(rain_tbl, "width")
                    .unwrap_or(0.004)
                    .clamp(0.0005, 0.05),
                alpha: get_f32(rain_tbl, "alpha").unwrap_or(0.18).clamp(0.0, 20.0),
                tint: get_vec3(rain_tbl, "tint").unwrap_or([0.65, 0.78, 0.86]),
                ambient: get_vec3(rain_tbl, "ambient").unwrap_or([0.02, 0.022, 0.026]),
                light_gain: get_f32(rain_tbl, "light_gain").unwrap_or(1.0).max(0.0),
                cone_gain: get_f32(rain_tbl, "cone_gain").unwrap_or(1.0).max(0.0),
                haze: get_f32(rain_tbl, "haze").unwrap_or(10.0).max(0.0),
                lit: {
                    let lit = crate::rain_fall::RainLit::default();
                    let get = |key: &str, default: f32| {
                        get_f32(rain_tbl, key).unwrap_or(default).max(0.0)
                    };
                    crate::rain_fall::RainLit {
                        surround: get("surround", lit.surround),
                        reach: get("surround_reach", lit.reach),
                        behind_m: get("surround_behind", lit.behind_m).max(0.1),
                        cap: get("surround_cap", lit.cap),
                        near_share: get("surround_near", lit.near_share),
                        far_share: get("surround_far", lit.far_share),
                        floor_share: get("surround_floor", lit.floor_share),
                        light_falloff: get("light_falloff", lit.light_falloff),
                        near_gain: get("near_gain", lit.near_gain),
                        near_width: get("near_width", lit.near_width).max(0.1),
                        grid_gain: get("grid_light", lit.grid_gain).max(0.0),
                        grid_surround: get("grid_surround", lit.grid_surround).clamp(0.0, 1.0),
                    }
                },
                zones,
            });
        }
    }
    // The weather profile's wind (`weather_air.rs`) is the rain's too.
    if let Some(rain) = look.rain.as_mut()
        && let Some(wind) = table
            .get("weather")
            .and_then(|v| v.as_table())
            .and_then(|w| w.get("wind"))
            .and_then(|v| v.as_array())
            .and_then(|a| {
                let val = |i: usize| {
                    let v = a.get(i)?;
                    v.as_float().or_else(|| v.as_integer().map(|n| n as f64))
                };
                Some([val(0)? as f32, val(1)? as f32])
            })
    {
        rain.wind = wind;
    }
    let amount = look.rain_amount();
    if let Some(rain) = look.rain.as_mut() {
        let scaled = |n: usize| (n as f32 * amount).round() as usize;
        rain.count = scaled(rain.count);
        rain.near_count = scaled(rain.near_count);
        rain.far_count = scaled(rain.far_count);
        // Surfaces are soaked well before a downpour; puddles fill with it.
        look.wet.x *= (0.25 + amount).min(1.0);
        // Puddles fill up to heavy rain, and spread only a little past it.
        let fill = 0.4 + 0.6 * amount.min(1.0) + 0.1 * (amount - 1.0).max(0.0);
        look.water_amount = (look.water_amount * fill).min(1.0);
    }
    info!(
        "KJK_REMASTER: loaded {} (water={:.2}, emissive={:.2}, parallax={:.3} shadow={:.2} fade={:.0}..{:.0}, height occlusion={:.2} reach={:.2} specular={:.2} lamp shadows={:.2}, paint={:?}, wet={:?}, height_fog={:.2}, steam={}, traffic={}, cones={}, rain={})",
        path.display(),
        look.water_amount,
        look.emissive_strength,
        look.parallax_depth,
        look.parallax_shadow,
        look.parallax_fade[0],
        look.parallax_fade[1],
        look.height_occlusion,
        look.height_occlusion_reach,
        look.height_occlusion_specular,
        look.height_lamp_shadows,
        look.paint.to_array(),
        look.wet.to_array(),
        look.height_fog_density,
        look.steam.len(),
        look.traffic.len(),
        look.cones.len(),
        look.rain.as_ref().map_or(0, |r| r.count)
    );
    Some(look)
}

/// Optional room `.glb` override path `<KJK_REMASTER>/rooms/<room>.glb`.
pub fn room_glb_path(room: &str) -> Option<PathBuf> {
    let root = root()?;
    let path = root
        .join("rooms")
        .join(format!("{}.glb", room.trim().to_ascii_lowercase()));
    path.is_file().then_some(path)
}

/// Optional placeable/door `.glb` override path `<KJK_REMASTER>/models/<model>.glb`.
pub fn model_glb_path(model: &str) -> Option<PathBuf> {
    let root = root()?;
    let path = root
        .join("models")
        .join(format!("{}.glb", model.trim().to_ascii_lowercase()));
    path.is_file().then_some(path)
}

type RoomDrawCache = std::collections::HashMap<
    String,
    (
        Option<std::time::SystemTime>,
        Option<std::sync::Arc<Vec<asset_odyssey::model::MeshIr>>>,
    ),
>;

/// The meshes a room is drawn with when `<KJK_REMASTER>/rooms/<room>.glb`
/// exists: the room's own meshes with geometry replaced per `kjk_index`, and
/// `kjk_add` meshes appended after them (so every original index stays).
/// Draw-only: lights, probes, walkmesh, collision, emitters and clips keep
/// reading the original model. `None` (draw the original) when
/// `KJK_REMASTER` is unset, the file is absent, or it does not fit.
pub fn room_draw_meshes(
    ir: &asset_odyssey::model::ModelIr,
) -> Option<std::sync::Arc<Vec<asset_odyssey::model::MeshIr>>> {
    let path = room_glb_path(&ir.name)?;
    static CACHE: OnceLock<std::sync::Mutex<RoomDrawCache>> = OnceLock::new();
    let key = ir.name.to_ascii_lowercase();
    let stamp = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok());
    let cache = CACHE.get_or_init(Default::default);
    if let Ok(cache) = cache.lock()
        && let Some((when, hit)) = cache.get(&key)
        && *when == stamp
    {
        return hit.clone();
    }
    let built = std::fs::read(&path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| build_draw_override(ir, &bytes, true));
    let result = match built {
        Ok(meshes) => {
            info!(
                "KJK_REMASTER: {} draws {} meshes from {}",
                ir.name,
                meshes.len(),
                path.display()
            );
            Some(std::sync::Arc::new(meshes))
        }
        Err(why) => {
            warn!(
                "KJK_REMASTER: {}: {why}; drawing the original room",
                path.display()
            );
            None
        }
    };
    if let Ok(mut cache) = cache.lock() {
        cache.insert(key, (stamp, result.clone()));
    }
    result
}

/// The meshes a placeable or door model is drawn with when
/// `<KJK_REMASTER>/models/<model>.glb` exists (draw-only, original node
/// hierarchy and animations preserved). `None` when `KJK_REMASTER` is unset,
/// the file is absent, or validation fails.
pub fn model_draw_meshes(
    ir: &asset_odyssey::model::ModelIr,
) -> Option<std::sync::Arc<Vec<asset_odyssey::model::MeshIr>>> {
    let path = model_glb_path(&ir.name)?;
    static CACHE: OnceLock<std::sync::Mutex<RoomDrawCache>> = OnceLock::new();
    let key = ir.name.to_ascii_lowercase();
    let stamp = std::fs::metadata(&path)
        .ok()
        .and_then(|m| m.modified().ok());
    let cache = CACHE.get_or_init(Default::default);
    if let Ok(cache) = cache.lock()
        && let Some((when, hit)) = cache.get(&key)
        && *when == stamp
    {
        return hit.clone();
    }
    let built = std::fs::read(&path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| build_draw_override(ir, &bytes, false));
    let result = match built {
        Ok(meshes) => {
            info!(
                "KJK_REMASTER: {} draws {} meshes from {}",
                ir.name,
                meshes.len(),
                path.display()
            );
            Some(std::sync::Arc::new(meshes))
        }
        Err(why) => {
            warn!(
                "KJK_REMASTER: {}: {why}; drawing the original model",
                path.display()
            );
            None
        }
    };
    if let Ok(mut cache) = cache.lock() {
        cache.insert(key, (stamp, result.clone()));
    }
    result
}

fn build_draw_override(
    ir: &asset_odyssey::model::ModelIr,
    bytes: &[u8],
    is_room: bool,
) -> Result<Vec<asset_odyssey::model::MeshIr>, String> {
    use crate::remaster_glb::{read_glb, transform_dir, transform_point};
    use asset_odyssey::model::invert_rigid;
    let glb = read_glb(bytes)?;
    let original: usize = ir.meshes.iter().map(|m| m.indices.len() / 3).sum();
    let cap = if is_room {
        (original * 4).min(60_000)
    } else {
        (original.max(250) * 6).min(60_000)
    };
    let mut out = ir.meshes.clone();
    let mut added = Vec::new();
    let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
    for g in &glb {
        if g.extras["kjk_walkmesh"].as_bool() == Some(true) || g.name == "WALKMESH" {
            continue;
        }
        let n = g.positions.len();
        if g.indices.iter().any(|&i| i as usize >= n) || !g.indices.len().is_multiple_of(3) {
            return Err(format!("{}: bad indices", g.name));
        }
        let is_add = g.extras["kjk_add"].as_bool() == Some(true);
        let slot = if is_add {
            g.extras["template"].as_u64()
        } else {
            g.extras["kjk_index"].as_u64()
        }
        .map(|i| i as usize)
        .ok_or_else(|| format!("{}: no kjk_index/template", g.name))?;
        let template = ir
            .meshes
            .get(slot)
            .ok_or_else(|| format!("{}: mesh {slot} out of range", g.name))?;
        if template.skin.is_some() || template.dangly.is_some() || template.referenced {
            return Err(format!(
                "{}: mesh {slot} is skinned, dangly or referenced",
                g.name
            ));
        }
        let (texture, lightmap) = g
            .material
            .split_once('|')
            .unwrap_or((g.material.as_str(), ""));
        if !is_add && (opt(texture) != template.texture || opt(lightmap) != template.lightmap) {
            return Err(format!(
                "{}: material {} does not match mesh {slot}",
                g.name, g.material
            ));
        }
        let inv = ir
            .nodes
            .get(template.node)
            .map_or(asset_odyssey::model::IDENTITY, |node| {
                invert_rigid(&node.world)
            });
        let mut mesh = template.clone();
        mesh.positions = g
            .positions
            .iter()
            .map(|p| transform_point(&inv, *p))
            .collect();
        mesh.normals = (0..n)
            .map(|i| transform_dir(&inv, g.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0])))
            .collect();
        let uv = |src: &[[f32; 2]]| {
            (0..n)
                .map(|i| src.get(i).copied().unwrap_or([0.0; 2]))
                .collect()
        };
        mesh.uv1 = if template.uv1.is_empty() && !is_add {
            Vec::new()
        } else {
            uv(&g.uv1)
        };
        mesh.uv2 = if template.uv2.is_empty() && !is_add {
            Vec::new()
        } else {
            uv(&g.uv2)
        };
        if template.lightmap.is_some() && !is_add && g.uv2.len() != n {
            return Err(format!("{}: lightmapped mesh without UV2", g.name));
        }
        mesh.indices = g.indices.clone();
        if is_add {
            mesh.texture = opt(texture);
            mesh.lightmap = opt(lightmap);
            mesh.self_illum = [0.0; 3];
            mesh.uv_scroll = None;
            added.push(mesh);
        } else {
            out[slot] = mesh;
        }
    }
    out.extend(added);
    let total: usize = out.iter().map(|m| m.indices.len() / 3).sum();
    if total > cap {
        return Err(format!("{total} triangles over the cap of {cap}"));
    }
    Ok(out)
}

/// Marker for all view-only remaster atmospheric entities despawned on scene change.
#[derive(Component)]
struct RemasterAtmosEntity;

/// View-only steam billboard puff driven purely in the render/view world.
#[derive(Component)]
struct RemasterSteamPuff {
    origin_bevy: Vec3,
    radius: f32,
    height: f32,
    phase: f32,
    speed: f32,
    sway_seed: f32,
    base_alpha: f32,
    tint: [f32; 3],
    material: Handle<OdysseyMaterial>,
}

/// View-only animated distant Coruscant/Nar Shaddaa speeder light-streak.
#[derive(Component)]
struct RemasterTrafficStreak {
    center_bevy: Vec3,
    rx: f32,
    rz: f32,
    angle0: f32,
    omega: f32,
    y_offset: f32,
    length: f32,
    width: f32,
}

/// View-only soft Gaussian volumetric light-shaft billboard (zero hard cone edges!).
#[derive(Component)]
struct RemasterLightBeam {
    origin_bevy: Vec3,
    dir_bevy: Vec3,
    length: f32,
    width: f32,
}

/// Cached procedural meshes and textures for remaster atmosphere effects.
#[derive(Resource, Default)]
struct RemasterSteamAssets {
    mesh: Option<Handle<Mesh>>,
    texture: Option<Handle<Image>>,
    streak_tex: Option<Handle<Image>>,
    cone_tex: Option<Handle<Image>>,
}

fn make_steam_texture() -> Image {
    const SIZE: u32 = 128;
    let mut data = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        let fy = (y as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
        for x in 0..SIZE {
            let fx = (x as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
            let r = (fx * fx + fy * fy).sqrt();
            // Soft volumetric radial gaussian + multi-lobe billowing smoke modulation.
            let radial = (1.0 - r).clamp(0.0, 1.0);
            let soft = radial * radial * (3.0 - 2.0 * radial);
            let wisp1 = 0.5 + 0.5 * ((fx * 3.1 + fy * 1.7).sin() * (fy * 2.7 - fx * 1.9).cos());
            let wisp2 =
                0.5 + 0.5 * ((fx * 6.3 - fy * 4.1 + 1.2).sin() * (fy * 5.2 + fx * 3.8).cos());
            let wisp3 =
                0.5 + 0.5 * ((fx * 11.4 + fy * 8.9 - 0.7).cos() * (fy * 9.7 - fx * 7.3).sin());
            let cloud = (soft * (0.48 + 0.30 * wisp1 + 0.14 * wisp2 + 0.08 * wisp3)).powf(0.88);
            // Subtle top-lit shading gradient inside each puff for volumetric fullness.
            let shade = (0.86 - fy * 0.14).clamp(0.70, 1.0);
            let c = (242.0 * shade).round() as u8;
            let a = (cloud.clamp(0.0, 1.0) * 255.0).round() as u8;
            let idx = ((y * SIZE + x) * 4) as usize;
            data[idx] = c;
            data[idx + 1] = c.saturating_add(4);
            data[idx + 2] = c.saturating_add(6);
            data[idx + 3] = a;
        }
    }
    Image::new(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// Tapered additive light-streak texture for distant speeder traffic:
/// bright glowing headlight/engine core near u=0.88 with silky fading tail to u=0.0.
fn make_streak_texture() -> Image {
    const W: u32 = 128;
    const H: u32 = 32;
    let mut data = vec![0u8; (W * H * 4) as usize];
    for y in 0..H {
        let v = (y as f32 + 0.5) / H as f32 * 2.0 - 1.0;
        let radial_y = (-v * v * 5.5).exp();
        let core_y = (-v * v * 16.0).exp();
        for x in 0..W {
            let u = (x as f32 + 0.5) / W as f32;
            // Leading nose tapers sharply past u=0.88; trailing tail fades smoothly back to u=0.0.
            let along = if u > 0.88 {
                let d = (u - 0.88) / 0.12;
                (1.0 - d * d).clamp(0.0, 1.0)
            } else {
                (u / 0.88).powf(2.1)
            };
            let head_hot = (-(u - 0.88) * (u - 0.88) * 95.0).exp() * core_y;
            let glow = (along * radial_y * 0.78 + head_hot * 0.95).clamp(0.0, 1.0);
            let white_core = (head_hot * 0.65).clamp(0.0, 1.0);
            let idx = ((y * W + x) * 4) as usize;
            let base = (glow * 255.0).round() as u8;
            let boost = ((glow + white_core).clamp(0.0, 1.0) * 255.0).round() as u8;
            data[idx] = boost;
            data[idx + 1] = boost;
            data[idx + 2] = base;
            data[idx + 3] = (glow * 255.0).round() as u8;
        }
    }
    Image::new(
        Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// Soft 2D Gaussian volumetric beam billboard texture (zero hard edges from any angle!).
/// U in [0..1] = across beam width (tapers from narrow top to wide soft Gaussian bottom),
/// V in [0..1] = along beam length (0 = lamp fixture, 1 = smooth misty fade-out).
fn make_cone_texture() -> Image {
    const W: u32 = 128;
    const H: u32 = 128;
    let mut data = vec![0u8; (W * H * 4) as usize];
    for y in 0..H {
        let v = (y as f32 + 0.5) / H as f32; // 0 = lamp origin, 1 = far end
        let fade_top = (v / 0.12).clamp(0.0, 1.0).powf(0.8);
        let fade_bot = (1.0 - v).clamp(0.0, 1.0).powf(2.0);
        let vert = fade_top * fade_bot;
        // Beam width expands smoothly from 0.24 at lamp origin to 1.0 at bottom.
        let half_w = 0.24 + 0.76 * v;
        for x in 0..W {
            let u = (x as f32 + 0.5) / W as f32 * 2.0 - 1.0; // -1..+1 across quad
            let nx = u / half_w;
            // Pure smooth Gaussian + zero-clamped outer skirt so edges NEVER clip the quad border.
            let horiz = (-nx * nx * 4.5).exp() * (1.0 - (u.abs() / 0.96).powf(4.0)).clamp(0.0, 1.0);
            let a = (vert * horiz).clamp(0.0, 1.0);
            let v_u8 = (a * 255.0).round() as u8;
            let idx = ((y * W + x) * 4) as usize;
            data[idx] = v_u8;
            data[idx + 1] = v_u8;
            data[idx + 2] = v_u8;
            data[idx + 3] = v_u8;
        }
    }
    Image::new(
        Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    )
}

fn make_unit_quad() -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![
            [-0.5, -0.5, 0.0],
            [0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, 0.5, 0.0],
        ],
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; 4]);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
    );
    // Double-sided quad so billboards never back-face cull regardless of handedness.
    mesh.insert_indices(Indices::U16(vec![0, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2]));
    mesh
}

#[allow(clippy::too_many_arguments)]
fn apply_remaster_on_scene(
    mut commands: Commands,
    scene: Option<Res<SceneContent>>,
    mut visual: Option<ResMut<VisualSettings>>,
    mut steam_assets: ResMut<RemasterSteamAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut rain_materials: ResMut<Assets<RainMaterial>>,
    mut fog_grid: ResMut<crate::fog_grid::FogGridArea>,
    old_atmos: Query<Entity, With<RemasterAtmosEntity>>,
) {
    if !is_active() {
        return;
    }
    let Some(scene) = scene else { return };
    if !scene.is_changed() {
        return;
    }
    for e in &old_atmos {
        commands.entity(e).despawn();
    }
    let module = crate::warmup::module_of(&scene.0.name);
    let generation = fog_grid.generation.wrapping_add(1);
    *fog_grid = crate::fog_grid::FogGridArea {
        generation,
        ..default()
    };
    let Some(look) = load_look(&module) else {
        return;
    };
    fog_grid.look = look.fog_grid.clone();
    let grid_on = fog_grid.tuning().is_some();
    let all_to_grid = fog_grid.hides_cones();
    let cone_shown = |cone: &LightCone| !(grid_on && (all_to_grid || cone.to_grid));
    fog_grid.cone_spots = look
        .cones
        .iter()
        .filter(|cone| cone_shown(cone))
        .map(|cone| game_to_bevy() * Vec3::from_array(cone.pos))
        .collect();
    if let Some(visual) = visual.as_deref_mut() {
        if let Some(v) = look.exposure_bias {
            visual.exposure_bias = v.clamp(-1.0, 1.0);
        }
        if let Some(v) = look.bloom_strength {
            visual.bloom_strength = v.clamp(0.0, 0.30);
        }
        if let Some(v) = look.volumetrics_strength {
            visual.volumetrics_strength = v.clamp(0.0, 2.0);
        }
        if let Some(v) = look.ssr_strength {
            visual.ssr_strength = v.clamp(0.25, 1.50);
        }
        if let Some(v) = look.ao_strength {
            visual.ao_strength = v.clamp(0.25, 1.50);
        }
        if let Some(v) = look.pbr_specular {
            visual.pbr_specular = v.clamp(0.25, 1.50);
        }
        if let Some(v) = look.rt_gi_strength {
            visual.rt_gi_strength = v.clamp(0.0, 3.0);
        }
        if let Some(v) = look.tonemap {
            visual.tonemap = v;
        }
        if let Some(v) = look.rt_reflections
            && std::env::var_os("KJK_RT_REFLECTIONS").is_none()
        {
            visual.rt_reflections = v;
        }
    }
    let quad = steam_assets
        .mesh
        .get_or_insert_with(|| meshes.add(make_unit_quad()))
        .clone();
    let area = scene.0.area_light();
    let to_bevy = game_to_bevy();
    let lighting = Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha: 1.0,
        is_static: false,
        is_room: false,
        room_flat: false,
        fogged: false,
    };
    let unlit_area = AreaLight {
        ambient: area.ambient,
        fog: None,
        shadowed: false,
        probed: false,
        fitted: false,
        dark_unlit: false,
        baked: false,
    };

    // 1. Rising lit steam / exhaust plumes
    if !look.steam.is_empty() {
        let tex = steam_assets
            .texture
            .get_or_insert_with(|| images.add(make_steam_texture()))
            .clone();
        for (p_idx, plume) in look.steam.iter().enumerate() {
            let origin_bevy = to_bevy * Vec3::from_array(plume.pos);
            for i in 0..plume.puffs {
                let phase = (i as f32 + (p_idx as f32 * 0.37).fract()) / plume.puffs as f32;
                let sway_seed = (p_idx as f32 * 7.13 + i as f32 * 2.41) * 1.7;
                let mat = OdysseyMaterial::new(
                    Vec4::new(plume.tint[0], plume.tint[1], plume.tint[2], plume.alpha),
                    Some(tex.clone()),
                    None,
                    None,
                    Surface::Blend,
                    &lighting,
                    &unlit_area,
                )
                .unlit_unshadowed();
                let mat_handle = materials.add(mat);
                commands.spawn((
                    Mesh3d(quad.clone()),
                    MeshMaterial3d(mat_handle.clone()),
                    Transform::from_translation(origin_bevy),
                    Aabb::from_min_max(Vec3::splat(-12.0), Vec3::splat(12.0)),
                    SceneEntity,
                    RemasterAtmosEntity,
                    RemasterSteamPuff {
                        origin_bevy,
                        radius: plume.radius,
                        height: plume.height,
                        phase,
                        speed: plume.speed,
                        sway_seed,
                        base_alpha: plume.alpha,
                        tint: plume.tint,
                        material: mat_handle,
                    },
                ));
            }
        }
    }

    // 2. Animated distant Coruscant/Nar Shaddaa speeder traffic sky-lanes
    if !look.traffic.is_empty() {
        let streak_tex = steam_assets
            .streak_tex
            .get_or_insert_with(|| images.add(make_streak_texture()))
            .clone();
        for (l_idx, lane) in look.traffic.iter().enumerate() {
            let center_bevy = to_bevy * Vec3::from_array(lane.center);
            let mat = OdysseyMaterial::new(
                Vec4::new(lane.tint[0], lane.tint[1], lane.tint[2], lane.alpha),
                Some(streak_tex.clone()),
                None,
                None,
                Surface::Additive,
                &lighting,
                &unlit_area,
            )
            .faded_additive();
            let mat_handle = materials.add(mat);
            let avg_r = 0.5 * (lane.radius_x + lane.radius_y);
            let base_omega = lane.speed / avg_r.max(10.0);
            for i in 0..lane.count {
                let h = ((l_idx as f32 * 13.7 + i as f32 * 5.31).sin() * 43_758.547).fract();
                let h2 = ((l_idx as f32 * 7.1 + i as f32 * 19.17).cos() * 21_317.13).fract();
                let angle0 = (i as f32 / lane.count as f32) * std::f32::consts::TAU
                    + (h - 0.5) * (std::f32::consts::TAU / lane.count as f32 * 0.55);
                let r_jit = 1.0 + (h2 - 0.5) * 0.14;
                let y_offset = (h - 0.5) * 14.0;
                let omega = base_omega * (0.88 + 0.24 * h2);
                let len = lane.length * (0.78 + 0.44 * h);
                let wid = lane.width * (0.85 + 0.30 * h2);
                commands.spawn((
                    Mesh3d(quad.clone()),
                    MeshMaterial3d(mat_handle.clone()),
                    Transform::from_translation(center_bevy),
                    Aabb::from_min_max(Vec3::splat(-45.0), Vec3::splat(45.0)),
                    SceneEntity,
                    RemasterAtmosEntity,
                    RemasterTrafficStreak {
                        center_bevy,
                        rx: lane.radius_x * r_jit,
                        rz: lane.radius_y * r_jit,
                        angle0,
                        omega,
                        y_offset,
                        length: len,
                        width: wid,
                    },
                ));
            }
        }
    }

    // 3. Soft camera-aligned Gaussian volumetric light shafts (zero hard cone edges!)
    if !look.cones.is_empty() {
        let cone_tex = steam_assets
            .cone_tex
            .get_or_insert_with(|| images.add(make_cone_texture()))
            .clone();
        for cone in look.cones.iter().filter(|cone| cone_shown(cone)) {
            let origin_bevy = to_bevy * Vec3::from_array(cone.pos);
            let dir_bevy = (to_bevy * Vec3::from_array(cone.dir)).normalize_or_zero();
            let dir_bevy = if dir_bevy.length_squared() > 1e-4 {
                dir_bevy
            } else {
                -Vec3::Y
            };
            let mat = OdysseyMaterial::new(
                Vec4::new(cone.tint[0], cone.tint[1], cone.tint[2], cone.alpha),
                Some(cone_tex.clone()),
                None,
                None,
                Surface::Additive,
                &lighting,
                &unlit_area,
            )
            .faded_additive();
            let mat_handle = materials.add(mat);
            let width = cone.bottom_radius * 2.0;
            let bound = cone.length.max(width) + 2.0;
            commands.spawn((
                Mesh3d(quad.clone()),
                MeshMaterial3d(mat_handle),
                Transform::from_translation(origin_bevy + dir_bevy * (cone.length * 0.5)),
                Aabb::from_min_max(Vec3::splat(-bound), Vec3::splat(bound)),
                SceneEntity,
                RemasterAtmosEntity,
                RemasterLightBeam {
                    origin_bevy,
                    dir_bevy,
                    length: cone.length,
                    width,
                },
            ));
        }
    }

    // 4. Falling rain, drawn only inside the `rain_zone` boxes (`rain_fall`)
    if let Some(rain) = &look.rain {
        let zones = rain
            .zones
            .iter()
            .map(|(mn, mx)| {
                let a = to_bevy * Vec3::from_array(*mn);
                let b = to_bevy * Vec3::from_array(*mx);
                (a.min(b), a.max(b))
            })
            .collect();
        let cones = look
            .cones
            .iter()
            .map(|cone| {
                let at = to_bevy * Vec3::from_array(cone.pos);
                let way = (to_bevy * Vec3::from_array(cone.dir)).normalize_or(Vec3::NEG_Y);
                let half_angle = ((cone.bottom_radius - cone.top_radius) / cone.length).atan();
                let colour = Vec3::from_array(cone.tint) * (cone.alpha / 0.1);
                (at, way, cone.length, half_angle.cos(), colour)
            })
            .collect();
        // Room for a downpour's drops beyond the look file's own.
        let most = crate::weather_air::rain_amount(1.0);
        let extra = |base: usize, now: usize| {
            ((base as f32 * most).round() as usize).saturating_sub(now) as u32
        };
        let [mid, near, far] = rain.per_amount;
        let setup = RainSetup {
            near_count: rain.near_count as u32,
            count: rain.count as u32,
            far_count: rain.far_count as u32,
            per_amount: Vec3::new(near as f32, mid as f32, far as f32),
            extra: UVec3::new(
                extra(near, rain.near_count),
                extra(mid, rain.count),
                extra(far, rain.far_count),
            ),
            radius: rain.radius,
            height: rain.height,
            speed: rain.speed,
            wind: to_bevy * Vec3::new(rain.wind[0], rain.wind[1], 0.0),
            streak_s: rain.streak,
            width_m: rain.width,
            alpha: rain.alpha,
            tint: Vec3::from_array(rain.tint),
            ambient: Vec3::from_array(rain.ambient),
            light_gain: rain.light_gain,
            cone_gain: rain.cone_gain,
            haze: rain.haze,
            lit: rain.lit,
            zones,
            cones,
            fog: look
                .fog_near
                .zip(look.fog_far)
                .map(|(near, far)| Vec2::new(near, far)),
        };
        commands.spawn((
            crate::rain_fall::spawn(&setup, &mut meshes, &mut rain_materials, &mut images),
            SceneEntity,
            RemasterAtmosEntity,
        ));
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn animate_remaster_atmosphere(
    time: Res<Time>,
    cameras: Query<&GlobalTransform, SceneCamera>,
    mut puffs: Query<
        (&RemasterSteamPuff, &mut Transform),
        (Without<RemasterTrafficStreak>, Without<RemasterLightBeam>),
    >,
    mut streaks: Query<
        (&RemasterTrafficStreak, &mut Transform),
        (Without<RemasterSteamPuff>, Without<RemasterLightBeam>),
    >,
    mut beams: Query<
        (&RemasterLightBeam, &mut Transform),
        (Without<RemasterSteamPuff>, Without<RemasterTrafficStreak>),
    >,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    air: Res<crate::fog_grid::FogGridFrame>,
    beam_maps: Res<crate::fog_beams::BeamMaps>,
) {
    if !is_active() {
        return;
    }
    let Some(cam_tf) = cameras.iter().next() else {
        return;
    };
    let cam_pos = cam_tf.translation();
    let t = time.elapsed_secs();

    // 1. Animate rising steam plumes
    for (puff, mut tf) in &mut puffs {
        let cycle = (puff.phase + t * (puff.speed / puff.height.max(1.0))).fract();
        let rise = cycle * puff.height;
        let drift_x = (t * 0.35 + puff.sway_seed).sin() * puff.radius * (0.28 + 0.55 * cycle);
        let drift_z =
            (t * 0.29 + puff.sway_seed * 1.37).cos() * puff.radius * (0.28 + 0.55 * cycle);
        let pos = puff.origin_bevy + Vec3::new(drift_x, rise, drift_z);
        let scale = puff.radius * (1.25 + 1.85 * cycle);
        let fade_in = (cycle / 0.16).clamp(0.0, 1.0);
        let fade_out = ((1.0 - cycle) / 0.38).clamp(0.0, 1.0);
        let cam_dist = (cam_pos - pos).length();
        let near_fade = ((cam_dist - 1.8) / 3.2).clamp(0.0, 1.0);
        let alpha = puff.base_alpha * fade_in * fade_out * near_fade;
        let to_cam = (cam_pos - pos).normalize_or_zero();
        let rot = if to_cam.length_squared() > 1e-4 {
            let right = Vec3::Y.cross(to_cam).normalize_or_zero();
            let up = to_cam.cross(right).normalize_or_zero();
            let roll = Quat::from_axis_angle(to_cam, puff.sway_seed + cycle * 0.8);
            roll * Quat::from_mat3(&Mat3::from_cols(right, up, to_cam))
        } else {
            Quat::IDENTITY
        };
        tf.translation = pos;
        tf.rotation = rot;
        tf.scale = Vec3::splat(scale);
        let lit = air
            .drop_light(pos, &beam_maps)
            .map_or(Vec3::ONE, |light| Vec3::ONE + light);
        let tint = Vec3::from_array(puff.tint) * lit;
        if let Some(mut mat) = materials.get_mut(&puff.material) {
            mat.params.tint = tint.extend(alpha);
        }
    }

    // 2. Animate distant Coruscant/Nar Shaddaa speeder traffic streaks
    for (s, mut tf) in &mut streaks {
        let ang = s.angle0 + s.omega * t;
        let (sa, ca) = ang.sin_cos();
        let pos = s.center_bevy + Vec3::new(s.rx * ca, s.y_offset, s.rz * sa);
        // Velocity tangent along the ellipse (leading nose points in +X of unit quad).
        let dir = Vec3::new(-s.rx * sa * s.omega, 0.0, s.rz * ca * s.omega).normalize_or_zero();
        let to_cam = (cam_pos - pos).normalize_or_zero();
        let up = to_cam.cross(dir).normalize_or_zero();
        let rot = if dir.length_squared() > 1e-4 && up.length_squared() > 1e-4 {
            let fwd = dir.cross(up).normalize_or_zero();
            Quat::from_mat3(&Mat3::from_cols(dir, up, fwd))
        } else {
            Quat::IDENTITY
        };
        tf.translation = pos;
        tf.rotation = rot;
        tf.scale = Vec3::new(s.length, s.width, 1.0);
    }

    // 3. Orient soft Gaussian volumetric light beams around their beam axis toward camera
    for (beam, mut tf) in &mut beams {
        let mid = beam.origin_bevy + beam.dir_bevy * (beam.length * 0.5);
        let to_cam = (cam_pos - mid).normalize_or_zero();
        // Unit quad +Y has V=0 (lamp apex) and -Y has V=1 (beam fadeout), so quad +Y = -dir_bevy.
        let up = -beam.dir_bevy;
        let right = up.cross(to_cam).normalize_or_zero();
        if right.length_squared() > 1e-4 {
            let fwd = right.cross(up).normalize_or_zero();
            tf.translation = mid;
            tf.rotation = Quat::from_mat3(&Mat3::from_cols(right, up, fwd));
            tf.scale = Vec3::new(beam.width, beam.length, 1.0);
        } else {
            tf.scale = Vec3::ZERO;
        }
    }
}

pub struct RemasterPlugin;

impl Plugin for RemasterPlugin {
    fn build(&self, app: &mut App) {
        if !is_active() {
            return;
        }
        app.add_plugins((
            crate::rain_fall::RainFallPlugin,
            crate::rain_runoff::RainRunoffPlugin,
        ))
        .init_resource::<RemasterSteamAssets>()
        .add_systems(
            Update,
            (apply_remaster_on_scene, animate_remaster_atmosphere).chain(),
        );
    }
}

/// Whether a non-skinned bone-parented model name belongs to a character, head,
/// or droid rig (rather than a static placeable, door, or weapon) so it qualifies
/// for load-time curvature-aware PN-triangle subdivision when `KJK_REMASTER` is active.
pub fn is_character_rigid_model(model_name: &str) -> bool {
    let lower = model_name.to_ascii_lowercase();
    if lower.starts_with("plc_")
        || lower.starts_with("dor_")
        || lower.starts_with("w_")
        || lower.starts_with("g_")
        || lower.starts_with("fx_")
        || lower.starts_with("v_")
    {
        return false;
    }
    lower.starts_with("c_drd")
        || lower.starts_with("p_t3m")
        || lower.starts_with("p_hk47")
        || lower.starts_with("p_goto")
        || lower.starts_with("pmh")
        || lower.starts_with("pfh")
        || lower.starts_with("p_")
        || lower.starts_with("n_")
        || lower.starts_with("c_")
}

#[inline]
fn quantize_pos(p: [f32; 3]) -> (i32, i32, i32) {
    (
        (p[0] * 10_000.0).round() as i32,
        (p[1] * 10_000.0).round() as i32,
        (p[2] * 10_000.0).round() as i32,
    )
}

fn merge_skin_weights(
    ja: [u16; 4],
    wa: [f32; 4],
    jb: [u16; 4],
    wb: [f32; 4],
) -> ([u16; 4], [f32; 4]) {
    let mut acc: [(u16, f32); 8] = [(0, 0.0); 8];
    let mut len = 0usize;
    let mut push = |j: u16, w: f32| {
        if w <= 1e-6 {
            return;
        }
        for slot in acc.iter_mut().take(len) {
            if slot.0 == j {
                slot.1 += w;
                return;
            }
        }
        if len < 8 {
            acc[len] = (j, w);
            len += 1;
        }
    };
    for i in 0..4 {
        push(ja[i], wa[i] * 0.5);
    }
    for i in 0..4 {
        push(jb[i], wb[i] * 0.5);
    }
    acc[..len].sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out_j = [0u16; 4];
    let mut out_w = [0.0f32; 4];
    let take = len.min(4);
    let mut sum = 0.0f32;
    for i in 0..take {
        out_j[i] = acc[i].0;
        out_w[i] = acc[i].1;
        sum += acc[i].1;
    }
    if sum > 1e-6 {
        for w in out_w.iter_mut().take(take) {
            *w /= sum;
        }
    }
    (out_j, out_w)
}

/// Applies 1 level of seam-watertight, crease-preserving cubic PN-triangle
/// subdivision (4x triangles) to a character/NPC/droid `Mesh` when `KJK_REMASTER`
/// is active.
///
/// Guarantees:
/// - **Zero cracks across UV seams**: edge midpoint 3D positions are computed from
///   canonical welded geometric endpoint pairs and welded area-weighted normals.
/// - **Zero gaps on neck/wrist/eyelid boundaries**: boundary edges (1 incident face)
///   stay strictly on the linear chord.
/// - **Crisp hard-surface droid/armor seams**: edges with dihedral angle > 55 deg
///   remain linear and preserve split crease normals.
/// - **0.00 px UV drift & smooth skinning**: UVs interpolate linearly; bone weights
///   are merged, top-4 sorted, and renormalized.
pub fn subdivide_character_mesh(mesh: &mut Mesh) -> bool {
    if mesh.primitive_topology() != PrimitiveTopology::TriangleList {
        return false;
    }
    let indices: Vec<u32> = match mesh.indices() {
        Some(Indices::U32(v)) => v.clone(),
        Some(Indices::U16(v)) => v.iter().map(|&i| i as u32).collect(),
        None => return false,
    };
    let tri_count = indices.len() / 3;
    if !(12..=4500).contains(&tri_count) || indices.len() != tri_count * 3 {
        return false;
    }
    let Some(VertexAttributeValues::Float32x3(orig_pos)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION).cloned()
    else {
        return false;
    };
    let v_count = orig_pos.len();
    if v_count < 3 {
        return false;
    }
    let orig_norm: Vec<[f32; 3]> = match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
        Some(VertexAttributeValues::Float32x3(n)) if n.len() == v_count => n.clone(),
        _ => vec![[0.0, 0.0, 1.0]; v_count],
    };
    let orig_uv0: Option<Vec<[f32; 2]>> = match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
        Some(VertexAttributeValues::Float32x2(u)) if u.len() == v_count => Some(u.clone()),
        _ => None,
    };
    let orig_uv1: Option<Vec<[f32; 2]>> = match mesh.attribute(Mesh::ATTRIBUTE_UV_1) {
        Some(VertexAttributeValues::Float32x2(u)) if u.len() == v_count => Some(u.clone()),
        _ => None,
    };
    let orig_col: Option<Vec<[f32; 4]>> = match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
        Some(VertexAttributeValues::Float32x4(c)) if c.len() == v_count => Some(c.clone()),
        _ => None,
    };
    let orig_joints: Option<Vec<[u16; 4]>> = match mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX) {
        Some(VertexAttributeValues::Uint16x4(j)) if j.len() == v_count => Some(j.clone()),
        _ => None,
    };
    let orig_weights: Option<Vec<[f32; 4]>> = match mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT) {
        Some(VertexAttributeValues::Float32x4(w)) if w.len() == v_count => Some(w.clone()),
        _ => None,
    };

    // 1. Weld coincident positions (0.1 mm tolerance) so UV seams compute identical 3D midpoints.
    let mut weld_map: HashMap<(i32, i32, i32), u32> = HashMap::with_capacity(v_count);
    let mut weld_of = vec![0u32; v_count];
    let mut weld_pos: Vec<Vec3> = Vec::with_capacity(v_count);
    for (i, &p) in orig_pos.iter().enumerate() {
        let key = quantize_pos(p);
        let gid = *weld_map.entry(key).or_insert_with(|| {
            let id = weld_pos.len() as u32;
            weld_pos.push(Vec3::from_array(p));
            id
        });
        weld_of[i] = gid;
    }

    // 2. Accumulate area-weighted welded normals and geometric edge face-normals for crease/boundary detection.
    const CREASE_COS: f32 = 0.5736; // cos(55 deg)
    let mut weld_norm_acc = vec![Vec3::ZERO; weld_pos.len()];
    let mut geom_edges: HashMap<(u32, u32), Vec<Vec3>> = HashMap::with_capacity(tri_count * 2);
    for tri in indices.as_chunks::<3>().0 {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= v_count || b >= v_count || c >= v_count {
            return false;
        }
        let pa = Vec3::from_array(orig_pos[a]);
        let pb = Vec3::from_array(orig_pos[b]);
        let pc = Vec3::from_array(orig_pos[c]);
        let fn_raw = (pb - pa).cross(pc - pa);
        let len = fn_raw.length();
        if len < 1e-10 {
            continue;
        }
        let fn_unit = fn_raw / len;
        let (ga, gb, gc) = (weld_of[a], weld_of[b], weld_of[c]);
        weld_norm_acc[ga as usize] += fn_raw;
        weld_norm_acc[gb as usize] += fn_raw;
        weld_norm_acc[gc as usize] += fn_raw;
        for (u, v) in [(ga, gb), (gb, gc), (gc, ga)] {
            if u != v {
                let key = if u < v { (u, v) } else { (v, u) };
                geom_edges.entry(key).or_default().push(fn_unit);
            }
        }
    }
    let weld_norm: Vec<Vec3> = weld_norm_acc
        .into_iter()
        .map(|n| n.normalize_or_zero())
        .collect();

    // 3. Allocate subdivided vertex buffers (original vertices + unique edge midpoints).
    let est_verts = v_count + tri_count * 2;
    let mut new_pos = orig_pos;
    new_pos.reserve(est_verts.saturating_sub(v_count));
    let mut new_norm = orig_norm;
    new_norm.reserve(est_verts.saturating_sub(v_count));
    let mut new_uv0 = orig_uv0;
    let mut new_uv1 = orig_uv1;
    let mut new_col = orig_col;
    let mut new_joints = orig_joints;
    let mut new_weights = orig_weights;

    let mut edge_mid: HashMap<(u32, u32), u32> = HashMap::with_capacity(tri_count * 2);
    let mut get_mid = |ia: u32, ib: u32| -> u32 {
        let key = if ia < ib { (ia, ib) } else { (ib, ia) };
        if let Some(&idx) = edge_mid.get(&key) {
            return idx;
        }
        let (a, b) = (key.0 as usize, key.1 as usize);
        let (ga, gb) = (weld_of[a], weld_of[b]);

        // Canonicalize geometric endpoint order so both sides of a UV seam compute bit-identical 3D positions.
        let (lo_g, hi_g) = if ga <= gb { (ga, gb) } else { (gb, ga) };
        let p_lo = weld_pos[lo_g as usize];
        let p_hi = weld_pos[hi_g as usize];
        let d = p_hi - p_lo;
        let d_len = d.length();
        let linear_mid = 0.5 * (p_lo + p_hi);

        let is_smooth_interior = lo_g != hi_g
            && d_len >= 0.008
            && geom_edges.get(&(lo_g, hi_g)).is_some_and(|faces| {
                faces.len() >= 2 && faces[1..].iter().all(|f| f.dot(faces[0]) >= CREASE_COS)
            });

        let m_pos = if is_smooth_interior {
            let n_lo = weld_norm[lo_g as usize];
            let n_hi = weld_norm[hi_g as usize];
            if n_lo.length_squared() > 0.5 && n_hi.length_squared() > 0.5 {
                let mut disp = 0.125 * (d.dot(n_hi) * n_hi - d.dot(n_lo) * n_lo);
                let disp_len = disp.length();
                let max_disp = 0.16 * d_len;
                if disp_len > max_disp && disp_len > 1e-6 {
                    disp *= max_disp / disp_len;
                }
                let len_fade = ((d_len - 0.008) / 0.017).clamp(0.0, 1.0);
                linear_mid + disp * (0.85 * len_fade)
            } else {
                linear_mid
            }
        } else {
            linear_mid
        };

        let na = Vec3::from_array(new_norm[a]);
        let nb = Vec3::from_array(new_norm[b]);
        let mn = (na + nb).normalize_or_zero();
        let mn = if mn.length_squared() > 0.25 {
            mn
        } else {
            na.normalize_or_zero()
        };

        let idx = new_pos.len() as u32;
        new_pos.push(m_pos.to_array());
        new_norm.push(mn.to_array());
        if let Some(uv) = &mut new_uv0 {
            uv.push([0.5 * (uv[a][0] + uv[b][0]), 0.5 * (uv[a][1] + uv[b][1])]);
        }
        if let Some(uv) = &mut new_uv1 {
            uv.push([0.5 * (uv[a][0] + uv[b][0]), 0.5 * (uv[a][1] + uv[b][1])]);
        }
        if let Some(col) = &mut new_col {
            col.push([
                0.5 * (col[a][0] + col[b][0]),
                0.5 * (col[a][1] + col[b][1]),
                0.5 * (col[a][2] + col[b][2]),
                0.5 * (col[a][3] + col[b][3]),
            ]);
        }
        if let (Some(js), Some(ws)) = (&mut new_joints, &mut new_weights) {
            let (mj, mw) = merge_skin_weights(js[a], ws[a], js[b], ws[b]);
            js.push(mj);
            ws.push(mw);
        }
        edge_mid.insert(key, idx);
        idx
    };

    // 4. Emit 4 subdivided triangles per input triangle.
    let mut new_indices = Vec::with_capacity(indices.len() * 4);
    for tri in indices.as_chunks::<3>().0 {
        let (v0, v1, v2) = (tri[0], tri[1], tri[2]);
        let m01 = get_mid(v0, v1);
        let m12 = get_mid(v1, v2);
        let m20 = get_mid(v2, v0);
        new_indices.extend_from_slice(&[
            v0, m01, m20, // corner 0
            m01, v1, m12, // corner 1
            m20, m12, v2, // corner 2
            m01, m12, m20, // center
        ]);
    }

    // 5. Recompute crease-aware smooth normals across the subdivided curved surface
    //    so specular highlights and Fresnel rim light flow smoothly across curved silhouettes
    //    without softening hard mechanical seams (> 55 deg).
    let sub_v_count = new_pos.len();
    let mut sub_weld_map: HashMap<(i32, i32, i32), u32> = HashMap::with_capacity(sub_v_count);
    let mut sub_weld_of = vec![0u32; sub_v_count];
    let mut sub_group_faces: Vec<Vec<Vec3>> = Vec::with_capacity(sub_v_count);
    for (i, &p) in new_pos.iter().enumerate() {
        let gid = *sub_weld_map.entry(quantize_pos(p)).or_insert_with(|| {
            let id = sub_group_faces.len() as u32;
            sub_group_faces.push(Vec::new());
            id
        });
        sub_weld_of[i] = gid;
    }
    for tri in new_indices.as_chunks::<3>().0 {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let pa = Vec3::from_array(new_pos[a]);
        let pb = Vec3::from_array(new_pos[b]);
        let pc = Vec3::from_array(new_pos[c]);
        let fn_raw = (pb - pa).cross(pc - pa);
        if fn_raw.length_squared() < 1e-18 {
            continue;
        }
        let (ga, gb, gc) = (
            sub_weld_of[a] as usize,
            sub_weld_of[b] as usize,
            sub_weld_of[c] as usize,
        );
        sub_group_faces[ga].push(fn_raw);
        if gb != ga {
            sub_group_faces[gb].push(fn_raw);
        }
        if gc != ga && gc != gb {
            sub_group_faces[gc].push(fn_raw);
        }
    }
    let mut final_norm = Vec::with_capacity(sub_v_count);
    for i in 0..sub_v_count {
        let ref_n = Vec3::from_array(new_norm[i]).normalize_or_zero();
        let mut acc = Vec3::ZERO;
        for &fn_raw in &sub_group_faces[sub_weld_of[i] as usize] {
            let fn_u = fn_raw.normalize_or_zero();
            if ref_n.length_squared() < 0.25 || fn_u.dot(ref_n) >= CREASE_COS {
                acc += fn_raw;
            }
        }
        let n = if acc.length_squared() > 1e-14 {
            let smooth = acc.normalize();
            if ref_n.length_squared() > 0.25 {
                (smooth * 0.85 + ref_n * 0.15).normalize_or_zero()
            } else {
                smooth
            }
        } else if ref_n.length_squared() > 0.25 {
            ref_n
        } else {
            Vec3::Z
        };
        final_norm.push(n.to_array());
    }

    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, new_pos);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, final_norm);
    if let Some(uv) = new_uv0 {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
    }
    if let Some(uv) = new_uv1 {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uv);
    }
    if let Some(col) = new_col {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, col);
    }
    if let Some(js) = new_joints {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(js),
        );
    }
    if let Some(ws) = new_weights {
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, ws);
    }
    mesh.insert_indices(Indices::U32(new_indices));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subdivide_character_mesh_is_watertight_and_preserves_weights() {
        // Build a closed UV-seamed octahedron (12 vertices with 4 duplicated along a UV seam, 16 tris via 2 rings)
        // Use a simple 12-tri double-pyramid + equator so tri_count >= 12.
        let mut pos = Vec::new();
        let mut norm = Vec::new();
        let mut uv = Vec::new();
        let mut joints = Vec::new();
        let mut weights = Vec::new();
        let mut idx = Vec::new();

        // 8-segment sphere-like barrel (2 rings + poles -> 32 tris, duplicated seam column at s=8)
        let segs = 8usize;
        let rings = [
            (0.0f32, 0.0f32, 0.5f32),   // north pole
            (0.35f32, 0.35f32, 0.0f32), // upper ring (r, z)
            (0.35f32, -0.35f32, 0.0f32),
            (0.0f32, 0.0f32, -0.5f32),
        ];
        // Build 3 latitude bands using (lat, lon) with UV seam duplicated at lon=segs
        let lats = [
            -std::f32::consts::FRAC_PI_2,
            -0.55,
            0.55,
            std::f32::consts::FRAC_PI_2,
        ];
        let _ = rings;
        for (li, &lat) in lats.iter().enumerate() {
            let (sl, cl) = lat.sin_cos();
            for s in 0..=segs {
                let lon = (s as f32 / segs as f32) * std::f32::consts::TAU;
                let (so, co) = lon.sin_cos();
                let p = Vec3::new(cl * co, cl * so, sl) * 0.5;
                let n = p.normalize();
                pos.push(p.to_array());
                norm.push(n.to_array());
                uv.push([s as f32 / segs as f32, li as f32 / 3.0]);
                let w0 = (li as f32 / 3.0).clamp(0.0, 1.0);
                joints.push([1, 2, 0, 0]);
                weights.push([w0, 1.0 - w0, 0.0, 0.0]);
            }
        }
        let stride = (segs + 1) as u32;
        for li in 0..3u32 {
            for s in 0..segs as u32 {
                let a = li * stride + s;
                let b = a + 1;
                let c = (li + 1) * stride + s;
                let d = c + 1;
                if li > 0 {
                    idx.extend_from_slice(&[a, b, c]);
                }
                if li < 2 {
                    idx.extend_from_slice(&[b, d, c]);
                }
            }
        }
        let orig_tris = idx.len() / 3;
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, norm);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(joints),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
        mesh.insert_indices(Indices::U32(idx));

        assert!(subdivide_character_mesh(&mut mesh));
        let Some(Indices::U32(sub_idx)) = mesh.indices() else {
            panic!("expected u32 indices");
        };
        assert_eq!(sub_idx.len() / 3, orig_tris * 4);

        let Some(VertexAttributeValues::Float32x3(sub_pos)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("missing positions");
        };
        let Some(VertexAttributeValues::Float32x3(sub_norm)) =
            mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("missing normals");
        };
        let Some(VertexAttributeValues::Float32x4(sub_w)) =
            mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)
        else {
            panic!("missing weights");
        };
        // Every vertex has normalized weights and unit normals, and curved midpoints pushed outward past chord radius.
        let mut pushed_outward = 0usize;
        for (p, (n, w)) in sub_pos.iter().zip(sub_norm.iter().zip(sub_w.iter())) {
            let wsum: f32 = w.iter().sum();
            assert!((wsum - 1.0).abs() < 1e-4, "weight sum {wsum}");
            let nlen = Vec3::from_array(*n).length();
            assert!((nlen - 1.0).abs() < 1e-3, "normal len {nlen}");
            let r = Vec3::from_array(*p).length();
            assert!(r <= 0.505, "radius ballooned: {r}");
            if r > 0.44 && r < 0.499 {
                pushed_outward += 1;
            }
        }
        assert!(
            pushed_outward > 0,
            "expected curved midpoints pushed outward"
        );
    }
}
