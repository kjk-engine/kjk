//! Rain that runs off the area's meshes and drips or pours from their
//! edges (`rain_runoff.wesl`).
//!
//! When an area loads, `build` finds the drip edges of its static meshes
//! (rooms, doors and placeables) and how much water reaches each one:
//!
//! 1. The meshes' vertices are welded by position, since KOTOR meshes
//!    repeat a vertex along every seam of their texture mapping.
//! 2. Each face that faces up or sideways catches the rain that falls on it
//!    (its area seen from above, times `RainExposure`), and its water runs
//!    downhill: along gravity projected on the face. The water leaves the
//!    face across the edges that downhill points out of, each taking its
//!    share of the flow through it.
//! 3. Water that crosses into a face that faces up or sideways joins that
//!    face's water. Water that crosses an open edge (one with no face on its
//!    other side), or an edge into a face that points down, leaves the mesh
//!    there. Such an edge is a drip edge. Water that meets a face whose
//!    downhill comes back toward it (a floor meeting a wall) stays in the
//!    crease.
//!
//! The faces are visited from the top of the flow down, so a face's water
//! has been gathered before it passes the water on.
//!
//! Each drip edge becomes one or more drip points. A point with little
//! water lets drops hang under the edge and fall almost straight down. A
//! point with more than `stream_at` keeps the film's speed and pours in a
//! thin ribbon along a ballistic arc, under gravity and the look file's
//! wind. A point with more than `sheet_at` hangs a thin sheet off its
//! stretch of edge, which splits into wandering fingers and pours on as
//! streams. The arc is traced against the meshes on the CPU, so the shader
//! knows when the water lands. The splash system (`rain_splashes`) splashes
//! there, from extra slots timed to the drops (`ExtraSplashes`).
//!
//! The look file's `[rain_runoff]` table tunes it. `exclude` lists models
//! or mesh nodes (by name, any case) that shed no water.
//!
//! `KJK_RAIN_RUNOFF_DEBUG=1` draws the drip edges instead of the water,
//! coloured by the water that reaches them: blue for the odd drop, through
//! green and yellow, to red for a stream.

use std::collections::HashMap;

use asset_odyssey::texture::Blending;
use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, RenderPipelineDescriptor,
    ShaderType, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;
use kjk_game::shader_checks::load_internal_asset;

use crate::rain::RainExposure;
use kjk_game::lights::AREA_LIGHTS;
use kjk_game::scene::{SceneContent, SceneEntity, game_to_bevy};
use kjk_game::viewer::LoadedScene;

const SHADER: Handle<Shader> = uuid_handle!("8a2d6f13-4c7e-4b95-a1e8-9f3b5c7d2e61");

/// The weather's clock, which the runoff's drops and sheets and the falling
/// rain (`rain_fall`) bind (`tick_clock`): x the seconds of the animation
/// clock, the clock the splashes are timed by, y how much of the water runs
/// now, against the look file's rain (`RunoffShare`).
pub const CLOCK: Handle<ShaderBuffer> = uuid_handle!("3f6c1a2e-8d47-4b09-9e5a-71c2d4b8f6a3");

/// How much of the look file's water runs now, which the weather sets
/// (`weather_air.rs`): 1 at the look file's own rain, 0 when it is dry.
#[derive(Resource, Clone, Copy)]
pub struct RunoffShare(pub f32);

impl Default for RunoffShare {
    fn default() -> Self {
        Self(1.0)
    }
}

/// Quads drawn per drip point: drops in flight, or a stream's ribbon
/// pieces.
const SLOTS: u32 = 10;
/// About how long a splash lasts (`rain_splashes`' own `life`), to give a
/// drip point enough splash slots that no landing waits for a free one.
const SPLASH_LIFE_S: f32 = 0.24;
/// Splashes a second where a stream lands, at the least stream.
const STREAM_SPLASHES: f32 = 12.0;
const MAX_CONES: usize = 8;
const GRAVITY: f32 = 9.81;
/// How quickly a falling drop takes the wind's speed (seconds).
const DRAG_S: f32 = 0.6;
/// A face whose normal points lower than this (its y in Bevy space) faces
/// down: water does not run on it, it drips from the edge before it.
const DOWN_Y: f32 = -0.25;
/// A face whose slope's sine is under this is flat: its water does not run.
const FLAT_SIN: f32 = 0.03;
/// How far past the rain zones, across, the runoff still takes the meshes'
/// triangles. Water runs downhill at under 1 m/s and falls for at most
/// `LONGEST_FALL_S`, so neither it nor the wind takes it this far.
const ZONE_MARGIN_M: f32 = 10.0;
/// Water that has run this far on a slope moves at the film's full speed.
const FULL_RUN_M: f32 = 3.0;
/// The longest a drop or a stream falls before it is let go of (seconds):
/// one that falls off the pad into the pit.
const LONGEST_FALL_S: f32 = 2.5;
/// The longest stretch of a drip edge one drip point stands for.
const PIECE_M: f32 = 0.6;
/// The bend water meets when it drips onto a panel laid under the edge.
const GAP_BEND: f32 = 1.2;
/// A flat patch bigger than this (square metres) is a floor with drains.
const FLOOR_M2: f32 = 60.0;

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The look file's `[rain_runoff]`, with the rain's light and wind.
#[derive(Clone, Debug)]
struct RunoffLook {
    /// Drops a second per square metre of rain-catching area, at a rain
    /// amount of 1.
    drops_per_m2: f32,
    /// The catching area (square metres, times the rain amount) past which
    /// an edge pours a stream instead of dripping.
    stream_at: f32,
    /// The catching area past which an edge hangs a sheet.
    sheet_at: f32,
    /// The least catching area a drip point needs to be drawn.
    least: f32,
    max_points: usize,
    /// The least height the water falls (metres): an edge closer to the
    /// floor than this sheds its water out of sight.
    min_fall: f32,
    drop_width: f32,
    stream_width: f32,
    /// How much brighter a drop is within 4 metres of the camera than past 16.
    near_gain: f32,
    /// How much brighter a drip's splash is than a raindrop's; a stream's
    /// is brighter again by its water.
    splash_gain: f32,
    brightness: f32,
    exclude: Vec<String>,
    wind: Vec3,
    zones: Vec<(Vec3, Vec3)>,
    amount: f32,
    ambient: Vec3,
    tint: Vec3,
    light_gain: f32,
    grid_gain: f32,
    cone_gain: f32,
    streak_s: f32,
    /// Whether the water takes the fog grid's light (`rain_fall::RainLit`).
    from_grid: bool,
    /// Light cones: apex, unit way, length, the cosine of the half angle,
    /// colour.
    cones: Vec<(Vec3, Vec3, f32, f32, Vec3)>,
}

