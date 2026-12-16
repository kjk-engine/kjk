//! Opt-in 3D debug overlay showing the simulation's exact saber blade segments,
//! sweep arcs, target hitboxes, and per-hit registration markers.
//!
//! Enabled only when `KJK_BLADE_DEBUG` is set in the environment (zero cost in
//! normal play and tests). When `KJK_BLADE_DEBUG_LOG` is also set to a file
//! path, every registered hit event is appended as a JSON line so offline video
//! tools can verify hit counts and burn frame-accurate labels.

use std::collections::{BTreeMap, VecDeque};
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::PathBuf;

use asset_ja::UNIT;
use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use rules::sabers::sweep::{KATA_BUDGET, SEVERAL_BUDGET, STEP};
use sim::combat::Outcome;
use sim::{Instances, SimId, Snapshot};

use crate::material::OdysseyMaterial;
use kjk_game::blade_fx::blade_segments;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::lights::{AreaLight, Lighting};
use kjk_game::scene::{SceneEntity, game_to_bevy};
use kjk_game::sim_host::{PresentedSnapshot, SceneSwap};
use kjk_game::surface::Surface;

/// How long a sim blade sweep trail stays visible in the debug ribbon (ms).
const TRAIL_KEEP_MS: u64 = 160;
/// How long each 3D hit burst stays visible (ms).
const HIT_MARK_MS: u64 = 650;
/// How long a target's hitbox flashes bright red after registering a hit (ms).
const BOX_FLASH_MS: u64 = 220;

#[derive(Clone, Copy)]
struct BladeSlice {
    ms: u64,
    slot: usize,
    muzzle: Vec3,
    tip: Vec3,
}

#[derive(Clone, Copy)]
struct HitBurst {
    at_ms: u64,
    pos_bevy: Vec3,
    critical: bool,
    hit_index: u32,
}

#[derive(Default)]
struct DebugBatch {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

#[derive(Clone, Copy)]
struct ViewBasis {
    pos: Vec3,
    right: Vec3,
    up: Vec3,
}

impl DebugBatch {
    fn clear(&mut self) {
        self.positions.clear();
        self.normals.clear();
        self.uvs.clear();
        self.colors.clear();
        self.indices.clear();
    }

