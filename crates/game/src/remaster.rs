//! Opt-in remaster look overrides, companion glow maps, wet floors, height fog,
//! and view-only atmospheric steam plumes gated behind `KJK_REMASTER`.
//!
//! When `KJK_REMASTER` is unset or empty, this module is completely dormant and
//! kjk draws identically to `origin/main`. Never read by `sim`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::lifecycle_view::SceneCamera;
use crate::material::{AreaLight, Lighting, OdysseyMaterial, Surface};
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
}

/// Outdoor camera-local ambient rain configuration (strictly clipped to `rain_zones`).
#[derive(Clone, Debug)]
pub struct RainConfig {
    pub count: usize,
    pub radius: f32,
    pub height: f32,
    pub speed: f32,
    pub alpha: f32,
    pub tint: [f32; 3],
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
    pub steam: Vec<SteamPlume>,
    pub traffic: Vec<TrafficLane>,
    pub cones: Vec<LightCone>,
    pub rain: Option<RainConfig>,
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
        steam: Vec::new(),
        traffic: Vec::new(),
        cones: Vec::new(),
        rain: None,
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
        let count = rain_tbl
            .get("count")
            .and_then(|v| v.as_integer())
            .map(|n| n.clamp(0, 160) as usize)
            .unwrap_or(64);
        if count > 0 {
            look.rain = Some(RainConfig {
                count,
                radius: get_f32(rain_tbl, "radius").unwrap_or(16.0).max(4.0),
                height: get_f32(rain_tbl, "height").unwrap_or(14.0).max(4.0),
                speed: get_f32(rain_tbl, "speed").unwrap_or(15.0).max(2.0),
                alpha: get_f32(rain_tbl, "alpha").unwrap_or(0.18).clamp(0.01, 0.8),
                tint: get_vec3(rain_tbl, "tint").unwrap_or([0.65, 0.78, 0.86]),
                zones,
            });
        }
    }
    info!(
        "KJK_REMASTER: loaded {} (water={:.2}, emissive={:.2}, height_fog={:.2}, steam={}, traffic={}, cones={}, rain={})",
        path.display(),
        look.water_amount,
        look.emissive_strength,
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

/// View-only camera-local outdoor raindrop streak (clipped to outdoor `rain_zones`).
#[derive(Component)]
struct RemasterRainDrop {
    seed: Vec3,
    radius: f32,
    height: f32,
    speed: f32,
    streak_len: f32,
    streak_w: f32,
}

/// Outdoor rain AABBs in Bevy world space for the active scene.
#[derive(Resource, Default)]
struct RemasterRainZones(Vec<(Vec3, Vec3)>);

/// Cached procedural meshes and textures for remaster atmosphere effects.
#[derive(Resource, Default)]
struct RemasterSteamAssets {
    mesh: Option<Handle<Mesh>>,
    texture: Option<Handle<Image>>,
    streak_tex: Option<Handle<Image>>,
    rain_tex: Option<Handle<Image>>,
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

/// Delicate additive raindrop streak texture (vertical along V).
fn make_rain_texture() -> Image {
    const W: u32 = 16;
    const H: u32 = 64;
    let mut data = vec![0u8; (W * H * 4) as usize];
    for y in 0..H {
        let v = (y as f32 + 0.5) / H as f32;
        // Soft taper at top (v=0) and bright droplet bead near bottom (v=0.82).
        let env_y = (v / 0.82).min(1.0).powf(1.4) * ((1.0 - v) / 0.18).min(1.0);
        for x in 0..W {
            let u = (x as f32 + 0.5) / W as f32 * 2.0 - 1.0;
            let env_x = (-u * u * 5.0).exp();
            let a = (env_x * env_y).clamp(0.0, 1.0);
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
    mut rain_zones: ResMut<RemasterRainZones>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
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
    rain_zones.0.clear();
    let module = crate::warmup::module_of(&scene.0.name);
    let Some(look) = load_look(&module) else {
        return;
    };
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
        for cone in &look.cones {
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

    // 4. Camera-local outdoor night rain streaks (strictly clipped to `rain_zone` AABBs)
    if let Some(rain) = &look.rain {
        for (mn, mx) in &rain.zones {
            let a = to_bevy * Vec3::from_array(*mn);
            let b = to_bevy * Vec3::from_array(*mx);
            rain_zones.0.push((a.min(b), a.max(b)));
        }
        let rain_tex = steam_assets
            .rain_tex
            .get_or_insert_with(|| images.add(make_rain_texture()))
            .clone();
        let mat = OdysseyMaterial::new(
            Vec4::new(rain.tint[0], rain.tint[1], rain.tint[2], rain.alpha),
            Some(rain_tex),
            None,
            None,
            Surface::Additive,
            &lighting,
            &unlit_area,
        )
        .faded_additive();
        let mat_handle = materials.add(mat);
        for i in 0..rain.count {
            let fi = i as f32 + 1.0;
            let sx = ((fi * 12.9898).sin() * 43_758.547).fract();
            let sy = ((fi * 78.233).sin() * 43_758.547).fract();
            let sz = ((fi * 37.719).sin() * 43_758.547).fract();
            commands.spawn((
                Mesh3d(quad.clone()),
                MeshMaterial3d(mat_handle.clone()),
                Transform::from_scale(Vec3::ZERO),
                Aabb::from_min_max(Vec3::splat(-2.0), Vec3::splat(2.0)),
                SceneEntity,
                RemasterAtmosEntity,
                RemasterRainDrop {
                    seed: Vec3::new(sx, sy, sz),
                    radius: rain.radius,
                    height: rain.height,
                    speed: rain.speed * (0.85 + 0.30 * sz),
                    streak_len: 0.52 + 0.34 * sx,
                    streak_w: 0.015 + 0.008 * sy,
                },
            ));
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn animate_remaster_atmosphere(
    time: Res<Time>,
    cameras: Query<&GlobalTransform, SceneCamera>,
    rain_zones: Res<RemasterRainZones>,
    mut puffs: Query<
        (&RemasterSteamPuff, &mut Transform),
        (
            Without<RemasterTrafficStreak>,
            Without<RemasterRainDrop>,
            Without<RemasterLightBeam>,
        ),
    >,
    mut streaks: Query<
        (&RemasterTrafficStreak, &mut Transform),
        (
            Without<RemasterSteamPuff>,
            Without<RemasterRainDrop>,
            Without<RemasterLightBeam>,
        ),
    >,
    mut beams: Query<
        (&RemasterLightBeam, &mut Transform),
        (
            Without<RemasterSteamPuff>,
            Without<RemasterTrafficStreak>,
            Without<RemasterRainDrop>,
        ),
    >,
    mut drops: Query<
        (&RemasterRainDrop, &mut Transform),
        (
            Without<RemasterSteamPuff>,
            Without<RemasterTrafficStreak>,
            Without<RemasterLightBeam>,
        ),
    >,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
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
        if let Some(mut mat) = materials.get_mut(&puff.material) {
            mat.params.tint = Vec4::new(puff.tint[0], puff.tint[1], puff.tint[2], alpha);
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

    // 4. Animate camera-local outdoor rain streaks (hidden indoors!)
    let fall_dir = Vec3::new(0.09, -1.0, -0.05).normalize();
    for (drop, mut tf) in &mut drops {
        let span = drop.radius * 2.0;
        let wx =
            ((drop.seed.x * span - cam_pos.x + t * 1.1).rem_euclid(span)) - drop.radius + cam_pos.x;
        let wz =
            ((drop.seed.z * span - cam_pos.z - t * 0.6).rem_euclid(span)) - drop.radius + cam_pos.z;
        let wy = ((drop.seed.y * drop.height - t * drop.speed - cam_pos.y).rem_euclid(drop.height))
            - drop.height * 0.35
            + cam_pos.y;
        let pos = Vec3::new(wx, wy, wz);
        let in_outdoor_zone = rain_zones.0.is_empty()
            || rain_zones.0.iter().any(|(mn, mx)| {
                pos.x >= mn.x
                    && pos.x <= mx.x
                    && pos.y >= mn.y
                    && pos.y <= mx.y
                    && pos.z >= mn.z
                    && pos.z <= mx.z
            });
        let cam_d = (cam_pos - pos).length();
        if !in_outdoor_zone || cam_d < 2.2 {
            tf.scale = Vec3::ZERO;
            continue;
        }
        let to_cam = (cam_pos - pos) / cam_d;
        let right = fall_dir.cross(to_cam).normalize_or_zero();
        if right.length_squared() < 1e-4 {
            tf.scale = Vec3::ZERO;
            continue;
        }
        let up = -fall_dir;
        let fwd = right.cross(up).normalize_or_zero();
        tf.translation = pos;
        tf.rotation = Quat::from_mat3(&Mat3::from_cols(right, up, fwd));
        tf.scale = Vec3::new(drop.streak_w, drop.streak_len, 1.0);
    }
}

pub struct RemasterPlugin;

impl Plugin for RemasterPlugin {
    fn build(&self, app: &mut App) {
        if !is_active() {
            return;
        }
        app.init_resource::<RemasterSteamAssets>()
            .init_resource::<RemasterRainZones>()
            .add_systems(
                Update,
                (apply_remaster_on_scene, animate_remaster_atmosphere).chain(),
            );
    }
}
