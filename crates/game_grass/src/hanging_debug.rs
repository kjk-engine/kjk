//! Live debug views for the hanging plants' surface measure field (`Step 1`)
//! and placed holds (`Step 2`).
//!
//! Controlled by `HangingView` (switched live in kjk Studio via
//! `hanging view <measure|holds|off>`), with `KJK_HANGING_DEBUG` as a startup
//! fallback. Zero cost when `HangingView::Off`.
//!
//! - `HangingView::Measure(m)` caches the host overlay meshes and per-vertex
//!   IDW sample weights once per loaded area so switching between measures
//!   recolors the rock in milliseconds without reloading the area.
//! - `HangingView::Holds` draws a 3D colour-coded marker pin (flush foot disc +
//!   tapered needle along `up`) at every placed hold from
//!   `flora/<area>.hanging.bin`, and watches the bake file's modification time
//!   while active so running `kjk bake-hanging` refreshes the markers live.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

use asset_odyssey::model::MeshIr;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use game_render::material::OdysseyMaterial;
use kjk_game::hanging::{
    self, Field, HangingBake, HangingRules, HangingView, HostSource, M_CREASE, M_DROP, M_FLOOR,
    M_GIRTH, M_HEIGHT, M_LEDGE, M_LIP, M_ROOF, M_SHADE, M_SKY, M_TOP, M_TRUNK, M_UP, M_WALK,
    M_WATER,
};
use kjk_game::lights::{AreaLight, Lighting};
use kjk_game::scene::{self, SceneContent, SceneRoot};
use kjk_game::surface::Surface;

#[derive(Component)]
pub(crate) struct HangingDebugMesh;

#[derive(Component)]
pub(crate) struct HangingHoldsMesh;

struct CachedRoom {
    entity: Entity,
    mesh: Handle<Mesh>,
    /// Precomputed directional shade per vertex.
    shades: Vec<f32>,
    /// Up to 4 normalized IDW `(sample_index, weight)` pairs per vertex.
    weights: Vec<[(u32, f32); 4]>,
}

#[derive(Default)]
pub(crate) struct DebugCache {
    field: Option<Field>,
    rooms: Vec<CachedRoom>,
    hold_entities: Vec<Entity>,
    holds_loaded: bool,
    holds_mtime: Option<SystemTime>,
    last_stat_secs: f32,
    shown: Option<HangingView>,
}

/// Returns the initial `HangingView` resource (from `KJK_HANGING_DEBUG` if set,
/// else `HangingView::Off`).
pub(crate) fn initial_view() -> HangingView {
    std::env::var("KJK_HANGING_DEBUG")
        .ok()
        .and_then(|v| HangingView::parse(&v))
        .unwrap_or(HangingView::Off)
}