    /// Camera-facing thick line segment from `a` to `b` in Bevy world space.
    fn push_segment(
        &mut self,
        view: ViewBasis,
        a: Vec3,
        b: Vec3,
        half_w: f32,
        col_a: [f32; 4],
        col_b: [f32; 4],
    ) {
        let dir = b - a;
        if dir.length_squared() < 1.0e-8 {
            return;
        }
        let mid = (a + b) * 0.5;
        let view_dir = (view.pos - mid).normalize_or_zero();
        let side = dir.cross(view_dir).try_normalize().unwrap_or(view.right) * half_w;
        let base = self.positions.len() as u32;
        self.positions.extend([
            (a - side).to_array(),
            (a + side).to_array(),
            (b + side).to_array(),
            (b - side).to_array(),
        ]);
        self.normals.extend([view_dir.to_array(); 4]);
        self.uvs
            .extend([[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]);
        self.colors.extend([col_a, col_a, col_b, col_b]);
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Double-sided quad for sweep ribbons.
    fn push_quad(
        &mut self,
        p0: Vec3,
        p1: Vec3,
        p2: Vec3,
        p3: Vec3,
        col0: [f32; 4],
        col1: [f32; 4],
    ) {
        let normal = (p1 - p0).cross(p3 - p0).normalize_or_zero().to_array();
        let base = self.positions.len() as u32;
        self.positions
            .extend([p0.to_array(), p1.to_array(), p2.to_array(), p3.to_array()]);
        self.normals.extend([normal; 4]);
        self.uvs
            .extend([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        self.colors.extend([col0, col0, col1, col1]);
        self.indices.extend([
            base,
            base + 1,
            base + 2,
            base,
            base + 2,
            base + 3,
            base,
            base + 2,
            base + 1,
            base,
            base + 3,
            base + 2,
        ]);
    }

    /// Billboard square marker centered at `center`.
    fn push_diamond(&mut self, view: ViewBasis, center: Vec3, radius: f32, col: [f32; 4]) {
        let view_dir = (view.pos - center).normalize_or_zero();
        let r = view.right * radius;
        let u = view.up * radius;
        let base = self.positions.len() as u32;
        self.positions.extend([
            (center - r).to_array(),
            (center + u).to_array(),
            (center + r).to_array(),
            (center - u).to_array(),
        ]);
        self.normals.extend([view_dir.to_array(); 4]);
        self.uvs
            .extend([[0.0, 0.5], [0.5, 1.0], [1.0, 0.5], [0.5, 0.0]]);
        self.colors.extend([col; 4]);
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Billboard ring made of `SEGMENTS` thick chords around `center`.
    fn push_ring(
        &mut self,
        view: ViewBasis,
        center: Vec3,
        radius: f32,
        half_w: f32,
        col: [f32; 4],
    ) {
        const SEGMENTS: usize = 16;
        for i in 0..SEGMENTS {
            let a0 = (i as f32 / SEGMENTS as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / SEGMENTS as f32) * std::f32::consts::TAU;
            let p0 = center + (view.right * a0.cos() + view.up * a0.sin()) * radius;
            let p1 = center + (view.right * a1.cos() + view.up * a1.sin()) * radius;
            self.push_segment(view, p0, p1, half_w, col, col);
        }
    }

    /// Wireframe AABB in Bevy space given game-metre `(min, max)`.
    fn push_box(
        &mut self,
        view: ViewBasis,
        to_bevy: Quat,
        min_m: [f32; 3],
        max_m: [f32; 3],
        half_w: f32,
        col: [f32; 4],
    ) {
        let corner = |ix: usize, iy: usize, iz: usize| {
            let x = if ix == 0 { min_m[0] } else { max_m[0] };
            let y = if iy == 0 { min_m[1] } else { max_m[1] };
            let z = if iz == 0 { min_m[2] } else { max_m[2] };
            to_bevy * Vec3::new(x, y, z)
        };
        let c = [
            corner(0, 0, 0),
            corner(1, 0, 0),
            corner(1, 1, 0),
            corner(0, 1, 0),
            corner(0, 0, 1),
            corner(1, 0, 1),
            corner(1, 1, 1),
            corner(0, 1, 1),
        ];
        const EDGES: [(usize, usize); 12] = [
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 0),
            (4, 5),
            (5, 6),
            (6, 7),
            (7, 4),
            (0, 4),
            (1, 5),
            (2, 6),
            (3, 7),
        ];
        for (i, j) in EDGES {
            self.push_segment(view, c[i], c[j], half_w, col, col);
        }
    }
}

#[derive(Component)]
struct BladeDebugMesh;

#[derive(Resource)]
struct BladeDebug {
    generation: u64,
    last_snapshot_ms: u64,
    seen_events: BTreeMap<SimId, u16>,
    /// Recent blade positions per `(entity, slot)` in Bevy world space.
    trails: BTreeMap<(SimId, usize), VecDeque<BladeSlice>>,
    /// Active 3D hit bursts.
    bursts: Vec<HitBurst>,
    /// Last hit timestamp per victim (for hitbox flash).
    victim_flash: BTreeMap<SimId, u64>,
    hit_count: u32,
    log_path: Option<PathBuf>,
    batch: DebugBatch,
    mesh_entity: Option<Entity>,
    mesh_handle: Option<Handle<Mesh>>,
    mesh_visible: bool,
}

impl BladeDebug {
    fn new(log_path: Option<PathBuf>) -> Self {
        if let Some(path) = &log_path {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(path, "");
        }
        Self {
            generation: u64::MAX,
            last_snapshot_ms: 0,
            seen_events: BTreeMap::new(),
            trails: BTreeMap::new(),
            bursts: Vec::new(),
            victim_flash: BTreeMap::new(),
            hit_count: 0,
            log_path,
            batch: DebugBatch::default(),
            mesh_entity: None,
            mesh_handle: None,
            mesh_visible: false,
        }
    }

    fn reset(&mut self, generation: u64) {
        self.generation = generation;
        self.last_snapshot_ms = 0;
        self.seen_events.clear();
        self.trails.clear();
        self.bursts.clear();
        self.victim_flash.clear();
        self.hit_count = 0;
        self.mesh_entity = None;
        self.mesh_handle = None;
        self.mesh_visible = false;
    }

    fn ingest(&mut self, snapshot: &Snapshot, level: &sim::Level, to_bevy: Quat) {
        if snapshot.time_ms <= self.last_snapshot_ms && self.last_snapshot_ms > 0 {
            return;
        }
        self.last_snapshot_ms = snapshot.time_ms;
        let objects = Instances::in_snapshot(level, snapshot);

        // Record exact sim blade segments for every fighter this tick.
        for entity in &snapshot.entities {
            if snapshot.away(entity) {
                continue;
            }
            for (slot, muzzle, tip) in blade_segments(entity, (&objects, snapshot.time_ms), level) {
                let slice = BladeSlice {
                    ms: snapshot.time_ms,
                    slot,
                    muzzle: to_bevy * muzzle * UNIT,
                    tip: to_bevy * tip * UNIT,
                };
                let queue = self.trails.entry((entity.id, slot)).or_default();
                if queue.back().is_none_or(|b| b.ms != slice.ms) {
                    queue.push_back(slice);
                }
            }
        }

        // Detect every new hit event across all entities.
        for entity in &snapshot.entities {
            let Some(fighter) = entity.fighter else {
                continue;
            };
            let Some(last) = self.seen_events.insert(entity.id, fighter.next_event) else {
                continue;
            };
            let fresh = fighter.next_event.wrapping_sub(last);
            if fresh == 0 || fresh > u16::MAX / 2 {
                continue;
            }
            let new_hits: Vec<_> = fighter
                .newest()
                .take(usize::from(fresh))
                .filter(|event| {
                    event.damage > 0
                        && matches!(
                            event.result,
                            Outcome::Hit | Outcome::Critical | Outcome::Automatic
                        )
                })
                .copied()
                .collect();
            for event in new_hits.into_iter().rev() {
                self.hit_count += 1;
                let attacker = event.by.and_then(|id| kjk_game::cast::entity(snapshot, id));
                let contact = attacker.and_then(|att| {
                    att.fighter?
                        .swing
                        .contacts
                        .iter()
                        .flatten()
                        .find(|c| c.victim == entity.id)
                        .copied()
                });
                let point_ja = contact.map(|c| c.point).unwrap_or_else(|| {
                    entity.player.map_or(
                        [
                            entity.position[0] / UNIT,
                            entity.position[1] / UNIT,
                            entity.position[2] / UNIT + 24.0,
                        ],
                        |ps| sim::combat::mind::chest(&ps),
                    )
                });
                let pos_bevy = to_bevy * Vec3::from_array(point_ja) * UNIT;
                let critical = event.result == Outcome::Critical;
                self.bursts.push(HitBurst {
                    at_ms: snapshot.time_ms,
                    pos_bevy,
                    critical,
                    hit_index: self.hit_count,
                });
                self.victim_flash.insert(entity.id, snapshot.time_ms);

                if let Some(path) = &self.log_path
                    && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path)
                {
                    let mv = attacker
                        .and_then(|att| att.fighter.map(|f| f.swing.saber_move.name()))
                        .unwrap_or("NONE");
                    let (delivered, budget) = attacker
                        .and_then(|att| {
                            let sw = att.fighter?.swing;
                            let del = contact.map_or(0, |c| c.delivered);
                            let budget = if sw.saber_move.kata() {
                                KATA_BUDGET as u16
                            } else if sw.saber_move.several_swings() {
                                SEVERAL_BUDGET as u16
                            } else {
                                1000
                            };
                            Some((del, budget))
                        })
                        .unwrap_or((0, 1000));
                    let sheet = kjk_game::cast::sheet(entity, &objects);
                    let line = serde_json::json!({
                        "hit": self.hit_count,
                        "ms": snapshot.time_ms,
                        "tick": event.tick,
                        "attacker": event.by.map(|id| id.0),
                        "victim": entity.id.0,
                        "move": mv,
                        "damage_hp": f64::from(event.damage) / 100.0,
                        "hp": f64::from(fighter.hp) / 100.0,
                        "max_hp": sheet.max_hp,
                        "critical": critical,
                        "delivered": delivered,
                        "budget": budget,
                        "point_ja": point_ja,
                    });
                    let _ = writeln!(file, "{line}");
                }
            }
        }
    }
}

pub struct BladeDebugPlugin;

impl Plugin for BladeDebugPlugin {
    fn build(&self, app: &mut App) {
        if std::env::var_os("KJK_BLADE_DEBUG").is_none() {
            return;
        }
        let log_path = std::env::var_os("KJK_BLADE_DEBUG_LOG")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        app.insert_resource(BladeDebug::new(log_path)).add_systems(
            PostUpdate,
            draw_blade_debug
                .run_if(resource_exists::<PresentedSnapshot>)
                .run_if(resource_exists::<SceneSwap>)
                .after(bevy::transform::TransformSystems::Propagate),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_blade_debug(
    mut commands: Commands,
    presented: Res<PresentedSnapshot>,
    swap: Res<SceneSwap>,
    mut debug: ResMut<BladeDebug>,
    cameras: Query<&GlobalTransform, SceneCamera>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut vis: Query<&mut Visibility, With<BladeDebugMesh>>,
) {
    let generation = u64::from(swap.generation);
    if debug.generation != generation {
        debug.reset(generation);
    }
    let to_bevy = game_to_bevy();
    let level = &swap.level;
    for snap in &presented.1 {
        debug.ingest(snap, level, to_bevy);
    }
    let current = presented.0.current();
    debug.ingest(current, level, to_bevy);

    let now_ms = current.time_ms;
    for queue in debug.trails.values_mut() {
        while queue
            .front()
            .is_some_and(|s| now_ms.saturating_sub(s.ms) > TRAIL_KEEP_MS)
        {
            queue.pop_front();
        }
    }
    debug
        .bursts
        .retain(|b| now_ms.saturating_sub(b.at_ms) <= HIT_MARK_MS);
    debug
        .victim_flash
        .retain(|_, &mut t| now_ms.saturating_sub(t) <= BOX_FLASH_MS);

    let Ok(cam_gt) = cameras.single() else {
        return;
    };
    let view = ViewBasis {
        pos: cam_gt.translation(),
        right: cam_gt.right().as_vec3(),
        up: cam_gt.up().as_vec3(),
    };

    let objects = Instances::in_snapshot(level, current);
    let mut batch = std::mem::take(&mut debug.batch);
    batch.clear();

    // 1. Fading sweep ribbons from the sim's exact per-tick blade positions.
    for queue in debug.trails.values() {
        for pair in queue.iter().collect::<Vec<_>>().windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let age_a = now_ms.saturating_sub(a.ms) as f32 / TRAIL_KEEP_MS as f32;
            let age_b = now_ms.saturating_sub(b.ms) as f32 / TRAIL_KEEP_MS as f32;
            let alpha_a = (1.0 - age_a).clamp(0.0, 1.0) * 0.14;
            let alpha_b = (1.0 - age_b).clamp(0.0, 1.0) * 0.14;
            let (col_a, col_b) = if a.slot == 0 {
                ([0.05, 0.55, 0.72, alpha_a], [0.05, 0.55, 0.72, alpha_b])
            } else {
                ([0.72, 0.12, 0.72, alpha_a], [0.72, 0.12, 0.72, alpha_b])
            };
            batch.push_quad(a.muzzle, a.tip, b.tip, b.muzzle, col_a, col_b);
        }
    }

    // 2. Current-tick exact sim blades + sweep sample points every `STEP` units.
    for entity in &current.entities {
        if current.away(entity) {
            continue;
        }
        for (slot, muzzle_ja, tip_ja) in blade_segments(entity, (&objects, now_ms), level) {
            let muzzle = to_bevy * muzzle_ja * UNIT;
            let tip = to_bevy * tip_ja * UNIT;
            let base_col = if slot == 0 {
                [0.20, 1.55, 1.75, 0.98]
            } else {
                [1.65, 0.35, 1.65, 0.98]
            };
            let tip_col = [1.80, 1.80, 1.80, 0.98];
            batch.push_segment(view, muzzle, tip, 0.016, base_col, tip_col);

            // Trace sample points every `STEP` units along the blade.
            let dir_ja = tip_ja - muzzle_ja;
            let len_ja = dir_ja.length();
            if len_ja > 0.0 {
                let unit_dir = dir_ja / len_ja;
                let mut up = STEP;
                while up <= len_ja {
                    let pt = to_bevy * (muzzle_ja + unit_dir * up) * UNIT;
                    batch.push_diamond(view, pt, 0.022, [1.50, 1.60, 0.25, 0.95]);
                    up += STEP;
                }
            }
        }
    }

    // 3. Target sim AABB hitboxes (amber at rest, bright red flash on every hit).
    for entity in &current.entities {
        if current.away(entity) {
            continue;
        }
        let (Some(fighter), Some(ps)) = (entity.fighter, entity.player) else {
            continue;
        };
        if !fighter.alive() || current.in_party(entity) {
            continue;
        }
        let body = sim::body(entity.id, &ps, sim::bulk_of(objects.of_entity(entity)));
        let flash = debug.victim_flash.get(&entity.id).map_or(0.0, |&t| {
            1.0 - (now_ms.saturating_sub(t) as f32 / BOX_FLASH_MS as f32).clamp(0.0, 1.0)
        });
        let col = if flash > 0.0 {
            [1.80, 0.20 + 0.60 * (1.0 - flash), 0.10, 0.95]
        } else {
            [1.15, 0.90, 0.20, 0.55]
        };
        let half_w = 0.009 + 0.012 * flash;
        batch.push_box(view, to_bevy, body.min, body.max, half_w, col);
    }

    // 4. 3D hit registration bursts (expanding ring + crosshair + core diamond).
    for burst in &debug.bursts {
        let frac = (now_ms.saturating_sub(burst.at_ms) as f32 / HIT_MARK_MS as f32).clamp(0.0, 1.0);
        let alpha = (1.0 - frac).powf(0.7);
        let radius = 0.08 + 0.34 * frac.powf(0.45);
        let col = if burst.critical {
            [1.90, 1.50, 0.15, alpha]
        } else if burst.hit_index.is_multiple_of(2) {
            [1.85, 0.35, 0.15, alpha]
        } else {
            [0.35, 1.85, 0.45, alpha]
        };
        batch.push_ring(
            view,
            burst.pos_bevy,
            radius,
            0.015 * (1.0 - 0.5 * frac),
            col,
        );
        let cross = 0.16 * (1.0 - 0.35 * frac);
        batch.push_segment(
            view,
            burst.pos_bevy - view.right * cross,
            burst.pos_bevy + view.right * cross,
            0.014,
            col,
            col,
        );
        batch.push_segment(
            view,
            burst.pos_bevy - view.up * cross,
            burst.pos_bevy + view.up * cross,
            0.014,
            col,
            col,
        );
        batch.push_diamond(
            view,
            burst.pos_bevy,
            0.045 * (1.0 - 0.5 * frac),
            [1.95, 1.95, 1.95, alpha],
        );
    }

    debug.batch = batch;

    if debug.batch.indices.is_empty() {
        if debug.mesh_visible
            && let Some(e) = debug.mesh_entity
            && let Ok(mut v) = vis.get_mut(e)
        {
            *v = Visibility::Hidden;
            debug.mesh_visible = false;
        }
        return;
    }

    let handle = match &debug.mesh_handle {
        Some(h) => h.clone(),
        None => {
            let mut mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            );
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, debug.batch.positions.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, debug.batch.normals.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, debug.batch.uvs.clone());
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, debug.batch.colors.clone());
            mesh.insert_indices(Indices::U32(debug.batch.indices.clone()));
            let mesh_h = meshes.add(mesh);
            let mat = OdysseyMaterial::new(
                Vec4::ONE,
                None,
                None,
                None,
                Surface::Lighten,
                &Lighting {
                    self_illum: [0.0; 3],
                    ambient: [1.0; 3],
                    diffuse: [1.0; 3],
                    alpha: 1.0,
                    is_static: false,
                    is_room: false,
                    room_flat: false,
                    fogged: false,
                },
                &AreaLight::ambient([1.0; 3]),
            )
            .glowing(2.0)
            .no_soft_fade();
            let mat_h = materials.add(mat);
            let e = commands
                .spawn((
                    BladeDebugMesh,
                    SceneEntity,
                    Mesh3d(mesh_h.clone()),
                    MeshMaterial3d(mat_h),
                    Transform::IDENTITY,
                    NoFrustumCulling,
                ))
                .id();
            debug.mesh_entity = Some(e);
            debug.mesh_handle = Some(mesh_h);
            debug.mesh_visible = true;
            return;
        }
    };

    if let Some(mut mesh) = meshes.get_mut(&handle) {
        if let Some(VertexAttributeValues::Float32x3(dst)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
        {
            dst.clear();
            dst.extend_from_slice(&debug.batch.positions);
        }
        if let Some(VertexAttributeValues::Float32x3(dst)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
        {
            dst.clear();
            dst.extend_from_slice(&debug.batch.normals);
        }
        if let Some(VertexAttributeValues::Float32x2(dst)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_UV_0)
        {
            dst.clear();
            dst.extend_from_slice(&debug.batch.uvs);
        }
        if let Some(VertexAttributeValues::Float32x4(dst)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_COLOR)
        {
            dst.clear();
            dst.extend_from_slice(&debug.batch.colors);
        }
        if let Some(Indices::U32(dst)) = mesh.indices_mut() {
            dst.clear();
            dst.extend_from_slice(&debug.batch.indices);
        }
    }
    if !debug.mesh_visible
        && let Some(e) = debug.mesh_entity
        && let Ok(mut v) = vis.get_mut(e)
    {
        *v = Visibility::Inherited;
        debug.mesh_visible = true;
    }
}
