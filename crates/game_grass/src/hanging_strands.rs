//! Renders grown hanging plant strands (`Step 3`: bare camera-facing ribbons
//! with rounded tube normals, minimum 1.3 px screen width, prepass depth &
//! motion vectors, room lightmaps, contact shadows, and area fog).
//!
//! Draws only under Enhanced lighting when the area supplies hanging rules and
//! a valid `flora/<area>.hanging.bin`. Areas without hanging data and Classic
//! lighting spawn zero entities and pay zero cost.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::SystemTime;

use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use kjk_game::display::Display;
use kjk_game::hanging::{self, HangingBake, HangingRules, HangingView};
use kjk_game::scene::{self, Culling, SceneContent, SceneRoot};
use kjk_game::viewer::LoadedScene;

use crate::{
    BAKED, CLOCK, FOGGED, GrassMaterial, GrassParams, LIGHTMAPPED, LINEAR_LIGHTMAP, STRAND_INFO,
};

/// A spawned hanging-strand batch for one `(room, lightmap)` pair.
#[derive(Component)]
pub(crate) struct HangingStrandMesh(usize);

#[derive(Default)]
pub(crate) struct StrandCache {
    spawned_enhanced: Option<bool>,
    loaded_once: bool,
    mtime: Option<SystemTime>,
    last_stat_secs: f32,
}

/// Spawns, live-reloads, and room-culls the area's grown hanging strands.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_strands(
    mut commands: Commands,
    scene: Option<Res<SceneContent>>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    display: Option<Res<Display>>,
    culling: Res<Culling>,
    view: Res<HangingView>,
    time: Res<Time<Real>>,
    roots: Query<Entity, With<SceneRoot>>,
    old: Query<Entity, With<HangingStrandMesh>>,
    mut spawned: Query<(&HangingStrandMesh, &mut Visibility)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<GrassMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut cache: Local<StrandCache>,
) {
    let Some(scene) = scene else {
        if cache.loaded_once {
            for e in &old {
                commands.entity(e).try_despawn();
            }
            *cache = StrandCache::default();
        }
        return;
    };

    let enhanced = lighting.is_some_and(|l| l.enhanced());
    let loaded = &scene.0;

    // Poll bake mtime every 0.5 s only when the area has a hanging rules file,
    // so running `kjk bake-hanging` updates strands live in Studio.
    let mut disk_changed = false;
    if enhanced && cache.loaded_once && loaded.area_data.hanging_file().is_some() {
        let now = time.elapsed_secs();
        if now - cache.last_stat_secs >= 0.5 {
            cache.last_stat_secs = now;
            if let Some(path) = bake_file_path(loaded)
                && let Ok(meta) = std::fs::metadata(&path)
                && let Ok(mtime) = meta.modified()
                && cache.mtime != Some(mtime)
            {
                disk_changed = true;
            }
        }
    }

    let rebuild =
        scene.is_changed() || cache.spawned_enhanced != Some(enhanced) || disk_changed;

    if rebuild {
        for e in &old {
            commands.entity(e).try_despawn();
        }
        cache.spawned_enhanced = Some(enhanced);
        cache.loaded_once = true;
        cache.last_stat_secs = time.elapsed_secs();
        cache.mtime = None;

        if enhanced
            && let Ok(root) = roots.single()
            && let Some((rules, bake, mtime)) = load_rules_and_bake(loaded)
        {
            cache.mtime = mtime;
            if !bake.strands.is_empty() {
                let grass_on = display.as_deref().is_none_or(|d| d.grass);
                let show_strands = grass_on && !matches!(*view, HangingView::Measure(_));
                let batches = spawn_strand_batches(
                    &mut commands,
                    root,
                    loaded,
                    &rules,
                    &bake,
                    &culling,
                    show_strands,
                    &mut meshes,
                    &mut materials,
                    &mut images,
                );
                bevy::log::info!(
                    "hanging strands: spawned {} strands ({} joints) in {batches} room/lightmap batches",
                    bake.strands.len(),
                    bake.joints.len()
                );
            }
        }
        return;
    }

    // Keep visibility in sync with room culling, Display::grass, and HangingView.
    let grass_on = display.as_deref().is_none_or(|d| d.grass);
    let show_strands = enhanced && grass_on && !matches!(*view, HangingView::Measure(_));
    for (batch, mut vis) in &mut spawned {
        let want = if show_strands && culling.shows(batch.0) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *vis != want {
            *vis = want;
        }
    }
}