/// Keeps the measure overlay and hold marker pins in sync with `SceneContent`
/// and `HangingView`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_debug(
    mut commands: Commands,
    scene: Option<Res<SceneContent>>,
    view: Res<HangingView>,
    time: Res<Time<Real>>,
    roots: Query<Entity, With<SceneRoot>>,
    old_measure: Query<Entity, With<HangingDebugMesh>>,
    old_holds: Query<Entity, With<HangingHoldsMesh>>,
    mut vis: Query<&mut Visibility, DebugMeshes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut cache: Local<DebugCache>,
) {
    let Some(scene) = scene else {
        if !cache.rooms.is_empty() || !cache.hold_entities.is_empty() {
            for e in &old_measure {
                commands.entity(e).try_despawn();
            }
            for e in &old_holds {
                commands.entity(e).try_despawn();
            }
            *cache = DebugCache::default();
        }
        return;
    };

    if scene.is_changed() {
        for e in &old_measure {
            commands.entity(e).try_despawn();
        }
        for e in &old_holds {
            commands.entity(e).try_despawn();
        }
        *cache = DebugCache::default();
    }

    let wanted = *view;

    // While `Holds` is active, poll the bake file mtime every 0.5 s so an
    // external `kjk bake-hanging` updates the markers live without reloading.
    let mut holds_stale_on_disk = false;
    if wanted == HangingView::Holds && cache.holds_loaded {
        let now = time.elapsed_secs();
        if now - cache.last_stat_secs >= 0.5 {
            cache.last_stat_secs = now;
            if let Some(path) = bake_file_path(&scene.0)
                && let Ok(meta) = std::fs::metadata(&path)
                && let Ok(mtime) = meta.modified()
                && cache.holds_mtime != Some(mtime)
            {
                holds_stale_on_disk = true;
            }
        }
    }

    if cache.shown == Some(wanted) && !holds_stale_on_disk {
        return;
    }

    match wanted {
        HangingView::Off => {
            set_visible(&mut vis, cache.rooms.iter().map(|r| r.entity), false);
            set_visible(&mut vis, cache.hold_entities.iter().copied(), false);
            cache.shown = Some(HangingView::Off);
        }
        HangingView::Measure(measure) => {
            set_visible(&mut vis, cache.hold_entities.iter().copied(), false);
            if cache.field.is_none() {
                let Ok(root) = roots.single() else {
                    return;
                };
                let loaded = &scene.0;
                let Some(field_path) = loaded.area_data.hanging_field_file() else {
                    bevy::log::warn!(
                        "hanging debug: hanging view `{}` asked, but area {} has no flora/{}.hanging.field.bin",
                        wanted.label(),
                        loaded.area_data.area(),
                        loaded.area_data.area()
                    );
                    cache.shown = Some(wanted);
                    return;
                };
                let field = match std::fs::read(field_path)
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| Field::decode(&bytes))
                {
                    Ok(f) => f,
                    Err(why) => {
                        bevy::log::warn!("hanging debug: {}: {why}", field_path.display());
                        cache.shown = Some(wanted);
                        return;
                    }
                };
                let built = build_overlay(
                    &mut commands,
                    root,
                    loaded,
                    &field,
                    &mut meshes,
                    &mut materials,
                );
                bevy::log::info!(
                    "hanging debug: cached {} overlay rooms from {}",
                    built.len(),
                    field_path.display()
                );
                cache.field = Some(field);
                cache.rooms = built;
            }

            if let Some(field) = &cache.field {
                let mut total_verts = 0usize;
                for room in &cache.rooms {
                    total_verts += room.shades.len();
                    if let Some(mut mesh) = meshes.get_mut(&room.mesh) {
                        let mut colors = Vec::with_capacity(room.shades.len());
                        for (shade, taps) in room.shades.iter().zip(&room.weights) {
                            let mut raw = 0.0f32;
                            for &(idx, w) in taps {
                                if w > 0.0 {
                                    raw += field.samples[idx as usize].measures[measure] * w;
                                }
                            }
                            let t = normalize_measure(measure, raw);
                            let rgb = colormap(t).map(|c| c * shade * 0.85);
                            colors.push([rgb[0], rgb[1], rgb[2], 1.0]);
                        }
                        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
                    }
                }
                set_visible(&mut vis, cache.rooms.iter().map(|r| r.entity), true);
                bevy::log::info!(
                    "hanging debug: drew `{}` over {total_verts} host corners",
                    wanted.label()
                );
            }
            cache.shown = Some(wanted);
        }
        HangingView::Holds => {
            set_visible(&mut vis, cache.rooms.iter().map(|r| r.entity), false);
            if !cache.holds_loaded || holds_stale_on_disk {
                let Ok(root) = roots.single() else {
                    return;
                };
                for e in cache.hold_entities.drain(..) {
                    commands.entity(e).try_despawn();
                }
                let loaded = &scene.0;
                match load_rules_and_bake(loaded) {
                    Some((rules, bake, mtime)) => {
                        let built = build_hold_markers(
                            &mut commands,
                            root,
                            &rules,
                            &bake,
                            &mut meshes,
                            &mut materials,
                        );
                        bevy::log::info!(
                            "hanging debug: drew {} holds across {} rooms (max gap {:.2} mm)",
                            bake.holds.len(),
                            built.len(),
                            bake.max_gap_m * 1000.0
                        );
                        cache.hold_entities = built;
                        cache.holds_mtime = mtime;
                        cache.holds_loaded = true;
                    }
                    None => {
                        bevy::log::warn!(
                            "hanging debug: hanging view `holds` asked, but area {} has no valid flora/{}.hanging.bin",
                            loaded.area_data.area(),
                            loaded.area_data.area()
                        );
                        cache.holds_loaded = true;
                        cache.holds_mtime = None;
                    }
                }
                cache.last_stat_secs = time.elapsed_secs();
            }
            set_visible(&mut vis, cache.hold_entities.iter().copied(), true);
            cache.shown = Some(HangingView::Holds);
        }
    }
}

