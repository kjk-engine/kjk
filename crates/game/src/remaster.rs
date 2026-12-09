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
    info!(
        "KJK_REMASTER: loaded {} (water={:.2}, emissive={:.2}, height_fog={:.2}, steam_plumes={})",
        path.display(),
        look.water_amount,
        look.emissive_strength,
        look.height_fog_density,
        look.steam.len()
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

/// Cached procedural soft steam puff texture and unit quad mesh.
#[derive(Resource, Default)]
struct RemasterSteamAssets {
    mesh: Option<Handle<Mesh>>,
    texture: Option<Handle<Image>>,
}

fn make_steam_texture() -> Image {
    const SIZE: u32 = 128;
    let mut data = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        let fy = (y as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
        for x in 0..SIZE {
            let fx = (x as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
            let r = (fx * fx + fy * fy).sqrt();
            // Soft radial gaussian + wispy multi-lobe cloud modulation so puffs never look like circles.
            let radial = (1.0 - r).clamp(0.0, 1.0);
            let soft = radial * radial * (3.0 - 2.0 * radial);
            let wisp1 = 0.5 + 0.5 * ((fx * 3.1 + fy * 1.7).sin() * (fy * 2.7 - fx * 1.9).cos());
            let wisp2 =
                0.5 + 0.5 * ((fx * 6.3 - fy * 4.1 + 1.2).sin() * (fy * 5.2 + fx * 3.8).cos());
            let cloud = soft * (0.58 + 0.28 * wisp1 + 0.14 * wisp2);
            let a = (cloud.clamp(0.0, 1.0) * 255.0).round() as u8;
            let idx = ((y * SIZE + x) * 4) as usize;
            data[idx] = 235;
            data[idx + 1] = 240;
            data[idx + 2] = 242;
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
    mesh.insert_indices(Indices::U16(vec![0, 1, 2, 0, 2, 3]));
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
    old_puffs: Query<Entity, With<RemasterSteamPuff>>,
) {
    if !is_active() {
        return;
    }
    let Some(scene) = scene else { return };
    if !scene.is_changed() {
        return;
    }
    for e in &old_puffs {
        commands.entity(e).despawn();
    }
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
    if look.steam.is_empty() {
        return;
    }
    let quad = steam_assets
        .mesh
        .get_or_insert_with(|| meshes.add(make_unit_quad()))
        .clone();
    let tex = steam_assets
        .texture
        .get_or_insert_with(|| images.add(make_steam_texture()))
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
    for (p_idx, plume) in look.steam.iter().enumerate() {
        let origin_bevy = to_bevy * Vec3::from_array(plume.pos);
        for i in 0..plume.puffs {
            let phase = (i as f32 + (p_idx as f32 * 0.37).fract()) / plume.puffs as f32;
            let sway_seed = (p_idx as f32 * 7.13 + i as f32 * 2.41) * 1.7;
            let mut mat = OdysseyMaterial::new(
                Vec4::new(plume.tint[0], plume.tint[1], plume.tint[2], plume.alpha),
                Some(tex.clone()),
                None,
                None,
                Surface::Blend,
                &lighting,
                &unlit_area,
            );
            mat = mat.unlit_unshadowed();
            let mat_handle = materials.add(mat);
            commands.spawn((
                Mesh3d(quad.clone()),
                MeshMaterial3d(mat_handle.clone()),
                Transform::from_translation(origin_bevy),
                Aabb::from_min_max(Vec3::splat(-8.0), Vec3::splat(8.0)),
                SceneEntity,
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

fn animate_remaster_steam(
    time: Res<Time>,
    cameras: Query<&GlobalTransform, SceneCamera>,
    mut puffs: Query<(&RemasterSteamPuff, &mut Transform)>,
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
    for (puff, mut tf) in &mut puffs {
        let cycle = (puff.phase + t * (puff.speed / puff.height.max(1.0))).fract();
        let rise = cycle * puff.height;
        let drift_x = (t * 0.35 + puff.sway_seed).sin() * puff.radius * (0.28 + 0.55 * cycle);
        let drift_z =
            (t * 0.29 + puff.sway_seed * 1.37).cos() * puff.radius * (0.28 + 0.55 * cycle);
        let pos = puff.origin_bevy + Vec3::new(drift_x, rise, drift_z);
        let scale = puff.radius * (1.25 + 1.85 * cycle);
        // Smooth fade in at base (0..0.18) and smooth fade out at top (0.60..1.0).
        let fade_in = (cycle / 0.18).clamp(0.0, 1.0);
        let fade_out = ((1.0 - cycle) / 0.40).clamp(0.0, 1.0);
        let alpha = puff.base_alpha * fade_in * fade_out;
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
}

pub struct RemasterPlugin;

impl Plugin for RemasterPlugin {
    fn build(&self, app: &mut App) {
        if !is_active() {
            return;
        }
        app.init_resource::<RemasterSteamAssets>().add_systems(
            Update,
            (apply_remaster_on_scene, animate_remaster_steam).chain(),
        );
    }
}