use kjk_game::look_file::number as get_f32;

/// The runoff of an area's look file `file`, which runs only with its rain
/// (`[rain]` with drops).
fn read_look(file: &kjk_game::look_file::Look) -> Option<RunoffLook> {
    let look = file.area.as_ref()?;
    let rain = look.rain.as_ref()?;
    let amount = look.rain_amount();
    if amount <= 0.0 {
        return None;
    }
    let empty = toml_edit::Table::new();
    let own = file
        .table
        .get("rain_runoff")
        .and_then(|v| v.as_table())
        .unwrap_or(&empty);
    if own.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
        return None;
    }
    let exclude = own
        .get("exclude")
        .and_then(|v| v.as_array())
        .map(|names| {
            names
                .iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or(Vec::new());
    let to_bevy = game_to_bevy();
    let zones = rain.zones_in_bevy();
    let cones = look
        .cones
        .iter()
        .map(kjk_game::look_file::LightCone::in_bevy)
        .collect();
    Some(RunoffLook {
        drops_per_m2: get_f32(own, "drops_per_m2")
            .unwrap_or(6.0)
            .clamp(0.01, 1000.0),
        stream_at: get_f32(own, "stream_at").unwrap_or(1.5).clamp(0.01, 1000.0),
        sheet_at: get_f32(own, "sheet_at").unwrap_or(5.0).clamp(0.01, 1000.0),
        least: get_f32(own, "least").unwrap_or(0.01).max(0.0),
        max_points: get_f32(own, "max_points")
            .unwrap_or(4000.0)
            .clamp(1.0, 65_536.0) as usize,
        min_fall: get_f32(own, "min_fall").unwrap_or(0.25).max(0.0),
        drop_width: get_f32(own, "drop_width")
            .unwrap_or(0.008)
            .clamp(0.0005, 0.05),
        stream_width: get_f32(own, "stream_width")
            .unwrap_or(0.01)
            .clamp(0.0005, 0.1),
        near_gain: get_f32(own, "near_gain").unwrap_or(5.0).clamp(1.0, 20.0),
        splash_gain: get_f32(own, "splash_gain").unwrap_or(2.5).clamp(0.0, 50.0),
        brightness: get_f32(own, "brightness").unwrap_or(25.0).max(0.0),
        exclude,
        wind: to_bevy * Vec3::new(rain.wind[0], rain.wind[1], 0.0),
        zones,
        amount,
        ambient: Vec3::from_array(rain.ambient),
        tint: Vec3::from_array(rain.tint),
        light_gain: rain.light_gain,
        grid_gain: rain.lit.grid_gain,
        cone_gain: rain.cone_gain,
        streak_s: rain.streak,
        from_grid: rain.lit.from_grid,
        cones,
    })
}

fn debug_view() -> bool {
    std::env::var("KJK_RAIN_RUNOFF_DEBUG").is_ok_and(|v| v != "0" && !v.is_empty())
}

/// One face of the welded meshes, in Bevy space.
struct Face {
    v: [u32; 3],
    normal: Vec3,
    area: f32,
    centroid: Vec3,
    /// The way water runs on it (unit, in its plane), zero on a flat face.
    downhill: Vec3,
    slope_sin: f32,
    /// Its extent along `downhill` (metres).
    run: f32,
    /// It catches and carries water (not excluded, not facing down).
    carries: bool,
}

/// Where a face's water goes across one of its edges.
#[derive(Clone, Copy)]
enum Out {
    /// Onto a face, over an edge where the surface turns down by an angle
    /// (radians, 0 where it does not): fast, heavy water leaves there.
    Face(u32, f32, (u32, u32)),
    Drip(u32),
    Stays,
}

/// A drip edge and the water that leaves the mesh over it.
#[derive(Default, Clone)]
struct DripEdge {
    a: Vec3,
    b: Vec3,
    /// Catching area (square metres, rain-exposed) that drains here.
    water: f32,
    /// The water's way and speed, weighted by the water.
    flow: Vec3,
    speed: f32,
}

/// One drip point as the shader reads it: three `vec4`s.
struct Point {
    origin: Vec3,
    /// Seconds until it lands; negative when it falls out of reach.
    land: f32,
    launch: Vec3,
    water: f32,
    other: Vec3,
}

/// Triangles in a grid of columns over x and z, for tracing the arcs.
struct Grid {
    min: Vec2,
    cell: f32,
    width: usize,
    depth: usize,
    cells: Vec<Vec<u32>>,
    tris: Vec<[Vec3; 3]>,
    /// Each triangle's face, `u32::MAX` for one too small to be a face.
    faces: Vec<u32>,
    /// The lowest point of any triangle. Water below it meets nothing.
    floor: f32,
}

impl Grid {
    fn new(tris: Vec<[Vec3; 3]>, faces: Vec<u32>) -> Self {
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        let mut floor = f32::MAX;
        for t in &tris {
            for p in t {
                lo = lo.min(p.xz());
                hi = hi.max(p.xz());
                floor = floor.min(p.y);
            }
        }
        if lo.x > hi.x {
            lo = Vec2::ZERO;
            hi = Vec2::ONE;
        }
        let cell = 1.0f32.max((hi - lo).max_element() / 1024.0);
        let width = (((hi.x - lo.x) / cell).ceil() as usize).max(1);
        let depth = (((hi.y - lo.y) / cell).ceil() as usize).max(1);
        let mut cells = vec![Vec::new(); width * depth];
        for (i, t) in tris.iter().enumerate() {
            let a = t[0].xz().min(t[1].xz()).min(t[2].xz());
            let b = t[0].xz().max(t[1].xz()).max(t[2].xz());
            let x0 = (((a.x - lo.x) / cell).floor() as usize).min(width - 1);
            let z0 = (((a.y - lo.y) / cell).floor() as usize).min(depth - 1);
            let x1 = (((b.x - lo.x) / cell).floor() as usize).min(width - 1);
            let z1 = (((b.y - lo.y) / cell).floor() as usize).min(depth - 1);
            for z in z0..=z1 {
                for x in x0..=x1 {
                    cells[z * width + x].push(i as u32);
                }
            }
        }
        Grid {
            min: lo,
            cell,
            width,
            depth,
            cells,
            tris,
            faces,
            floor,
        }
    }

    /// The first hit along the segment `p` to `q`, as a share of it, and
    /// the face hit.
    fn hit(&self, p: Vec3, q: Vec3) -> Option<(f32, u32)> {
        let mut best: Option<(f32, u32)> = None;
        let mut seen = [usize::MAX; 4];
        for (n, end) in [p, q].iter().enumerate() {
            let gx = ((end.x - self.min.x) / self.cell).floor();
            let gz = ((end.z - self.min.y) / self.cell).floor();
            if gx < 0.0 || gz < 0.0 || gx as usize >= self.width || gz as usize >= self.depth {
                continue;
            }
            let cell = gz as usize * self.width + gx as usize;
            if seen[..n].contains(&cell) {
                continue;
            }
            seen[n] = cell;
            for &t in &self.cells[cell] {
                if let Some(s) = segment_hit(p, q, &self.tris[t as usize])
                    && best.is_none_or(|b| s < b.0)
                {
                    best = Some((s, self.faces[t as usize]));
                }
            }
        }
        best
    }
}

/// Where the segment `p` to `q` crosses the triangle, as a share of it
/// (Möller and Trumbore, both faces).
fn segment_hit(p: Vec3, q: Vec3, t: &[Vec3; 3]) -> Option<f32> {
    let d = q - p;
    let e1 = t[1] - t[0];
    let e2 = t[2] - t[0];
    let h = d.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-9 {
        return None;
    }
    let f = 1.0 / a;
    let s = p - t[0];
    let u = f * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qv = s.cross(e1);
    let v = f * d.dot(qv);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let k = f * e2.dot(qv);
    (0.0..=1.0).contains(&k).then_some(k)
}

/// Where water launched at `origin` with `launch` is after `t` seconds, as
/// `rain_runoff.wesl`'s `arc` has it.
fn arc(origin: Vec3, launch: Vec3, wind: Vec3, t: f32) -> Vec3 {
    let k = DRAG_S * (1.0 - (-t / DRAG_S).exp());
    let x = wind.x * t + (launch.x - wind.x) * k;
    let z = wind.z * t + (launch.z - wind.z) * k;
    Vec3::new(
        origin.x + x,
        origin.y + launch.y * t - 0.5 * GRAVITY * t * t,
        origin.z + z,
    )
}

/// The seconds water launched at `origin` falls before it meets a mesh,
/// or `None` when it falls further than `LONGEST_FALL_S` or below every
/// triangle.
fn landing(grid: &Grid, origin: Vec3, launch: Vec3, wind: Vec3) -> Option<f32> {
    let step = 1.0 / 90.0;
    let mut t = 0.004;
    let mut p = arc(origin, launch, wind, t);
    while t < LONGEST_FALL_S && p.y >= grid.floor {
        let next = arc(origin, launch, wind, t + step);
        if let Some((s, _)) = grid.hit(p, next) {
            return Some(t + s * step);
        }
        p = next;
        t += step;
    }
    None
}

fn in_zones(zones: &[(Vec3, Vec3)], p: Vec3) -> bool {
    zones.is_empty()
        || zones
            .iter()
            .any(|(lo, hi)| p.cmpge(*lo - 1.0).all() && p.cmple(*hi + 1.0).all())
}

/// The drip edges of `scene`'s static meshes and their water, as drip
/// points, with the triangles their arcs land on.
/// The drip points of an area's runoff, made on the loader thread
/// (`prebuild`).
pub struct RunoffPoints(Vec<Point>);

/// The runoff's builder, run while an area loads, after the rain map's
/// (`area_builds`).
pub const AREA_BUILDER: kjk_game::area_builds::AreaBuilder = kjk_game::area_builds::AreaBuilder {
    name: "rain runoff",
    // It reads the rain's map (`rain::RainMap`).
    after: &["rain map"],
    build: |scene, _| Some(prebuild(scene)?),
};

/// The drip points of `scene`'s runoff, made off the main thread when the
/// area loads, after its rain map (`area_builds`). None in an area whose
/// look file has no runoff.
pub fn prebuild(scene: &LoadedScene) -> Option<std::sync::Arc<RunoffPoints>> {
    if scene.rooms.is_empty() {
        return None;
    }
    let look = scene.look.as_deref().and_then(read_look)?;
    let exposure = RainExposure::of(scene.builds.shared::<crate::rain::RainMap>());
    Some(std::sync::Arc::new(RunoffPoints(build(
        scene, &exposure, &look,
    ))))
}

fn build(scene: &LoadedScene, exposure: &RainExposure, look: &RunoffLook) -> Vec<Point> {
    let started = std::time::Instant::now();
    let to_bevy = game_to_bevy();
    let mut solid = vec![false; scene.models.len()];
    for idx in scene.rooms.iter().filter_map(|room| room.model) {
        solid[idx] = true;
    }
    for &idx in scene.instance_models.values() {
        if let Some(s) = solid.get_mut(idx) {
            *s = true;
        }
    }

    // Only the triangles in and around the rain zones can catch water or
    // be where it lands: the sky dome and the far skyline are left out, and
    // the grid's cells stay small.
    let keep = look
        .zones
        .iter()
        .copied()
        .reduce(|(lo, hi), (zone_lo, zone_hi)| (lo.min(zone_lo), hi.max(zone_hi)))
        .map(|(lo, hi)| {
            (
                Vec3::new(lo.x - ZONE_MARGIN_M, f32::MIN, lo.z - ZONE_MARGIN_M),
                Vec3::new(hi.x + ZONE_MARGIN_M, hi.y + 1.0, hi.z + ZONE_MARGIN_M),
            )
        });
    let kept = |t: [Vec3; 3]| {
        keep.is_none_or(|(lo, hi)| {
            let (a, b) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
            a.cmple(hi).all() && b.cmpge(lo).all()
        })
    };
    let mut weld: HashMap<[i32; 3], u32> = HashMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    let mut faces: Vec<Face> = Vec::new();
    let mut landing_tris: Vec<[Vec3; 3]> = Vec::new();
    let mut landing_faces: Vec<u32> = Vec::new();
    for (idx, placed) in scene.models.iter().enumerate() {
        if !solid[idx] {
            continue;
        }
        let model_out = look
            .exclude
            .iter()
            .any(|name| placed.ir.name.eq_ignore_ascii_case(name));
        let frame = kjk_game::scene::placement(placed);
        for mesh in &placed.ir.meshes {
            if mesh.skin.is_some() || mesh.dangly.is_some() || mesh.alpha < 0.99 {
                continue;
            }
            let facts = mesh.texture.as_deref().and_then(|name| {
                scene
                    .textures
                    .get(name)
                    .or_else(|| scene.textures.get(&name.to_ascii_lowercase()))
                    .map(|ir| &ir.facts)
            });
            if facts.is_some_and(|f| f.decal || f.blending != Blending::Default) {
                continue;
            }
            let node_name = &placed.ir.nodes[mesh.node].name;
            let out = model_out
                || look
                    .exclude
                    .iter()
                    .any(|name| node_name.eq_ignore_ascii_case(name));
            let node = frame * kjk_game::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            let ids: Vec<u32> = mesh
                .positions
                .iter()
                .map(|p| {
                    let v = to_bevy * node.transform_point3(Vec3::from_array(*p));
                    let key = (v * 100.0).round().as_ivec3().to_array();
                    *weld.entry(key).or_insert_with(|| {
                        verts.push(v);
                        verts.len() as u32 - 1
                    })
                })
                .collect();
            for tri in mesh.indices.as_chunks::<3>().0 {
                let (Some(&a), Some(&b), Some(&c)) = (
                    ids.get(tri[0] as usize),
                    ids.get(tri[1] as usize),
                    ids.get(tri[2] as usize),
                ) else {
                    continue;
                };
                if a == b || b == c || a == c {
                    continue;
                }
                let (pa, pb, pc) = (verts[a as usize], verts[b as usize], verts[c as usize]);
                if !kept([pa, pb, pc]) {
                    continue;
                }
                landing_tris.push([pa, pb, pc]);
                let cross = (pb - pa).cross(pc - pa);
                let area = 0.5 * cross.length();
                if area < 1e-6 {
                    landing_faces.push(u32::MAX);
                    continue;
                }
                landing_faces.push(faces.len() as u32);
                let normal = cross.normalize();
                let along = Vec3::NEG_Y - normal * normal.dot(Vec3::NEG_Y);
                let slope_sin = along.length();
                let downhill = if slope_sin < FLAT_SIN {
                    Vec3::ZERO
                } else {
                    along / slope_sin
                };
                let run = if downhill == Vec3::ZERO {
                    0.0
                } else {
                    let d = [pa.dot(downhill), pb.dot(downhill), pc.dot(downhill)];
                    d[0].max(d[1]).max(d[2]) - d[0].min(d[1]).min(d[2])
                };
                faces.push(Face {
                    v: [a, b, c],
                    normal,
                    area,
                    centroid: (pa + pb + pc) / 3.0,
                    downhill,
                    slope_sin,
                    run,
                    carries: !out && normal.y > DOWN_Y,
                });
            }
        }
    }

    let mut edges: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for (i, face) in faces.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (face.v[k], face.v[(k + 1) % 3]);
            edges
                .entry((a.min(b), a.max(b)))
                .or_default()
                .push(i as u32);
        }
    }

    // The way out of face `f` across its edge `k`, in its plane.
    let out_normal = |f: &Face, k: usize| -> (Vec3, f32) {
        let a = verts[f.v[k] as usize];
        let b = verts[f.v[(k + 1) % 3] as usize];
        let c = verts[f.v[(k + 2) % 3] as usize];
        let mut m = (b - a).cross(f.normal).normalize_or_zero();
        if m.dot(c - a) > 0.0 {
            m = -m;
        }
        (m, (b - a).length())
    };

    let grid = Grid::new(landing_tris, landing_faces);
    let mut drips: Vec<DripEdge> = Vec::new();
    let mut drip_of: HashMap<(u32, u32), u32> = HashMap::new();
    // Each face's shares: where its water goes and what part of it.
    let mut shares: Vec<Vec<(Out, f32)>> = vec![Vec::new(); faces.len()];
    let mut feeders = vec![0u32; faces.len()];

    // Flat faces that touch make one flat patch. Its water spreads until it
    // spills over the patch's edges, so the patch shares it among them by
    // their length. On a patch as big as a floor most water finds a drain:
    // only the faces along its open edges spill.
    let flat = |f: &Face| f.carries && f.downhill == Vec3::ZERO;
    let mut patch: Vec<u32> = (0..faces.len() as u32).collect();
    fn root(patch: &mut [u32], mut f: u32) -> u32 {
        while patch[f as usize] != f {
            patch[f as usize] = patch[patch[f as usize] as usize];
            f = patch[f as usize];
        }
        f
    }
    for list in edges.values() {
        for pair in list.windows(2) {
            if flat(&faces[pair[0] as usize]) && flat(&faces[pair[1] as usize]) {
                let (x, y) = (root(&mut patch, pair[0]), root(&mut patch, pair[1]));
                patch[x as usize] = y;
            }
        }
    }
    let mut members: HashMap<u32, Vec<u32>> = HashMap::new();
    for (i, face) in faces.iter().enumerate() {
        if flat(face) {
            let r = root(&mut patch, i as u32);
            patch[i] = r;
            members.entry(r).or_default().push(i as u32);
        }
    }

    let patch_area: HashMap<u32, f32> = members
        .iter()
        .map(|(&r, list)| (r, list.iter().map(|&f| faces[f as usize].area).sum()))
        .collect();
    for (first, face) in faces.iter().enumerate() {
        if !face.carries {
            continue;
        }
        let r = patch[first];
        let floor = flat(face) && patch_area[&r] > FLOOR_M2;
        let sides: Vec<(usize, usize)> = if flat(face) && !floor {
            if r != first as u32 {
                shares[first] = vec![(Out::Face(r, 0.0, (0, 0)), 1.0)];
                feeders[r as usize] += 1;
                continue;
            }
            members[&r]
                .iter()
                .flat_map(|&f| (0..3).map(move |k| (f as usize, k)))
                .filter(|&(f, k)| {
                    let v = faces[f].v;
                    let (a, b) = (v[k], v[(k + 1) % 3]);
                    !edges[&(a.min(b), a.max(b))]
                        .iter()
                        .any(|&o| o as usize != f && patch[o as usize] == r)
                })
                .collect()
        } else {
            (0..3).map(|k| (first, k)).collect()
        };
        let mut list = Vec::new();
        let mut total = 0.0;
        for (i, k) in sides {
            let face = &faces[i];
            let (m, len) = out_normal(face, k);
            let (a, b) = (face.v[k], face.v[(k + 1) % 3]);
            let key = (a.min(b), a.max(b));
            let others: Vec<u32> = edges[&key]
                .iter()
                .copied()
                .filter(|&o| o != i as u32)
                .collect();
            let carrier = others
                .iter()
                .copied()
                .filter(|&o| faces[o as usize].carries)
                .max_by(|&x, &y| {
                    let dx = faces[x as usize].normal.dot(face.normal);
                    let dy = faces[y as usize].normal.dot(face.normal);
                    dx.total_cmp(&dy)
                });
            let opens = others.is_empty()
                || (carrier.is_none()
                    && others.iter().any(|&o| faces[o as usize].normal.y <= DOWN_Y));
            let weight = if face.downhill == Vec3::ZERO {
                // A floor's face spills only over its own open edges.
                if floor && !opens { 0.0 } else { len }
            } else {
                m.dot(face.downhill).max(0.0) * len
            };
            if weight <= 0.0 {
                continue;
            }
            // Water that drips onto a panel just under the edge (a hull
            // is built of panels laid over each other) runs on over it.
            let caught = opens
                .then(|| {
                    let mid = (verts[a as usize] + verts[b as usize]) * 0.5 + m * 0.01;
                    grid.hit(mid, mid - Vec3::Y * look.min_fall)
                })
                .flatten()
                .map(|(_, f)| f)
                .filter(|&f| f != i as u32 && faces.get(f as usize).is_some_and(|f| f.carries));
            let out = if let Some(f) = caught {
                Out::Face(f, GAP_BEND, key)
            } else if opens {
                let id = *drip_of.entry(key).or_insert_with(|| {
                    drips.push(DripEdge {
                        a: verts[a as usize],
                        b: verts[b as usize],
                        ..default()
                    });
                    drips.len() as u32 - 1
                });
                Out::Drip(id)
            } else if let Some(o) = carrier {
                let next = &faces[o as usize];
                let comes_back = next.downhill != Vec3::ZERO && {
                    let k2 = (0..3)
                        .find(|&k2| {
                            let (c, d) = (next.v[k2], next.v[(k2 + 1) % 3]);
                            (c.min(d), c.max(d)) == key
                        })
                        .unwrap_or(0);
                    out_normal(next, k2).0.dot(next.downhill) > 0.1
                };
                let mid = (verts[a as usize] + verts[b as usize]) * 0.5;
                let convex = (next.centroid - mid).dot(face.normal) < -1e-4;
                let bend = if convex {
                    face.normal.dot(next.normal).clamp(-1.0, 1.0).acos()
                } else {
                    0.0
                };
                if comes_back {
                    Out::Stays
                } else {
                    Out::Face(o, bend, key)
                }
            } else {
                Out::Stays
            };
            if matches!(out, Out::Stays) && face.downhill == Vec3::ZERO {
                continue;
            }
            total += weight;
            list.push((out, weight));
        }
        if total > 0.0 {
            for (out, w) in &mut list {
                *w /= total;
                if let Out::Face(o, _, _) = out {
                    feeders[*o as usize] += 1;
                }
            }
        }
        shares[first] = list;
    }

    // Each face's water: what it catches, and what runs onto it.
    let mut water = vec![0.0f32; faces.len()];
    let mut run_in = vec![0.0f32; faces.len()];
    for (i, face) in faces.iter().enumerate() {
        if face.carries && in_zones(&look.zones, face.centroid) {
            let at = face.centroid + face.normal * 0.05 + Vec3::Y * 0.02;
            water[i] = face.area * face.normal.y.max(0.0) * exposure.at(at);
        }
    }
    let mut order: Vec<u32> = (0..faces.len() as u32)
        .filter(|&i| feeders[i as usize] == 0 && faces[i as usize].carries)
        .collect();
    let mut done = vec![false; faces.len()];
    let mut by_height: Vec<u32> = (0..faces.len() as u32).collect();
    by_height.sort_by(|&a, &b| {
        faces[b as usize]
            .centroid
            .y
            .total_cmp(&faces[a as usize].centroid.y)
    });
    let mut next_high = 0;
    let caught_total: f32 = water.iter().sum();
    let mut stayed = 0.0f32;
    loop {
        let f = if let Some(f) = order.pop() {
            f
        } else {
            // A loop of faces feeding each other: take its highest face.
            while next_high < by_height.len() && done[by_height[next_high] as usize] {
                next_high += 1;
            }
            if next_high == by_height.len() {
                break;
            }
            by_height[next_high]
        };
        let fi = f as usize;
        if done[fi] {
            continue;
        }
        done[fi] = true;
        let total = water[fi];
        if total <= 0.0 {
            for (out, _) in &shares[fi] {
                if let Out::Face(o, _, _) = out {
                    let o = *o as usize;
                    feeders[o] = feeders[o].saturating_sub(1);
                    if feeders[o] == 0 && !done[o] {
                        order.push(o as u32);
                    }
                }
            }
            continue;
        }
        let face = &faces[fi];
        let run = run_in[fi] / total + face.run;
        let speed = 0.2 + 0.8 * (face.slope_sin * (run / FULL_RUN_M).min(1.0)).sqrt();
        for &(out, share) in &shares[fi] {
            let mut w = total * share;
            match out {
                Out::Face(o, bend, (a, b)) => {
                    // A slow trickle clings round a bend; a fast, heavy
                    // film carries on its way and leaves the surface.
                    let leaves = smoothstep(0.35, 1.0, bend)
                        * smoothstep(0.35, 0.8, speed)
                        * smoothstep(0.15, 1.0, w * look.amount / look.stream_at);
                    if leaves > 0.0 {
                        let id = *drip_of.entry((a, b)).or_insert_with(|| {
                            drips.push(DripEdge {
                                a: verts[a as usize],
                                b: verts[b as usize],
                                ..default()
                            });
                            drips.len() as u32 - 1
                        });
                        let drip = &mut drips[id as usize];
                        drip.water += w * leaves;
                        drip.flow += face.downhill * w * leaves;
                        drip.speed += speed * w * leaves;
                        w *= 1.0 - leaves;
                    }
                    let o = o as usize;
                    water[o] += w;
                    run_in[o] += w * run;
                    feeders[o] = feeders[o].saturating_sub(1);
                    if feeders[o] == 0 && !done[o] {
                        order.push(o as u32);
                    }
                }
                Out::Drip(d) => {
                    let drip = &mut drips[d as usize];
                    drip.water += w;
                    drip.flow += face.downhill * w;
                    drip.speed += speed * w;
                }
                Out::Stays => stayed += w,
            }
        }
    }
    let traced_ms = started.elapsed().as_secs_f64() * 1000.0;

    // Drip points: long edges split in pieces, the wettest kept.
    let mut pieces: Vec<(Vec3, Vec3, f32, Vec3, f32)> = Vec::new();
    for drip in &drips {
        if drip.water <= 0.0 {
            continue;
        }
        let len = (drip.b - drip.a).length();
        let n = ((len / PIECE_M).ceil() as usize).clamp(1, 16);
        let w = drip.water / n as f32;
        if w * look.amount < look.least {
            continue;
        }
        let way = drip.flow.normalize_or_zero();
        let speed = drip.speed / drip.water;
        for i in 0..n {
            let a = drip.a.lerp(drip.b, i as f32 / n as f32);
            let b = drip.a.lerp(drip.b, (i + 1) as f32 / n as f32);
            pieces.push((a, b, w, way, speed));
        }
    }
    pieces.sort_by(|x, y| y.2.total_cmp(&x.2));

    let mut points = Vec::new();
    let (mut streams, mut short) = (0usize, 0usize);
    for (a, b, w, way, speed) in pieces {
        if points.len() >= look.max_points {
            break;
        }
        let q = w * look.amount;
        let mid = (a + b) * 0.5;
        if !in_zones(&look.zones, mid) {
            continue;
        }
        let launch = if q >= look.stream_at {
            way * speed
        } else {
            way * 0.04
        };
        let origin = mid + way * 0.004 - Vec3::Y * 0.006;
        let land = landing(&grid, origin, launch, look.wind);
        if let Some(t) = land
            && arc(origin, launch, look.wind, t).y > origin.y - look.min_fall
        {
            short += 1;
            continue;
        }
        if q >= look.stream_at {
            streams += 1;
        }
        points.push(Point {
            origin,
            land: land.unwrap_or(-LONGEST_FALL_S),
            launch,
            water: q,
            other: b,
        });
    }
    if debug_view() {
        let to_game = to_bevy.inverse();
        for p in points.iter().take(24) {
            let at = to_game * p.origin;
            info!(
                "rain runoff: point at ({:.2}, {:.2}, {:.2}) takes {:.2}, falls {:.2} s",
                at.x, at.y, at.z, p.water, p.land
            );
        }
    }
    let total: f32 = drips.iter().map(|d| d.water).sum();
    info!(
        "rain runoff: {} faces catch {:.0} m² of rain, {:.0} m² stays in creases, {} drip edges take {:.0} m², {} points ({} streams, {} too close to the floor), wettest {:.2}, traced in {:.0} ms, all in {:.0} ms",
        faces.len(),
        caught_total,
        stayed,
        drips.len(),
        total,
        points.len(),
        streams,
        short,
        points.first().map_or(0.0, |p| p.water),
        traced_ms,
        started.elapsed().as_secs_f64() * 1000.0
    );
    points
}

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct RunoffCone {
    at_length: Vec4,
    way_cos: Vec4,
    colour: Vec4,
}