/// The debug view's two kinds of mesh: the measures and the holds.
type DebugMeshes = Or<(With<HangingDebugMesh>, With<HangingHoldsMesh>)>;

fn set_visible(
    vis: &mut Query<&mut Visibility, DebugMeshes>,
    entities: impl IntoIterator<Item = Entity>,
    show: bool,
) {
    let state = if show {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for e in entities {
        if let Ok(mut v) = vis.get_mut(e) {
            *v = state;
        }
    }
}

fn bake_file_path(loaded: &kjk_game::viewer::LoadedScene) -> Option<PathBuf> {
    if let Some(p) = loaded.area_data.hanging_bake_file() {
        return Some(p.to_path_buf());
    }
    let (root, _) = loaded.area_data.hanging_file()?;
    let candidate = hanging::bake_file_in(root, loaded.area_data.area());
    candidate.is_file().then_some(candidate)
}

fn load_rules_and_bake(
    loaded: &kjk_game::viewer::LoadedScene,
) -> Option<(HangingRules, HangingBake, Option<SystemTime>)> {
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

fn debug_material(materials: &mut Assets<OdysseyMaterial>) -> Handle<OdysseyMaterial> {
    materials.add(
        OdysseyMaterial::new(
            Vec4::ONE,
            None,
            None,
            None,
            Surface::Opaque,
            &Lighting {
                self_illum: [1.0; 3],
                ambient: [0.0; 3],
                diffuse: [0.0; 3],
                alpha: 1.0,
                is_static: false,
                is_room: false,
                room_flat: false,
                fogged: false,
            },
            &AreaLight::ambient([1.0; 3]),
        )
        .culled(true),
    )
}

/// Builds one merged 3D marker mesh per room: a flush 6-sided foot collar on
/// the rock surface plus a 6-sided tapered needle along each hold's `up` axis,
/// coloured by `HangingKind::map`.
fn build_hold_markers(
    commands: &mut Commands,
    root: Entity,
    rules: &HangingRules,
    bake: &HangingBake,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<OdysseyMaterial>,
) -> Vec<Entity> {
    const SIDES: usize = 6;
    const FOOT_R: f32 = 0.045;
    const PIN_R: f32 = 0.022;
    const PIN_LEN: f32 = 0.24;

    let material = debug_material(materials);
    let light_dir = Vec3::new(0.4, -0.3, 0.86).normalize();

    let mut by_room: HashMap<usize, Vec<usize>> = HashMap::new();
    for (idx, h) in bake.holds.iter().enumerate() {
        by_room.entry(usize::from(h.room)).or_default().push(idx);
    }

    let mut entities = Vec::with_capacity(by_room.len());
    for (room_idx, hold_indices) in by_room {
        let mut positions: Vec<[f32; 3]> = Vec::with_capacity(hold_indices.len() * 18);
        let mut normals: Vec<[f32; 3]> = Vec::with_capacity(hold_indices.len() * 18);
        let mut colors: Vec<[f32; 4]> = Vec::with_capacity(hold_indices.len() * 18);
        let mut indices: Vec<u32> = Vec::with_capacity(hold_indices.len() * 36);

        for idx in hold_indices {
            let h = &bake.holds[idx];
            let p = Vec3::from_array(h.position);
            let n = Vec3::from_array(h.normal)
                .try_normalize()
                .unwrap_or(Vec3::Z);
            let up = Vec3::from_array(h.up).try_normalize().unwrap_or(n);
            let color = rules
                .kinds
                .get(usize::from(h.kind))
                .map_or([1.0, 1.0, 1.0], |k| k.map);

            // Flush foot collar: 5 mm off the shaped rock triangle along `n`.
            let foot_center = p + n * 0.005;
            let (nt1, nt2) = ortho_basis(n);
            let foot_shade = 0.45 + 0.55 * (0.5 + 0.5 * n.dot(light_dir));
            let foot_rgba = [
                color[0] * foot_shade * 0.75,
                color[1] * foot_shade * 0.75,
                color[2] * foot_shade * 0.75,
                1.0,
            ];
            let c_idx = positions.len() as u32;
            positions.push(foot_center.to_array());
            normals.push(n.to_array());
            colors.push(foot_rgba);
            for s in 0..SIDES {
                let a = s as f32 * std::f32::consts::TAU / SIDES as f32;
                let ring = foot_center + (nt1 * a.cos() + nt2 * a.sin()) * FOOT_R;
                positions.push(ring.to_array());
                normals.push(n.to_array());
                colors.push(foot_rgba);
            }
            for s in 0..SIDES as u32 {
                let next = (s + 1) % SIDES as u32;
                indices.push(c_idx);
                indices.push(c_idx + 1 + s);
                indices.push(c_idx + 1 + next);
            }

            // Tapered needle pointing along `up` (with a tiny outward nudge
            // when `up` lies almost tangent to the wall so vertical strands
            // never clip behind a convex rock bulge).
            let tangent_nudge = 0.035 * (1.0 - up.dot(n).clamp(0.0, 1.0));
            let tip = foot_center + up * PIN_LEN + n * tangent_nudge;
            let axis = (tip - foot_center).try_normalize().unwrap_or(n);
            let (pt1, pt2) = ortho_basis(axis);
            let pin_base = foot_center + n * 0.004;

            let base_start = positions.len() as u32;
            for s in 0..SIDES {
                let a = s as f32 * std::f32::consts::TAU / SIDES as f32;
                let dir = pt1 * a.cos() + pt2 * a.sin();
                let side_n = (dir + axis * 0.15).normalize();
                let shade = 0.42 + 0.58 * (0.5 + 0.5 * side_n.dot(light_dir));
                positions.push((pin_base + dir * PIN_R).to_array());
                normals.push(side_n.to_array());
                colors.push([color[0] * shade, color[1] * shade, color[2] * shade, 1.0]);
            }
            let tip_idx = positions.len() as u32;
            let tip_shade = 0.55 + 0.45 * (0.5 + 0.5 * axis.dot(light_dir));
            positions.push(tip.to_array());
            normals.push(axis.to_array());
            colors.push([
                color[0] * tip_shade,
                color[1] * tip_shade,
                color[2] * tip_shade,
                1.0,
            ]);
            for s in 0..SIDES as u32 {
                let next = (s + 1) % SIDES as u32;
                indices.push(base_start + s);
                indices.push(base_start + next);
                indices.push(tip_idx);
            }
        }

        if indices.is_empty() {
            continue;
        }
        let n = positions.len();
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; n]);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
        mesh.insert_indices(Indices::U32(indices));
        let mesh_h = meshes.add(mesh);
        let entity = commands
            .spawn((
                HangingHoldsMesh,
                ChildOf(root),
                scene::RoomPart(room_idx),
                Mesh3d(mesh_h),
                MeshMaterial3d(material.clone()),
                Transform::IDENTITY,
                bevy::light::NotShadowCaster,
            ))
            .id();
        entities.push(entity);
    }
    entities
}