fn bake_file_path(loaded: &LoadedScene) -> Option<PathBuf> {
    if let Some(p) = loaded.area_data.hanging_bake_file() {
        return Some(p.to_path_buf());
    }
    let (root, _) = loaded.area_data.hanging_file()?;
    let candidate = hanging::bake_file_in(root, loaded.area_data.area());
    candidate.is_file().then_some(candidate)
}

fn load_rules_and_bake(loaded: &LoadedScene) -> Option<(HangingRules, HangingBake, Option<SystemTime>)> {
    if let Some(path) = bake_file_path(loaded)
        && let Some((root, rules_file)) = loaded.area_data.hanging_file()
    {
        let mtime = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok());
        if let Ok(rules) = HangingRules::read(root, rules_file)
            && let Ok(bytes) = std::fs::read(&path)
            && let Ok(bake) = HangingBake::decode(&bytes)
        {
            return Some((rules, bake, mtime));
        }
    }
    loaded
        .hanging
        .as_deref()
        .map(|h| (h.rules.clone(), h.bake.clone(), None))
}

#[allow(clippy::too_many_arguments)]
fn spawn_strand_batches(
    commands: &mut Commands,
    root: Entity,
    loaded: &LoadedScene,
    rules: &HangingRules,
    bake: &HangingBake,
    culling: &Culling,
    show_strands: bool,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<GrassMaterial>,
    images: &mut Assets<Image>,
) -> usize {
    let mut by_batch: HashMap<(usize, u16), Vec<usize>> = HashMap::new();
    for (idx, s) in bake.strands.iter().enumerate() {
        by_batch
            .entry((usize::from(s.room), s.lightmap))
            .or_default()
            .push(idx);
    }

    let area_light = loaded.area_light();
    let (fog_color, fog_range, fogged) = match area_light.fog {
        Some(f) => (
            Vec4::new(f.color[0], f.color[1], f.color[2], 1.0),
            Vec4::new(f.near, f.far, 0.0, 0.0),
            true,
        ),
        None => (Vec4::ZERO, Vec4::ZERO, false),
    };
    let wind_power = loaded
        .grass
        .as_ref()
        .map_or(1.0, |g| g.wind)
        .max(0.25);

    let mut lm_cache: BTreeMap<String, Handle<Image>> = BTreeMap::new();
    let mut count = 0usize;

    for ((room_idx, lm_idx), strand_indices) in by_batch {
        let lm_name = (lm_idx != u16::MAX)
            .then(|| bake.lightmaps.get(usize::from(lm_idx)).map(String::as_str))
            .flatten();
        let lightmap = lm_name.and_then(|name| {
            let tex = loaded.textures.get(name)?;
            Some(
                lm_cache
                    .entry(name.to_string())
                    .or_insert_with(|| images.add(scene::material_image(tex)))
                    .clone(),
            )
        });
        let linear_lightmap = lm_name.is_some_and(|name| {
            loaded
                .textures
                .get(name)
                .is_some_and(|t| t.encoding == asset_odyssey::texture::Encoding::Rgba16Float)
        });
        let origin = loaded
            .rooms
            .get(room_idx)
            .and_then(|r| r.model)
            .and_then(|m| loaded.models.get(m))
            .map_or(Vec3::ZERO, |p| Vec3::from_array(p.offset));

        let mut flags = 0u32;
        if fogged {
            flags |= FOGGED;
        }
        if lightmap.is_some() {
            flags |= LIGHTMAPPED;
        }
        if loaded.baked {
            flags |= BAKED;
        }
        if linear_lightmap {
            flags |= LINEAR_LIGHTMAP;
        }

        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut normals: Vec<[f32; 3]> = Vec::new();
        let mut tangents: Vec<[f32; 4]> = Vec::new();
        let mut uv0: Vec<[f32; 2]> = Vec::new();
        let mut uv1: Vec<[f32; 2]> = Vec::new();
        let mut colors: Vec<[f32; 4]> = Vec::new();
        let mut infos: Vec<[f32; 4]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut bmin = Vec3::splat(f32::INFINITY);
        let mut bmax = Vec3::splat(f32::NEG_INFINITY);

        for s_idx in strand_indices {
            let s = &bake.strands[s_idx];
            let start = s.first_joint as usize;
            let len = usize::from(s.joint_count);
            if len < 2 || start + len > bake.joints.len() {
                continue;
            }
            let joints = &bake.joints[start..start + len];
            let color = rules
                .kinds
                .get(usize::from(s.kind))
                .map_or([0.19, 0.27, 0.13], |k| k.color);
            let seed_phase = (s.seed & 0xFFFF) as f32 / 65535.0;
            let base_v = positions.len() as u32;

            for k in 0..len {
                let p = Vec3::from_array(joints[k].position);
                let prev_p = if k > 0 {
                    Vec3::from_array(joints[k - 1].position)
                } else {
                    p
                };
                let next_p = if k + 1 < len {
                    Vec3::from_array(joints[k + 1].position)
                } else {
                    p
                };
                let dir = (next_p - prev_p).try_normalize().unwrap_or(-Vec3::Z);
                let rn = joints[k].normal;
                let info = [joints[k].touching, s.length_m, seed_phase, s.kind as f32];
                let col = [color[0], color[1], color[2], s.sky];

                bmin = bmin.min(p);
                bmax = bmax.max(p);

                // Left ribbon vertex (`u = 0.0`, negative signed radius).
                positions.push(joints[k].position);
                normals.push(dir.to_array());
                tangents.push([rn[0], rn[1], rn[2], -s.radius_m]);
                uv0.push([0.0, joints[k].along]);
                uv1.push(s.uv2);
                colors.push(col);
                infos.push(info);

                // Right ribbon vertex (`u = 1.0`, positive signed radius).
                positions.push(joints[k].position);
                normals.push(dir.to_array());
                tangents.push([rn[0], rn[1], rn[2], s.radius_m]);
                uv0.push([1.0, joints[k].along]);
                uv1.push(s.uv2);
                colors.push(col);
                infos.push(info);
            }

            for k in 0..(len as u32 - 1) {
                let b = base_v + k * 2;
                indices.push(b);
                indices.push(b + 1);
                indices.push(b + 2);
                indices.push(b + 1);
                indices.push(b + 3);
                indices.push(b + 2);
            }
        }

        if indices.is_empty() {
            continue;
        }

        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv0);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, uv1);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
        mesh.insert_attribute(STRAND_INFO, infos);
        mesh.insert_indices(Indices::U32(indices));

        let pad = Vec3::splat(0.35);
        let aabb = Aabb::from_min_max(bmin - pad, bmax + pad);

        let material = materials.add(GrassMaterial {
            params: GrassParams {
                ambient: Vec4::new(
                    area_light.ambient[0],
                    area_light.ambient[1],
                    area_light.ambient[2],
                    1.0,
                ),
                diffuse: Vec4::ONE,
                emissive: Vec4::ZERO,
                fog_color,
                fog_range,
                shape: Vec4::new(1.0, 52.0 * 52.0, 38.0 * 38.0, flags as f32),
                wind: Vec4::new(wind_power, 0.0, 0.0, 0.0),
                flash_at: Vec4::ZERO,
                flash_colour: Vec4::ZERO,
                origin: origin.extend(0.0),
            },
            art: None,
            lightmap,
            clock: CLOCK,
            probes: kjk_game::light_probes::AREA_PROBES,
            lights: kjk_game::lights::AREA_LIGHTS,
            motion: false,
            contact: true,
            shaped: None,
            strand: true,
            relief: None,
            leaf_maps: None,
        });

        let vis = if show_strands && culling.shows(room_idx) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };

        commands.spawn((
            HangingStrandMesh(room_idx),
            ChildOf(root),
            scene::RoomPart(room_idx),
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
            aabb,
            NoAutoAabb,
            Transform::IDENTITY,
            vis,
            bevy::light::NotShadowCaster,
        ));
        count += 1;
    }
    count
}