#[derive(Clone, Debug, Default, ShaderType)]
pub struct RunoffParams {
    /// x the drip points, y the quads each draws, z 1 for the debug view.
    counts: UVec4,
    /// xyz the wind, w gravity.
    fall: Vec4,
    /// x a drop's width, y a stream's, z the streak's time, w the drag's.
    shape: Vec4,
    /// x drops a second per unit of water, y the water a stream needs, z
    /// how much brighter a drop is near the camera, w the water a sheet
    /// needs.
    flow: Vec4,
    /// x the brightness, y the area lights' gain, z the cones', w the
    /// cones' count.
    look: Vec4,
    ambient: Vec4,
    tint: Vec4,
    cones: [RunoffCone; MAX_CONES],
    /// x 1 when the water takes the fog grid's light (`air_light.rs`), y its gain.
    grid: Vec4,
}

/// The runoff's drops and streams (`vertex` and `fragment`), or, with
/// `sheet`, the sheets of water the wettest drip points hang
/// (`sheet_vertex` and `sheet_fragment`). The sheets show the frame behind
/// them, so they are drawn in the transmissive phase, after everything
/// else, like the heat haze. Both kinds share one material type, so the
/// game runs one material plugin for them.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[bind_group_data(RunoffKey)]
pub struct RunoffMaterial {
    #[uniform(0)]
    params: RunoffParams,
    #[storage(1, read_only, visibility(vertex))]
    lights: Handle<ShaderBuffer>,
    #[storage(2, read_only, visibility(vertex))]
    points: Handle<ShaderBuffer>,
    #[texture(3, dimension = "3d", visibility(vertex))]
    #[sampler(4, visibility(vertex))]
    air: Handle<Image>,
    #[storage(5, read_only, visibility(vertex))]
    air_params: Handle<ShaderBuffer>,
    #[storage(6, read_only, visibility(vertex, fragment))]
    clock: Handle<ShaderBuffer>,
    /// It draws the sheets rather than the drops and streams.
    sheet: bool,
}