fn ortho_basis(n: Vec3) -> (Vec3, Vec3) {
    let ref_v = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let t1 = ref_v.cross(n).normalize();
    let t2 = n.cross(t1).normalize();
    (t1, t2)
}

fn build_overlay(
    commands: &mut Commands,
    root: Entity,
    loaded: &kjk_game::viewer::LoadedScene,
    field: &Field,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<OdysseyMaterial>,
) -> Vec<CachedRoom> {
    let rules = loaded.area_data.hanging_rules();
    let wall_shapes = loaded.walls.as_deref().and_then(|w| w.shapes.as_deref());

    const CELL: f32 = 0.5;
    let mut grid: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, s) in field.samples.iter().enumerate() {
        let key = [
            (s.position[0] / CELL).floor() as i32,
            (s.position[1] / CELL).floor() as i32,
            (s.position[2] / CELL).floor() as i32,
        ];
        grid.entry(key).or_default().push(i as u32);
    }

    let top4 = |p: Vec3, host: u16| -> [(u32, f32); 4] {
        let cx = (p.x / CELL).floor() as i32;
        let cy = (p.y / CELL).floor() as i32;
        let cz = (p.z / CELL).floor() as i32;
        let mut best: [(u32, f32); 4] = [(0, f32::INFINITY); 4];
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(list) = grid.get(&[cx + dx, cy + dy, cz + dz]) else {
                        continue;
                    };
                    for &idx in list {
                        let s = &field.samples[idx as usize];
                        if s.host != host {
                            continue;
                        }
                        let d2 = p.distance_squared(Vec3::from_array(s.position));
                        if d2 < best[3].1 {
                            best[3] = (idx, d2);
                            let mut k = 3;
                            while k > 0 && best[k].1 < best[k - 1].1 {
                                best.swap(k, k - 1);
                                k -= 1;
                            }
                        }
                    }
                }
            }
        }
        let mut out = [(0u32, 0.0f32); 4];
        let mut w_sum = 0.0f32;
        for (slot, &(idx, d2)) in out.iter_mut().zip(&best) {
            if d2.is_finite() {
                let w = 1.0 / (d2 + 0.008);
                *slot = (idx, w);
                w_sum += w;
            }
        }
        if w_sum > 0.0 {
            for slot in &mut out {
                slot.1 /= w_sum;
            }
        }
        out
    };

    let material = debug_material(materials);
    let light_dir = Vec3::new(0.4, -0.3, 0.86).normalize();
    let mut out = Vec::new();

    for (room_idx, room) in loaded.rooms.iter().enumerate() {
        let Some(model_idx) = room.model else {
            continue;
        };
        let placed = &loaded.models[model_idx];
        let rest = scene::node_rest_transforms(&placed.ir.nodes);
        let frame = scene::placement(placed);
        let replaced = kjk_game::replacement::draw_meshes(&loaded.area_data, &placed.ir, true);
        let parts: &[MeshIr] = replaced.as_deref().unwrap_or(&placed.ir.meshes);

        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut normals: Vec<[f32; 3]> = Vec::new();
        let mut shades: Vec<f32> = Vec::new();
        let mut weights: Vec<[(u32, f32); 4]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();

        for part in parts {
            if part.skinned || part.positions.is_empty() || part.indices.len() < 3 {
                continue;
            }
            let node_name = placed
                .ir
                .nodes
                .get(part.node)
                .map_or("", |n| n.name.as_str());
            let to_game = frame * rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY);

            let wall_host = rules.as_ref().and_then(|r| {
                r.hosts
                    .iter()
                    .position(|h| h.from == HostSource::WallBake)
                    .map(|i| i as u16)
            });

            if let Some(host_idx) = wall_host
                && let Some(ws) = wall_shapes
                && ws.baked()
                && ws.shapes(part, node_name)
                && let Some((_, entry)) = ws.entry_of(part, to_game)
            {
                let base = positions.len() as u32;
                for (i, pos) in entry.positions.iter().enumerate() {
                    let p = to_game.transform_point3(Vec3::from_array(*pos));
                    let n = entry
                        .normals
                        .get(i)
                        .map(|n| to_game.transform_vector3(Vec3::from_array(*n)))
                        .and_then(Vec3::try_normalize)
                        .unwrap_or(Vec3::Z);
                    positions.push((p + n * 0.015).to_array());
                    normals.push(n.to_array());
                    shades.push(0.45 + 0.55 * (0.5 + 0.5 * n.dot(light_dir)));
                    weights.push(top4(p, host_idx));
                }
                indices.extend(entry.indices.iter().map(|&idx| base + idx));
                continue;
            }

            if part.dangly.is_some() || part.alpha < 0.99 {
                continue;
            }
            let mesh_host = rules.as_ref().and_then(|r| {
                r.hosts
                    .iter()
                    .enumerate()
                    .find(|(_, h)| {
                        h.from == HostSource::Mesh
                            && h.matches_mesh(part.texture.as_deref(), node_name)
                    })
                    .map(|(i, _)| i as u16)
            });
            if let Some(host_idx) = mesh_host {
                let base = positions.len() as u32;
                for (i, pos) in part.positions.iter().enumerate() {
                    let p = to_game.transform_point3(Vec3::from_array(*pos));
                    let n = part
                        .normals
                        .get(i)
                        .map(|n| to_game.transform_vector3(Vec3::from_array(*n)))
                        .and_then(Vec3::try_normalize)
                        .unwrap_or(Vec3::Z);
                    positions.push((p + n * 0.015).to_array());
                    normals.push(n.to_array());
                    shades.push(0.45 + 0.55 * (0.5 + 0.5 * n.dot(light_dir)));
                    weights.push(top4(p, host_idx));
                }
                indices.extend(part.indices.iter().map(|&idx| base + idx));
            }
        }

        if indices.is_empty() {
            continue;
        }
        let n = positions.len();
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; n]);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.2, 0.2, 0.2, 1.0]; n]);
        mesh.insert_indices(Indices::U32(indices));
        let mesh_h = meshes.add(mesh);
        let entity = commands
            .spawn((
                HangingDebugMesh,
                ChildOf(root),
                scene::RoomPart(room_idx),
                Mesh3d(mesh_h.clone()),
                MeshMaterial3d(material.clone()),
                Transform::IDENTITY,
                bevy::light::NotShadowCaster,
            ))
            .id();
        out.push(CachedRoom {
            entity,
            mesh: mesh_h,
            shades,
            weights,
        });
    }
    out
}