/// What the runoff's pipeline differs by: the sheets' or the drops'.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct RunoffKey {
    sheet: bool,
}

impl From<&RunoffMaterial> for RunoffKey {
    fn from(material: &RunoffMaterial) -> RunoffKey {
        RunoffKey {
            sheet: material.sheet,
        }
    }
}

/// The drip points of the warm-up's stand-ins (`RunoffMaterial::stand_in`):
/// one point of zeros.
const STAND_IN_POINTS: Handle<ShaderBuffer> = uuid_handle!("e41a9c73-2b6d-4f08-9d5e-7c3a1b8f0e26");

impl RunoffMaterial {
    /// Runoff with no drip point, whose pipeline is the runoff's own (or
    /// the sheets' with `sheet`), for the pipeline warm-up (`warmup`).
    pub(crate) fn stand_in(sheet: bool) -> RunoffMaterial {
        RunoffMaterial {
            params: RunoffParams {
                counts: UVec4::new(0, SLOTS, 0, 0),
                ..Default::default()
            },
            lights: AREA_LIGHTS,
            points: STAND_IN_POINTS,
            air: crate::air_light::AIR_LIGHT,
            air_params: crate::air_light::AIR_LIGHT_PARAMS,
            clock: CLOCK,
            sheet,
        }
    }