fn normalize_measure(measure: usize, val: f32) -> f32 {
    let t = match measure {
        M_UP => (val + 1.0) * 0.5,
        M_FLOOR => val / 8.0,
        M_DROP => val / 6.0,
        M_LIP => val,
        M_TOP => 1.0 - (val / 6.0).clamp(0.0, 1.0),
        M_ROOF => val,
        M_CREASE => val / 0.10,
        M_LEDGE => val / 1.0,
        M_SKY => val,
        M_SHADE => val,
        M_WATER => 1.0 - (val / 10.0).clamp(0.0, 1.0),
        M_WALK => 1.0 - (val / 8.0).clamp(0.0, 1.0),
        M_TRUNK => val,
        M_HEIGHT => val / 12.0,
        M_GIRTH => val / 1.5,
        _ => val,
    };
    t.clamp(0.0, 1.0)
}

/// High-contrast linear-space ramp: cool slate blue-grey (0) -> cyan (0.25) ->
/// emerald green (0.50) -> yellow (0.75) -> bright red (1.0).
fn colormap(t: f32) -> [f32; 3] {
    let stops: [(f32, [f32; 3]); 5] = [
        (0.00, [0.16, 0.20, 0.28]),
        (0.25, [0.06, 0.48, 0.78]),
        (0.50, [0.10, 0.72, 0.22]),
        (0.75, [0.98, 0.84, 0.06]),
        (1.00, [1.00, 0.10, 0.04]),
    ];
    for w in stops.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if t <= t1 {
            let f = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
            return [
                c0[0] + (c1[0] - c0[0]) * f,
                c0[1] + (c1[1] - c0[1]) * f,
                c0[2] + (c1[2] - c0[2]) * f,
            ];
        }
    }
    stops[4].1
}