    /// Whether it draws the sheets (`RunoffMaterial::sheet`).
    pub(crate) fn is_sheet(&self) -> bool {
        self.sheet
    }
}

impl Material for RunoffMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    /// The sheets keep the opaque alpha mode, which with
    /// `reads_view_transmission_texture` puts them in the transmissive
    /// phase. `specialize` sets their blend.
    fn alpha_mode(&self) -> AlphaMode {
        if self.sheet {
            AlphaMode::Opaque
        } else {
            AlphaMode::Add
        }
    }

    fn reads_view_transmission_texture(&self) -> bool {
        self.sheet
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let sheet = key.bind_group_data.sheet;
        if sheet {
            descriptor.label = Some(kjk_game::detail_normals::TRANSMISSIVE_LABEL.into());
        }
        descriptor.primitive.cull_mode = None;
        let (vertex, fragment_entry) = if sheet {
            ("sheet_vertex", "sheet_fragment")
        } else {
            ("vertex", "fragment")
        };
        descriptor.vertex.entry_point = Some(vertex.into());
        if let Some(fragment) = descriptor.fragment.as_mut() {
            fragment.entry_point = Some(fragment_entry.into());
            let color = if sheet {
                BlendComponent {
                    src_factor: BlendFactor::SrcAlpha,
                    dst_factor: BlendFactor::OneMinusSrcAlpha,
                    operation: BlendOperation::Add,
                }
            } else {
                BlendComponent {
                    src_factor: BlendFactor::One,
                    dst_factor: BlendFactor::One,
                    operation: BlendOperation::Add,
                }
            };
            for target in fragment.targets.iter_mut().flatten() {
                target.blend = Some(BlendState {
                    color,
                    alpha: BlendComponent {
                        src_factor: BlendFactor::Zero,
                        dst_factor: BlendFactor::One,
                        operation: BlendOperation::Add,
                    },
                });
            }
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// `count` × `SLOTS` quads, each vertex holding its corner in x and y and
/// its quad's number in z.
fn quads_mesh(count: u32) -> Mesh {
    let quads = count * SLOTS;
    let mut positions = Vec::with_capacity(quads as usize * 4);
    let mut indices = Vec::with_capacity(quads as usize * 6);
    for quad in 0..quads {
        let id = quad as f32;
        positions.extend_from_slice(&[
            [-0.5, -0.5, id],
            [0.5, -0.5, id],
            [0.5, 0.5, id],
            [-0.5, 0.5, id],
        ]);
        let first = quad * 4;
        indices.extend_from_slice(&[first, first + 1, first + 2, first, first + 2, first + 3]);
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

#[derive(Component)]
struct RunoffEntity;

/// Rows a sheet is drawn in down its fall (`rain_runoff.wesl`'s
/// `SHEET_ROWS`).
const SHEET_ROWS: u32 = 16;

/// The sheets of the drip points `sheets`: `SHEET_ROWS` quads each, every
/// vertex holding its corner in x and y and its point's row in z.
fn sheet_mesh(sheets: &[u32]) -> Mesh {
    let mut positions = Vec::with_capacity(sheets.len() * SHEET_ROWS as usize * 4);
    let mut indices = Vec::with_capacity(sheets.len() * SHEET_ROWS as usize * 6);
    for &point in sheets {
        for row in 0..SHEET_ROWS {
            let id = (point * SHEET_ROWS + row) as f32;
            let first = positions.len() as u32;
            positions.extend_from_slice(&[
                [-0.5, -0.5, id],
                [0.5, -0.5, id],
                [0.5, 0.5, id],
                [-0.5, 0.5, id],
            ]);
            indices.extend_from_slice(&[first, first + 1, first + 2, first, first + 2, first + 3]);
        }
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// The splash slots for where `p`'s water lands. A drip point's splashes
/// land with its drops, as `rain_runoff.wesl` times them. A stream's land
/// at random, a little apart.
fn splash_slots(p: &Point, seed: f32, look: &RunoffLook) -> Vec<crate::rain_splashes::ExtraSplash> {
    let at = arc(p.origin, p.launch, look.wind, p.land);
    let (interval, first, spread, gain) = if p.water >= look.stream_at {
        let heavy = (p.water / look.stream_at).sqrt().clamp(1.0, 3.0);
        (
            1.0 / (STREAM_SPLASHES * heavy),
            seed,
            if p.water >= look.sheet_at {
                (p.other - p.origin).length().max(0.03 * heavy)
            } else {
                0.03 * heavy
            },
            look.splash_gain * 2.0 * heavy,
        )
    } else {
        let gap = 1.0 / (look.drops_per_m2 * p.water).max(1e-3);
        let hang = (0.5 * gap).min(0.8);
        let period = (SLOTS as f32 * gap).max(hang + p.land + 0.05);
        let interval = period / SLOTS as f32;
        // Drops land `interval` apart, the first at `hang + land - seed *
        // period` seconds.
        (
            interval,
            -(hang + p.land - seed * period) / interval,
            0.005,
            look.splash_gain,
        )
    };
    let n = ((SPLASH_LIFE_S / interval).ceil() as u32).clamp(1, 4);
    (0..n)
        .map(|k| crate::rain_splashes::ExtraSplash {
            at,
            period: interval * n as f32,
            phase: ((first + k as f32) / n as f32).rem_euclid(1.0),
            spread,
            gain,
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn spawn_runoff(
    mut commands: Commands,
    scene: Res<SceneContent>,
    old: Query<Entity, With<RunoffEntity>>,
    mut splashes: ResMut<crate::rain_splashes::ExtraSplashes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<RunoffMaterial>>,
    (mut buffers, drawn): (
        ResMut<Assets<ShaderBuffer>>,
        Option<Res<crate::atmosphere::RainInProfile>>,
    ),
) {
    for e in &old {
        commands.entity(e).despawn();
    }
    if !splashes.0.is_empty() {
        splashes.0 = Default::default();
    }
    // Without its material plugins (`RainInProfile`) the runoff would
    // not be drawn, so it is not spawned, and lands no splashes.
    if !drawn.is_some_and(|drawn| drawn.0) {
        return;
    }
    let Some(look) = scene.0.look.as_deref().and_then(read_look) else {
        return;
    };
    // The loader walked the meshes (`prebuild`).
    let Some(points) = scene.0.builds.get::<RunoffPoints>().map(|points| &points.0) else {
        return;
    };
    if points.is_empty() {
        return;
    }
    let debug = debug_view();
    let mut bytes = Vec::with_capacity(points.len() * 48);
    let mut landings = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let seed = (i as u32).wrapping_mul(2_654_435_761) as f32 / u32::MAX as f32;
        if !debug && p.land > 0.0 {
            landings.extend(splash_slots(p, seed, &look));
        }
        for word in [
            p.origin.x, p.origin.y, p.origin.z, p.land, p.launch.x, p.launch.y, p.launch.z,
            p.water, p.other.x, p.other.y, p.other.z, seed,
        ] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    splashes.0 = std::sync::Arc::new(landings);
    let mut params = RunoffParams {
        counts: UVec4::new(points.len() as u32, SLOTS, u32::from(debug), 0),
        fall: look.wind.extend(GRAVITY),
        shape: Vec4::new(look.drop_width, look.stream_width, look.streak_s, DRAG_S),
        flow: Vec4::new(
            look.drops_per_m2,
            look.stream_at,
            look.near_gain,
            look.sheet_at,
        ),
        look: Vec4::new(
            look.brightness,
            look.light_gain,
            look.cone_gain,
            look.cones.len().min(MAX_CONES) as f32,
        ),
        ambient: look.ambient.extend(0.0),
        tint: look.tint.extend(1.0),
        cones: [RunoffCone::default(); MAX_CONES],
        grid: Vec4::new(
            f32::from(u8::from(look.from_grid)),
            look.grid_gain,
            0.0,
            0.0,
        ),
    };
    for (i, (at, way, length, cos, colour)) in look.cones.iter().take(MAX_CONES).enumerate() {
        params.cones[i] = RunoffCone {
            at_length: at.extend(*length),
            way_cos: way.extend(*cos),
            colour: colour.extend(1.0),
        };
    }
    let sheets: Vec<u32> = (0..points.len() as u32)
        .filter(|&i| !debug && points[i as usize].water >= look.sheet_at)
        .collect();
    let points_buffer = buffers.add(ShaderBuffer::new(bytes, RenderAssetUsages::default()));
    if !sheets.is_empty() {
        commands.spawn((
            Mesh3d(meshes.add(sheet_mesh(&sheets))),
            MeshMaterial3d(materials.add(RunoffMaterial {
                params: params.clone(),
                lights: AREA_LIGHTS,
                points: points_buffer.clone(),
                air: crate::air_light::AIR_LIGHT,
                air_params: crate::air_light::AIR_LIGHT_PARAMS,
                clock: CLOCK,
                sheet: true,
            })),
            Transform::IDENTITY,
            Aabb::from_min_max(Vec3::splat(-1.0e4), Vec3::splat(1.0e4)),
            NoFrustumCulling,
            SceneEntity,
            RunoffEntity,
        ));
    }
    let material = materials.add(RunoffMaterial {
        params,
        lights: AREA_LIGHTS,
        points: points_buffer,
        air: crate::air_light::AIR_LIGHT,
        air_params: crate::air_light::AIR_LIGHT_PARAMS,
        clock: CLOCK,
        sheet: false,
    });
    commands.spawn((
        Mesh3d(meshes.add(quads_mesh(points.len() as u32))),
        MeshMaterial3d(material),
        Transform::IDENTITY,
        Aabb::from_min_max(Vec3::splat(-1.0e4), Vec3::splat(1.0e4)),
        NoFrustumCulling,
        SceneEntity,
        RunoffEntity,
    ));
}

/// Writes the weather's clock (`CLOCK`) each frame it changes, in an area
/// with runoff or rain. The materials are left alone, so their bind groups are not
/// made again. When no water runs, the runoff is hidden, so its sheets do
/// not make the view copy the frame for their refraction.
fn tick_clock(
    mut runoff: Query<&mut Visibility, With<RunoffEntity>>,
    rain: Query<(), With<crate::rain_fall::Cover>>,
    (time, held): (Res<Time>, Res<console::AnimationTime>),
    share: Res<RunoffShare>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut written: Local<Option<Vec2>>,
) {
    if runoff.is_empty() && rain.is_empty() {
        return;
    }
    let clock = Vec2::new(kjk_game::scene::animation_seconds(&time, &held), share.0);
    if *written != Some(clock)
        && let Some(mut buffer) = buffers.get_mut(&CLOCK)
    {
        kjk_game::shader_data::set(&mut buffer, &clock.extend(0.0).extend(0.0));
        *written = Some(clock);
    }
    let shown = if share.0 > 0.001 {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut runoff {
        visibility.set_if_neq(shown);
    }
}

pub struct RainRunoffPlugin;

impl Plugin for RainRunoffPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(
            app,
            SHADER,
            "rain_runoff.wesl",
            kjk_game::shader_checks::wesl
        );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &CLOCK,
                kjk_game::shader_data::buffer_of(&Vec4::new(0.0, 1.0, 0.0, 0.0)),
            );
        let _ = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(
                &STAND_IN_POINTS,
                ShaderBuffer::new(vec![0u8; 48], RenderAssetUsages::default()),
            );
        // The runoff's material plugin runs systems every frame even with
        // no runoff, so it is added only when the profile has a look file
        // with rain.
        if crate::atmosphere::rain_in_profile(app) {
            app.add_plugins(MaterialPlugin::<RunoffMaterial>::default());
        } else {
            app.init_asset::<RunoffMaterial>();
        }
        app.init_resource::<RunoffShare>()
            .add_systems(
                Update,
                spawn_runoff
                    .after(crate::rain::update_rain_map)
                    .after(crate::spawn::spawn_scene)
                    .before(crate::warmup::start)
                    .run_if(resource_exists_and_changed::<SceneContent>),
            )
            .add_systems(
                PostUpdate,
                tick_clock
                    .after(crate::weather_air::step)
                    .run_if(crate::atmosphere::weather_on),
            );
    }
}
