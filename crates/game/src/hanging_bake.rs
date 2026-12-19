//! Offline and Studio surface-measure bake for hanging plants (`hanging`).
//!
//! Reads the area's reshaped wall meshes (`wall_bake::WallShapes`) and any
//! `mesh` hosts (such as KOTOR's tree trunks), samples them deterministically
//! by area, and computes the 15 surface measures on all cores into a cached
//! `Field` (`flora/<area>.hanging.field.bin`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use asset_odyssey::model::MeshIr;
use asset_odyssey::texture::TextureIr;
use bevy::math::{Mat4, Vec2, Vec3};

use crate::area_data::AreaData;
use crate::floor_bake::FloorShapes;
use crate::flora_rules::smooth;
use crate::hanging::{
    BakeKey, Field, FieldKey, FieldSample, HangingBake, HangingRules, HostSource, KindShape,
    LoadedHanging, M_CREASE, M_DROP, M_FLOOR, M_GIRTH, M_HEIGHT, M_LEDGE, M_LIP, M_ROOF, M_SHADE,
    M_SKY, M_TOP, M_TRUNK, M_UP, M_WALK, M_WATER, MEASURES, PlacedHold, PlacedStrand, StrandJoint,
};
use crate::viewer::{Placed, RoomView};
use crate::wall_bake::{Key, WallShapes, hash_mesh, room_meshes};
use crate::wall_shape::on_all_cores;

/// Maximum distance reported for distance measures (`floor`, `drop`, `top`,
/// `water`, `walk`), in metres.
const MAX_DIST_M: f32 = 20.0;
/// Maximum upward reach for the `roof` overhang test, in metres.
const ROOF_REACH_M: f32 = 3.0;
/// Maximum ray length for the 16 `sky` visibility rays, in metres.
const SKY_REACH_M: f32 = 40.0;
/// Maximum ledge width measured, in metres.
const MAX_LEDGE_M: f32 = 2.5;
/// Voxel size for horizontal ledge-width probes, in metres.
const LEDGE_STEP_M: f32 = 0.10;

/// Everything `bake_field` needs of an area.
pub struct HangingInputs {
    pub rooms: Vec<RoomView>,
    pub models: Vec<Placed>,
    pub area_data: Arc<AreaData>,
    /// Walkable triangles in game space (Z up).
    pub walk_faces: Vec<[Vec3; 3]>,
    /// Drawn water triangles in game space (Z up).
    pub water_faces: Vec<[Vec3; 3]>,
    /// Lightmap textures referenced by the rooms' drawn meshes (including
    /// replacement and baked lightmaps), keyed in lowercase.
    pub lightmaps: BTreeMap<String, TextureIr>,
    /// Lowercase diffuse textures whose faces are transparent/alpha-cutout or
    /// water (excluded from `mesh` hosts and solid occluders).
    pub transparent_textures: HashSet<String>,
    /// Reshaped rock wall meshes (`surface/shapes/<area>.bin` or Studio's
    /// in-memory `WallShapes`).
    pub wall_shapes: Option<Arc<WallShapes>>,
    /// Shaped floor meshes (`ground/<area>.shape.bin`), when present.
    pub floor_shapes: Option<Arc<FloorShapes>>,
    /// The bark of the trunks and its shaped trees (`surface/shapes/<area>-bark.bin`),
    /// when the area has a bark. A tree is drawn with the bark's shape, so the
    /// plants on it are placed on that shape.
    pub bark: Option<(crate::surface_bark::Bark, Arc<crate::bark_bake::BarkShapes>)>,
}

/// The tree `part` as the bark draws it, from the bark's shape bake, when the
/// bark takes it and the bake holds it.
fn bark_shaped(inputs: &HangingInputs, part: &MeshIr, node: &str, to_game: Mat4) -> Option<MeshIr> {
    let (bark, shapes) = inputs.bark.as_ref()?;
    if !bark.takes(part.texture.as_deref(), node) {
        return None;
    }
    let entry = shapes.entry(bark, part, to_game)?;
    let mut mesh = part.clone();
    mesh.positions.clone_from(&entry.positions);
    mesh.normals.clone_from(&entry.normals);
    mesh.uv1.clone_from(&entry.uv1);
    mesh.uv2.clone_from(&entry.uv2);
    mesh.indices.clone_from(&entry.indices);
    Some(mesh)
}

/// Summary of a field bake.
#[derive(Clone, Debug)]
pub struct FieldReport {
    pub host_triangles: usize,
    pub occluder_triangles: usize,
    pub samples: usize,
    pub took_ms: u64,
    /// Per-measure `(min, p50, p90, max)` across all samples.
    pub stats: [(f32, f32, f32, f32); MEASURES.len()],
}

struct HostTri {
    corners: [Vec3; 3],
    normals: [Vec3; 3],
    uv2: [[f32; 2]; 3],
    contact: [f32; 3],
    area: f32,
    host: u16,
    room: u16,
    lightmap: u16,
    /// Trunk component index (`u32::MAX` for non-trunk hosts).
    trunk_id: u32,
}

struct TrunkStats {
    min_z: f32,
    /// 0.25 m Z-bin -> `(sum_x, sum_y, weight)` for axis estimation.
    bins: HashMap<i32, (f64, f64, f64)>,
}

impl TrunkStats {
    fn axis_xy(&self, z: f32) -> Option<Vec2> {
        let bin = (z / 0.25).floor() as i32;
        let (mut sx, mut sy, mut sw) = (0.0f64, 0.0f64, 0.0f64);
        for d in -1..=1 {
            if let Some(&(x, y, w)) = self.bins.get(&(bin + d)) {
                sx += x;
                sy += y;
                sw += w;
            }
        }
        (sw > 1.0e-6).then(|| Vec2::new((sx / sw) as f32, (sy / sw) as f32))
    }
}

/// Computes the surface measure field for `rules` over `inputs`.
pub fn bake_field(
    rules: &HangingRules,
    inputs: &HangingInputs,
) -> Result<(Field, FieldReport), String> {
    let started = Instant::now();
    let needs_wall_bake = rules
        .hosts
        .iter()
        .any(|h| h.from == HostSource::WallBake);
    let wall_shapes = inputs.wall_shapes.as_deref();
    if needs_wall_bake && !wall_shapes.is_some_and(WallShapes::baked) {
        let area = inputs.area_data.area();
        return Err(format!(
            "the hanging rules use `from = \"wall-bake\"`, but {area} has no valid wall shape bake; run `kjk bake-walls {area} --profile PROFILE.toml` first"
        ));
    }

    let mut room_names: Vec<String> = Vec::with_capacity(inputs.rooms.len());
    let mut lm_table: Vec<String> = Vec::new();
    let mut lm_index: HashMap<String, u16> = HashMap::new();
    let mut intern_lm = |name: Option<&str>| -> u16 {
        let Some(name) = name else {
            return u16::MAX;
        };
        let key = name.to_ascii_lowercase();
        if let Some(&idx) = lm_index.get(&key) {
            return idx;
        }
        let idx = lm_table.len() as u16;
        lm_table.push(key.clone());
        lm_index.insert(key, idx);
        idx
    };

    let sky_rooms: Vec<String> = inputs
        .area_data
        .look()
        .and_then(|look| crate::look_file::Look::area(Some(&look)).map(|a| a.sky_rooms.clone()))
        .unwrap_or_else(Vec::new);

    let mut host_tris: Vec<HostTri> = Vec::new();
    let mut rock_tris: Vec<[Vec3; 3]> = Vec::new();
    let mut floor_tris: Vec<[Vec3; 3]> = Vec::new();
    let mut solid_tris: Vec<[Vec3; 3]> = Vec::new();
    let mut trunks: Vec<TrunkStats> = Vec::new();
    let mut wall_mesh_keys: Vec<Key> = Vec::new();

    for (room_idx, room) in inputs.rooms.iter().enumerate() {
        room_names.push(room.name.to_ascii_lowercase());
        if sky_rooms
            .iter()
            .any(|sky| sky.eq_ignore_ascii_case(&room.name))
        {
            continue;
        }
        let Some(model_idx) = room.model else {
            continue;
        };
        let room_walkable = !room.floor.is_empty();
        let placed = &inputs.models[model_idx];
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        let replaced = crate::replacement::draw_meshes(&inputs.area_data, &placed.ir, true);
        let parts: &[MeshIr] = replaced.as_deref().unwrap_or(&placed.ir.meshes);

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
            let bark_part = bark_shaped(inputs, part, node_name, to_game);
            if bark_part.is_some()
                && let Some((_, shapes)) = inputs.bark.as_ref()
            {
                wall_mesh_keys.push(shapes.entry_key(part, to_game));
            }
            let part = bark_part.as_ref().unwrap_or(part);
            let tex_lower = part.texture.as_deref().map(str::to_ascii_lowercase);
            let is_transparent = part.dangly.is_some()
                || part.alpha < 0.99
                || tex_lower
                    .as_deref()
                    .is_some_and(|t| inputs.transparent_textures.contains(t));

            // Check if this mesh is a reshaped rock wall.
            let is_rock_wall = wall_shapes
                .filter(|ws| ws.baked() && ws.shapes(part, node_name))
                .and_then(|ws| ws.entry_of(part, to_game));

            if let Some((mkey, entry)) = is_rock_wall {
                wall_mesh_keys.push(mkey);
                let has_uv2 = entry.uv2.len() == entry.positions.len();
                let has_contact = entry.contact.len() == entry.positions.len();
                let lm = if has_uv2 {
                    intern_lm(part.lightmap.as_deref())
                } else {
                    u16::MAX
                };
                // A tree the wall bake reshapes (its bark uses the cliff texture)
                // is still a trunk host, not rock.
                let trunk_host = node_name
                    .to_ascii_lowercase()
                    .contains("tree")
                    .then(|| {
                        rules.hosts.iter().position(|h| {
                            h.from == HostSource::Mesh
                                && h.is_trunk
                                && h.matches_mesh(part.texture.as_deref(), node_name)
                        })
                    })
                    .flatten();
                let trunk_id = if trunk_host.is_some() {
                    trunks.push(TrunkStats {
                        min_z: f32::INFINITY,
                        bins: HashMap::new(),
                    });
                    (trunks.len() - 1) as u32
                } else {
                    u32::MAX
                };
                let wall_host = trunk_host
                    .or_else(|| {
                        rules
                            .hosts
                            .iter()
                            .position(|h| h.from == HostSource::WallBake)
                    })
                    .map(|i| i as u16);

                for tri in entry.indices.as_chunks::<3>().0 {
                    let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                    if i0 >= entry.positions.len()
                        || i1 >= entry.positions.len()
                        || i2 >= entry.positions.len()
                    {
                        continue;
                    }
                    let p0 = to_game.transform_point3(Vec3::from_array(entry.positions[i0]));
                    let p1 = to_game.transform_point3(Vec3::from_array(entry.positions[i1]));
                    let p2 = to_game.transform_point3(Vec3::from_array(entry.positions[i2]));
                    let cross = (p1 - p0).cross(p2 - p0);
                    let area = 0.5 * cross.length();
                    if area < 1.0e-6 {
                        continue;
                    }
                    let corners = [p0, p1, p2];
                    let face_n = cross.normalize();
                    rock_tris.push(corners);
                    solid_tris.push(corners);
                    let contact = if has_contact {
                        [entry.contact[i0], entry.contact[i1], entry.contact[i2]]
                    } else {
                        [1.0; 3]
                    };
                    let avg_contact = (contact[0] + contact[1] + contact[2]) / 3.0;
                    // The wall bake's flat floor/soil apron (`contact < 0.35`)
                    // is ground beside the cliff, so include it in `floor_tris`.
                    if avg_contact < 0.35 && face_n.z > 0.55 {
                        floor_tris.push(corners);
                    }

                    if trunk_id != u32::MAX {
                        let stats = &mut trunks[trunk_id as usize];
                        let c = (p0 + p1 + p2) / 3.0;
                        stats.min_z = stats.min_z.min(p0.z).min(p1.z).min(p2.z);
                        let bin = (c.z / 0.25).floor() as i32;
                        let e = stats.bins.entry(bin).or_insert((0.0, 0.0, 0.0));
                        let w = f64::from(area);
                        e.0 += f64::from(c.x) * w;
                        e.1 += f64::from(c.y) * w;
                        e.2 += w;
                    }
                    if let Some(host) = wall_host {
                        let xform_n = |idx: usize| {
                            let n = entry
                                .normals
                                .get(idx)
                                .map(|n| to_game.transform_vector3(Vec3::from_array(*n)))
                                .unwrap_or(face_n);
                            n.try_normalize().unwrap_or(face_n)
                        };
                        let uv2 = if has_uv2 {
                            [entry.uv2[i0], entry.uv2[i1], entry.uv2[i2]]
                        } else {
                            [[0.0; 2]; 3]
                        };
                        host_tris.push(HostTri {
                            corners,
                            normals: [xform_n(i0), xform_n(i1), xform_n(i2)],
                            uv2,
                            contact,
                            area,
                            host,
                            room: room_idx as u16,
                            lightmap: lm,
                            trunk_id,
                        });
                    }
                }
                continue;
            }

            // Check if this mesh is a shaped floor.
            let shaped_floor = inputs
                .floor_shapes
                .as_deref()
                .filter(|fs| fs.baked() && fs.shapes(part))
                .and_then(|fs| fs.entry_of(part, to_game));

            if let Some(entry) = shaped_floor {
                for tri in entry.indices.as_chunks::<3>().0 {
                    let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                    if i0 >= entry.positions.len()
                        || i1 >= entry.positions.len()
                        || i2 >= entry.positions.len()
                    {
                        continue;
                    }
                    let p0 = to_game.transform_point3(Vec3::from_array(entry.positions[i0]));
                    let p1 = to_game.transform_point3(Vec3::from_array(entry.positions[i1]));
                    let p2 = to_game.transform_point3(Vec3::from_array(entry.positions[i2]));
                    let area = 0.5 * (p1 - p0).cross(p2 - p0).length();
                    if area < 1.0e-6 {
                        continue;
                    }
                    let corners = [p0, p1, p2];
                    floor_tris.push(corners);
                    solid_tris.push(corners);
                }
                continue;
            }

            if is_transparent {
                continue;
            }

            // Check if this opaque mesh matches any `from = "mesh"` host.
            let matched_host = rules
                .hosts
                .iter()
                .enumerate()
                .find(|(_, h)| {
                    h.from == HostSource::Mesh
                        && h.matches_mesh(part.texture.as_deref(), node_name)
                })
                .map(|(i, h)| (i as u16, h.is_trunk));

            let trunk_id = match matched_host {
                Some((_, true)) => {
                    let id = trunks.len() as u32;
                    trunks.push(TrunkStats {
                        min_z: f32::INFINITY,
                        bins: HashMap::new(),
                    });
                    id
                }
                _ => u32::MAX,
            };

            let has_uv2 = part.uv2.len() == part.positions.len();
            let lm = if has_uv2 {
                intern_lm(part.lightmap.as_deref())
            } else {
                u16::MAX
            };

            for tri in part.indices.as_chunks::<3>().0 {
                let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                if i0 >= part.positions.len()
                    || i1 >= part.positions.len()
                    || i2 >= part.positions.len()
                {
                    continue;
                }
                let p0 = to_game.transform_point3(Vec3::from_array(part.positions[i0]));
                let p1 = to_game.transform_point3(Vec3::from_array(part.positions[i1]));
                let p2 = to_game.transform_point3(Vec3::from_array(part.positions[i2]));
                let cross = (p1 - p0).cross(p2 - p0);
                let area = 0.5 * cross.length();
                if area < 1.0e-6 {
                    continue;
                }
                let corners = [p0, p1, p2];
                let face_n = cross.normalize();
                // Unlightmapped meshes of non-walkable rooms are sky domes and
                // far backdrops (`detail_bake`); leave them out of occluders.
                let is_sky_or_backdrop = !room_walkable && part.lightmap.is_none();
                if !is_sky_or_backdrop {
                    solid_tris.push(corners);
                    // Non-rock upward-ish room meshes act as floor fallback
                    // where no floor bake exists.
                    if matched_host.is_none() && face_n.z > 0.35 {
                        floor_tris.push(corners);
                    }
                }
                if let Some((host, is_trunk)) = matched_host {
                    let xform_n = |idx: usize| {
                        let n = part
                            .normals
                            .get(idx)
                            .map(|n| to_game.transform_vector3(Vec3::from_array(*n)))
                            .unwrap_or(face_n);
                        n.try_normalize().unwrap_or(face_n)
                    };
                    let uv2 = if has_uv2 {
                        [part.uv2[i0], part.uv2[i1], part.uv2[i2]]
                    } else {
                        [[0.0; 2]; 3]
                    };
                    if is_trunk {
                        let stats = &mut trunks[trunk_id as usize];
                        let c = (p0 + p1 + p2) / 3.0;
                        stats.min_z = stats.min_z.min(p0.z).min(p1.z).min(p2.z);
                        let bin = (c.z / 0.25).floor() as i32;
                        let entry = stats.bins.entry(bin).or_insert((0.0, 0.0, 0.0));
                        let w = f64::from(area);
                        entry.0 += f64::from(c.x) * w;
                        entry.1 += f64::from(c.y) * w;
                        entry.2 += w;
                    }
                    host_tris.push(HostTri {
                        corners,
                        normals: [xform_n(i0), xform_n(i1), xform_n(i2)],
                        uv2,
                        contact: [1.0; 3],
                        area,
                        host,
                        room: room_idx as u16,
                        lightmap: lm,
                        trunk_id,
                    });
                }
            }
        }
    }

    if host_tris.is_empty() {
        return Err("no host mesh matched the rules' [[hosts]]".into());
    }

    // Walkable faces also count as floor fallback (some areas have walkmesh
    // outside shaped floor meshes).
    floor_tris.extend(inputs.walk_faces.iter().copied());

    // Build FieldKey.
    wall_mesh_keys.sort();
    let wall_shapes_key = if let Some(ws) = wall_shapes.filter(|w| w.baked()) {
        let mut h = blake3::Hasher::new();
        h.update(&ws.area_key().all());
        for k in &wall_mesh_keys {
            h.update(k);
        }
        *h.finalize().as_bytes()
    } else {
        [0u8; 32]
    };
    let floor_shapes_key = inputs
        .floor_shapes
        .as_deref()
        .filter(|fs| fs.baked())
        .map_or([0u8; 32], |fs| fs.area_key().all());
    let rooms_key = rooms_key(&inputs.rooms, &inputs.models, &inputs.area_data);
    let key = FieldKey {
        wall_shapes: wall_shapes_key,
        floor_shapes: floor_shapes_key,
        hosts: rules.field_hosts_key(),
        rooms: rooms_key,
    };

    // Deterministically sample host triangles at `rules.sample_density` per m².
    let mut raw_samples: Vec<(FieldSample, u32)> = Vec::new();
    for (tri_idx, tri) in host_tris.iter().enumerate() {
        let expected = tri.area * rules.sample_density;
        let base = expected.floor() as u32;
        let frac = expected - base as f32;
        let seed = hash_tri(&tri.corners, tri_idx as u32);
        let extra = u32::from(rand01(seed) < frac);
        let count = (base + extra).min(64);
        for k in 0..count {
            let s0 = rand01(hash_u32(seed ^ k.wrapping_mul(0x9e37_79b9)));
            let s1 = rand01(hash_u32(seed ^ k.wrapping_mul(0x85eb_ca6b) ^ 0x27d4_eb2d));
            let r = s0.sqrt();
            let u = 1.0 - r;
            let v = r * (1.0 - s1);
            let w = r * s1;
            let pos = tri.corners[0] * u + tri.corners[1] * v + tri.corners[2] * w;
            let norm = (tri.normals[0] * u + tri.normals[1] * v + tri.normals[2] * w)
                .try_normalize()
                .unwrap_or(Vec3::Z);
            let uv2 = [
                tri.uv2[0][0] * u + tri.uv2[1][0] * v + tri.uv2[2][0] * w,
                tri.uv2[0][1] * u + tri.uv2[1][1] * v + tri.uv2[2][1] * w,
            ];
            let contact = tri.contact[0] * u + tri.contact[1] * v + tri.contact[2] * w;
            raw_samples.push((
                FieldSample {
                    position: pos.to_array(),
                    normal: norm.to_array(),
                    contact,
                    host: tri.host,
                    room: tri.room,
                    lightmap: tri.lightmap,
                    uv2,
                    measures: [0.0; MEASURES.len()],
                },
                tri.trunk_id,
            ));
        }
    }

    // Build spatial acceleration structures.
    let solid_bvh = Bvh::build(&solid_tris);
    let solid_grid2d = Grid2D::build(&solid_tris, 1.0);
    let rock_grid2d = Grid2D::build(&rock_tris, 0.5);
    let floor_grid2d = Grid2D::build(&floor_tris, 1.0);
    let walk_grid2d = Grid2D::build(&inputs.walk_faces, 2.0);
    let water_grid2d = Grid2D::build(&inputs.water_faces, 2.0);

    // 3D grid of area-uniform samples (0.5 m cells) for `up`, `crease`, `lip`.
    let sample_grid = SampleGrid::build(&raw_samples, 0.5);
    let sky_dirs = fibonacci_hemisphere(24);

    // Resolve lightmap lookup table for `shade`.
    let lm_textures: Vec<Option<&TextureIr>> = lm_table
        .iter()
        .map(|name| inputs.lightmaps.get(name))
        .collect();

    // Pass 1: compute 14 of the 15 measures (all except `ledge`) in parallel.
    let sample_count = raw_samples.len();
    let pass1 = on_all_cores(sample_count, 512, |idx| {
        let (sample, trunk_id) = raw_samples[idx];
        let p = Vec3::from_array(sample.position);
        let n = Vec3::from_array(sample.normal);
        let is_trunk = rules
            .hosts
            .get(usize::from(sample.host))
            .is_some_and(|h| h.is_trunk);

        // 1. Local neighborhood queries over uniform samples (`up`, `crease`, `lip`).
        let (n_smooth, crease, lip_turn, has_above) = sample_grid.local_shape(p, n, sample.host);
        let up = n_smooth.z.clamp(-1.0, 1.0);

        // 2. Vertical rays (`floor`, `drop`, `roof`, `top`).
        let probe = p + n * 0.03;
        let horiz = Vec2::new(n.x, n.y).try_normalize().unwrap_or(Vec2::ZERO);
        let floor_hit = floor_grid2d
            .ray_down(probe.x, probe.y, probe.z + 0.50, MAX_DIST_M + 0.50)
            .or_else(|| {
                (horiz.length_squared() > 0.0)
                    .then(|| {
                        let q = p.truncate() + horiz * 0.65;
                        floor_grid2d.ray_down(q.x, q.y, probe.z + 0.50, MAX_DIST_M + 0.50)
                    })
                    .flatten()
            })
            .or_else(|| {
                (horiz.length_squared() > 0.0)
                    .then(|| {
                        let q = p.truncate() + horiz * 1.50;
                        floor_grid2d.ray_down(q.x, q.y, probe.z + 0.50, MAX_DIST_M + 0.50)
                    })
                    .flatten()
            })
            .or_else(|| floor_grid2d.nearest_below_z(p, 8.0, 0.50));
        let floor_d = floor_hit.map_or(MAX_DIST_M, |hit_z| (p.z - hit_z).clamp(0.0, MAX_DIST_M));

        let drop_d = solid_grid2d
            .ray_down(probe.x, probe.y, probe.z - 0.01, MAX_DIST_M)
            .map_or(MAX_DIST_M, |hit_z| (p.z - hit_z).clamp(0.0, MAX_DIST_M));

        let top_d = if is_trunk {
            MAX_DIST_M
        } else {
            rock_grid2d
                .max_z_within(p.x, p.y, 0.5)
                .map_or(0.0, |max_z| (max_z - p.z).clamp(0.0, MAX_DIST_M))
        };

        // Step 0.28 m outward horizontally so tiny 10 cm strata bumps on a
        // vertical wall do not read as overhangs; real overhangs, arches and
        // cave roofs extend further out.
        let roof_probe = p + Vec3::new(horiz.x, horiz.y, 0.0) * 0.28 + Vec3::Z * 0.05;
        let roof_hit = solid_grid2d
            .ray_up(roof_probe.x, roof_probe.y, roof_probe.z, ROOF_REACH_M)
            .is_some();
        let roof = if up < -0.25 || roof_hit { 1.0 } else { 0.0 };

        // Combine local convex downward turn with open canyon rim edge.
        let open_rim = if !is_trunk && !has_above {
            smooth(0.35, 0.05, top_d) * smooth(0.5, 1.5, drop_d) * smooth(-0.35, 0.0, up)
        } else {
            0.0
        };
        let lip = lip_turn.max(open_rim).clamp(0.0, 1.0);

        // 3. Sky visibility (16 upper-hemisphere rays).
        let sky_orig = p + n * 0.05;
        let mut open_rays = 0u32;
        for &dir in &sky_dirs {
            if dir.dot(n) <= 0.02 {
                continue;
            }
            if !solid_bvh.any_hit(sky_orig, dir, 0.04, SKY_REACH_M) {
                open_rays += 1;
            }
        }
        let sky = open_rays as f32 / sky_dirs.len() as f32;

        // 4. Baked light luminance (converted to `shade` below after area ranking,
        // or `1 - sky` fallback).
        let lm_luma = (sample.lightmap != u16::MAX)
            .then(|| lm_textures.get(usize::from(sample.lightmap)).copied().flatten())
            .flatten()
            .and_then(|tex| crate::grass_blades::light_at(tex, sample.uv2));

        // 5. Distance to walkable ground (2D XY) and water (3D).
        let walk_d = walk_grid2d.nearest_2d(p.truncate(), MAX_DIST_M);
        let water_d = water_grid2d.nearest_3d(p, MAX_DIST_M);

        // 6. Trunk measures.
        let (trunk, height, girth) = if is_trunk && (trunk_id as usize) < trunks.len() {
            let stats = &trunks[trunk_id as usize];
            let h = (p.z - stats.min_z).max(0.0);
            let g = stats
                .axis_xy(p.z)
                .map_or(0.0, |axis| p.truncate().distance(axis));
            (1.0, h, g)
        } else {
            (0.0, 0.0, 0.0)
        };

        let mut m = [0.0f32; MEASURES.len()];
        m[M_UP] = up;
        m[M_FLOOR] = floor_d;
        m[M_DROP] = drop_d;
        m[M_LIP] = lip;
        m[M_TOP] = top_d;
        m[M_ROOF] = roof;
        m[M_CREASE] = crease;
        m[M_SKY] = sky;
        m[M_WATER] = water_d;
        m[M_WALK] = walk_d;
        m[M_TRUNK] = trunk;
        m[M_HEIGHT] = height;
        m[M_GIRTH] = girth;
        (m, lm_luma)
    });

    // Convert lightmap luminance to `shade` (0 bright, 1 dark) using the 95th
    // percentile luminance across lightmapped samples so SDR and HDR lightmaps
    // both map cleanly to [0, 1].
    let mut lumas: Vec<f32> = pass1.iter().filter_map(|(_, l)| *l).collect();
    lumas.sort_by(f32::total_cmp);
    let bright_ref = if lumas.is_empty() {
        1.0
    } else {
        lumas[(lumas.len() * 95 / 100).min(lumas.len() - 1)].max(0.05)
    };

    let mut samples: Vec<FieldSample> = raw_samples
        .into_iter()
        .zip(pass1)
        .map(|((mut s, _), (mut m, luma))| {
            m[M_SHADE] = match luma {
                Some(l) => (1.0 - (l / bright_ref).clamp(0.0, 1.0)).clamp(0.0, 1.0),
                None => (1.0 - m[M_SKY]).clamp(0.0, 1.0),
            };
            s.measures = m;
            s
        })
        .collect();

    // Pass 2: rasterize upward-facing elevated rock triangles (`contact >= 0.45`
    // and at least 0.45 m above the floor) onto a 0.10 m voxel grid and measure
    // connected ledge width (`ledge`, in metres). Floor banks are kept out.
    let ledge_grid = LedgeGrid::build(&host_tris, &floor_grid2d);
    let ledges = on_all_cores(samples.len(), 512, |idx| {
        let s = &samples[idx];
        if s.contact < 0.45 || s.measures[M_FLOOR] < 0.45 {
            return 0.0;
        }
        let up = s.measures[M_UP];
        let lip = s.measures[M_LIP];
        if up <= 0.55 && lip <= 0.20 {
            return 0.0;
        }
        let p = Vec3::from_array(s.position);
        let n = Vec3::from_array(s.normal);
        ledge_grid.width_at(p, n, up > 0.55)
    });
    for (s, l) in samples.iter_mut().zip(ledges) {
        s.measures[M_LEDGE] = l;
    }

    // Collect summary statistics per measure.
    let mut stats = [(0.0f32, 0.0f32, 0.0f32, 0.0f32); MEASURES.len()];
    for (m_idx, slot) in stats.iter_mut().enumerate() {
        let mut vals: Vec<f32> = samples.iter().map(|s| s.measures[m_idx]).collect();
        vals.sort_by(f32::total_cmp);
        if !vals.is_empty() {
            let n = vals.len();
            *slot = (
                vals[0],
                vals[n / 2],
                vals[(n * 90 / 100).min(n - 1)],
                vals[n - 1],
            );
        }
    }

    let took_ms = started.elapsed().as_millis() as u64;
    let report = FieldReport {
        host_triangles: host_tris.len(),
        occluder_triangles: solid_tris.len(),
        samples: samples.len(),
        took_ms,
        stats,
    };
    let field = Field {
        key,
        took_ms,
        rooms: room_names,
        lightmaps: lm_table,
        samples,
    };
    Ok((field, report))
}

/// Summary of a hold-placement and strand-growth pass (`place_holds`).
#[derive(Clone, Debug)]
pub struct HoldsReport {
    pub total_holds: usize,
    pub per_kind: Vec<(String, usize)>,
    pub per_layer: Vec<(String, usize)>,
    /// Per kind: how many strands grew and their total length in metres.
    pub strands_per_kind: Vec<(String, usize, f32)>,
    pub max_gap_m: f32,
    pub strands: usize,
    pub joints: usize,
    pub touching_joints: usize,
    pub free_joints: usize,
    pub avg_strand_m: f32,
    pub max_strand_m: f32,
    pub took_ms: u64,
}

/// The bark of the trunks and its shaped trees, as the bake's keys read them.
pub type BarkRef<'a> = Option<(&'a crate::surface_bark::Bark, &'a crate::bark_bake::BarkShapes)>;

impl HangingInputs {
    /// The bark of the trunks and its shaped trees, for the bake's keys.
    pub fn bark_ref(&self) -> BarkRef<'_> {
        self.bark.as_ref().map(|(bark, shapes)| (bark, shapes.as_ref()))
    }
}

fn wall_shapes_key(
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &AreaData,
    wall_shapes: Option<&WallShapes>,
    bark: BarkRef<'_>,
) -> Key {
    let Some(ws) = wall_shapes.filter(|w| w.baked()) else {
        return [0u8; 32];
    };
    let mut wall_mesh_keys: Vec<Key> = Vec::new();
    for room in rooms {
        let Some(model_idx) = room.model else {
            continue;
        };
        let placed = &models[model_idx];
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        let replaced = crate::replacement::draw_meshes(area_data, &placed.ir, true);
        let parts: &[MeshIr] = replaced.as_deref().unwrap_or(&placed.ir.meshes);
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
            if let Some((bark, shapes)) = bark
                && bark.takes(part.texture.as_deref(), node_name)
                && shapes.entry(bark, part, to_game).is_some()
            {
                wall_mesh_keys.push(shapes.entry_key(part, to_game));
                continue;
            }
            if !ws.shapes(part, node_name) {
                continue;
            }
            if let Some((mkey, _)) = ws.entry_of(part, to_game) {
                wall_mesh_keys.push(mkey);
            }
        }
    }
    wall_mesh_keys.sort();
    let mut h = blake3::Hasher::new();
    h.update(&ws.area_key().all());
    for k in &wall_mesh_keys {
        h.update(k);
    }
    *h.finalize().as_bytes()
}

fn floor_shapes_key(floor_shapes: Option<&FloorShapes>) -> Key {
    floor_shapes
        .filter(|fs| fs.baked())
        .map_or([0u8; 32], |fs| fs.area_key().all())
}

/// The hash of the rooms' meshes and of the meshes that mods' room
/// replacements and room parts draw in their place, so that a new trunk part
/// makes the field and the bake stale.
fn rooms_key(rooms: &[RoomView], models: &[Placed], area_data: &AreaData) -> Key {
    let mut h = blake3::Hasher::new();
    for rm in room_meshes(rooms, models) {
        hash_mesh(&mut h, &rm);
    }
    for room in rooms {
        let Some(placed) = room.model.and_then(|i| models.get(i)) else {
            continue;
        };
        let Some(drawn) = crate::replacement::draw_meshes(area_data, &placed.ir, true) else {
            continue;
        };
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        for part in drawn.iter() {
            let to_game = frame * rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY);
            hash_mesh(&mut h, &crate::wall_shape::RoomMesh { part, to_game });
        }
    }
    *h.finalize().as_bytes()
}

/// Computes the expected `FieldKey` for an area's current inputs so `kjk
/// bake-hanging` can reuse a cached `flora/<area>.hanging.field.bin` when only
/// the rules changed.
pub fn field_key(
    rules: &HangingRules,
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &AreaData,
    wall_shapes: Option<&WallShapes>,
    floor_shapes: Option<&FloorShapes>,
    bark: BarkRef<'_>,
) -> FieldKey {
    FieldKey {
        wall_shapes: wall_shapes_key(rooms, models, area_data, wall_shapes, bark),
        floor_shapes: floor_shapes_key(floor_shapes),
        hosts: rules.field_hosts_key(),
        rooms: rooms_key(rooms, models, area_data),
    }
}

/// Computes the expected `BakeKey` for an area's current inputs.
pub fn bake_key(
    rules: &HangingRules,
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &AreaData,
    wall_shapes: Option<&WallShapes>,
    floor_shapes: Option<&FloorShapes>,
    bark: BarkRef<'_>,
) -> BakeKey {
    BakeKey {
        wall_shapes: wall_shapes_key(rooms, models, area_data, wall_shapes, bark),
        floor_shapes: floor_shapes_key(floor_shapes),
        rules: rules.bake_rules_key(),
        rooms: rooms_key(rooms, models, area_data),
    }
}

/// Loads and validates `flora/<area>.hanging.bin` against the area's current
/// rules, wall bake, floor bake and rooms. Returns `None` (logging one clear
/// warning) when the bake is missing, unreadable or stale.
#[allow(clippy::too_many_arguments)]
pub fn load_bake(
    rules: &HangingRules,
    bake_file: Option<&Path>,
    rooms: &[RoomView],
    models: &[Placed],
    area_data: &AreaData,
    wall_shapes: Option<&WallShapes>,
    floor_shapes: Option<&FloorShapes>,
    bark: BarkRef<'_>,
) -> Option<LoadedHanging> {
    let area = area_data.area();
    let Some(file) = bake_file else {
        bevy::log::warn!(
            "hanging: {area} has flora/{area}.hanging.toml, but no flora/{area}.hanging.bin; run `kjk bake-hanging {area} --profile PROFILE.toml`"
        );
        return None;
    };
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(why) => {
            bevy::log::warn!(
                "hanging: could not read {}: {why}; run `kjk bake-hanging {area} --profile PROFILE.toml`",
                file.display()
            );
            return None;
        }
    };
    let bake = match HangingBake::decode(&bytes) {
        Ok(b) => b,
        Err(why) => {
            bevy::log::warn!(
                "hanging: {}: {why}; run `kjk bake-hanging {area} --profile PROFILE.toml`",
                file.display()
            );
            return None;
        }
    };
    let expected = bake_key(rules, rooms, models, area_data, wall_shapes, floor_shapes, bark);
    if bake.key != expected {
        let changed = expected.changes(&bake.key).join(", ");
        bevy::log::warn!(
            "hanging: {} is stale ({changed} changed); run `kjk bake-hanging {area} --profile PROFILE.toml`",
            file.display()
        );
        return None;
    }
    let note = format!(
        "hanging: {area}: loaded {} holds across {} kinds from {} (max surface gap {:.2} mm)",
        bake.holds.len(),
        bake.kind_names.len(),
        file.display(),
        bake.max_gap_m * 1000.0
    );
    bevy::log::info!("{note}");
    Some(LoadedHanging {
        rules: rules.clone(),
        bake,
        note,
    })
}

/// Evaluates `rules.layers` over a cached `field` to produce placed holds and
/// verifies every hold's 3D distance to the shaped host triangles.
pub fn place_holds(
    rules: &HangingRules,
    field: &Field,
    inputs: &HangingInputs,
) -> Result<(HangingBake, HoldsReport), String> {
    let started = Instant::now();
    let mut holds: Vec<PlacedHold> = Vec::new();
    let mut per_kind_counts = vec![0usize; rules.kinds.len()];
    let mut per_layer: Vec<(String, usize)> = Vec::with_capacity(rules.layers.len());

    for (layer_idx, layer) in rules.layers.iter().enumerate() {
        let kind = &rules.kinds[layer.kind];
        let mut accepted: Vec<(u32, usize, u32)> = on_all_cores(field.samples.len(), 512, |idx| {
            let s = &field.samples[idx];
            if let Some(h) = layer.host
                && usize::from(s.host) != h
            {
                return None;
            }
            if s.contact < layer.min_contact {
                return None;
            }
            if layer.clearance_m > 0.0
                && s.measures[M_WALK] < 0.25
                && s.measures[M_FLOOR] < layer.clearance_m
            {
                return None;
            }
            let pos = Vec3::from_array(s.position);
            let slots = rules.eval_vars(&s.measures, pos);
            let weight = layer.when.eval_3d(&slots, pos).clamp(0.0, 1.0);
            if weight <= 0.0 {
                return None;
            }
            let prob = (weight * layer.density / rules.sample_density).clamp(0.0, 1.0);
            let q = (pos * 100.0).round().as_ivec3();
            let seed = hash_u32(
                (q.x as u32).wrapping_mul(0x8da6_b343)
                    ^ (q.y as u32).wrapping_mul(0xd816_3841)
                    ^ (q.z as u32).wrapping_mul(0x517c_c1b7)
                    ^ (idx as u32).wrapping_mul(0x9e37_79b9)
                    ^ layer.seed.wrapping_mul(0x85eb_ca6b)
                    ^ (layer_idx as u32).wrapping_mul(0x27d4_eb2d),
            );
            if rand01(seed) >= prob {
                return None;
            }
            let priority = hash_u32(seed ^ 0x517c_c1b7);
            Some((priority, idx, seed))
        })
        .into_iter()
        .flatten()
        .collect();

        // Sort deterministically by hash priority so spacing rejection never
        // introduces streaks along triangle order.
        accepted.sort_unstable_by_key(|&(prio, idx, _)| (prio, idx));

        let spacing = layer.spacing_m.max(0.05);
        let spacing_sq = spacing * spacing;
        let mut grid: HashMap<[i32; 3], Vec<Vec3>> = HashMap::new();
        let mut kept = 0usize;

        for (_, idx, seed) in accepted {
            let s = &field.samples[idx];
            let p = Vec3::from_array(s.position);
            let cx = (p.x / spacing).floor() as i32;
            let cy = (p.y / spacing).floor() as i32;
            let cz = (p.z / spacing).floor() as i32;
            let mut too_close = false;
            'check: for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(list) = grid.get(&[cx + dx, cy + dy, cz + dz]) {
                            for &other in list {
                                if p.distance_squared(other) < spacing_sq {
                                    too_close = true;
                                    break 'check;
                                }
                            }
                        }
                    }
                }
            }
            if too_close || rules.clears.iter().any(|c| c.holds(p)) {
                continue;
            }
            grid.entry([cx, cy, cz]).or_default().push(p);

            let n = Vec3::from_array(s.normal)
                .try_normalize()
                .unwrap_or(Vec3::Z);
            let up = if kind.lean >= 0.0 {
                n.lerp(Vec3::Z, kind.lean)
            } else {
                n.lerp(-Vec3::Z, -kind.lean)
            }
            .try_normalize()
            .unwrap_or(if kind.lean < 0.0 { -Vec3::Z } else { Vec3::Z });

            let r_scale = rand01(seed ^ 0x1b87_3593);
            let r_len = rand01(seed ^ 0x2c1b_3c6d);
            // Rich bimodal mix: plenty of short/medium wispy shoots plus long trailing curtains.
            let r_len_shaped = if r_len < 0.45 {
                (r_len / 0.45) * 0.38
            } else {
                0.38 + ((r_len - 0.45) / 0.55).powf(0.85) * 0.62
            };
            let r_yaw = rand01(seed ^ 0x3a5d_7e2b);
            let scale = kind.scale[0] + (kind.scale[1] - kind.scale[0]) * r_scale;
            let length_m = kind.length_m[0] + (kind.length_m[1] - kind.length_m[0]) * r_len_shaped;
            let yaw = r_yaw * std::f32::consts::TAU;

            holds.push(PlacedHold {
                position: s.position,
                normal: n.to_array(),
                up: up.to_array(),
                standoff_m: kind.standoff_m,
                scale,
                length_m,
                yaw,
                kind: layer.kind as u16,
                host: s.host,
                room: s.room,
                lightmap: s.lightmap,
                uv2: s.uv2,
                sky: s.measures[M_SKY],
                surface_gap_m: 0.0,
                seed,
            });
            kept += 1;
        }
        per_kind_counts[layer.kind] += kept;
        per_layer.push((layer.name.clone(), kept));
    }

    let max_gap_m = verify_hold_gaps(&mut holds, rules, inputs);
    let (mut strands, joints, strand_stats) = grow_strands(rules, &holds, inputs);
    light_trunk_strands(rules, field, &holds, &mut strands, &joints);
    let key = BakeKey {
        wall_shapes: field.key.wall_shapes,
        floor_shapes: field.key.floor_shapes,
        rules: rules.bake_rules_key(),
        rooms: field.key.rooms,
    };
    let took_ms = started.elapsed().as_millis() as u64;
    let per_kind: Vec<(String, usize)> = rules
        .kinds
        .iter()
        .zip(per_kind_counts)
        .map(|(k, c)| (k.name.clone(), c))
        .collect();
    let kind_names: Vec<String> = rules.kinds.iter().map(|k| k.name.clone()).collect();
    let mut grown = vec![(0usize, 0.0f32); rules.kinds.len()];
    for strand in &strands {
        if let Some(g) = grown.get_mut(usize::from(strand.kind)) {
            g.0 += 1;
            g.1 += strand.length_m;
        }
    }
    let strands_per_kind = kind_names
        .iter()
        .zip(grown)
        .filter(|(_, (n, _))| *n > 0)
        .map(|(name, (n, m))| (name.clone(), n, m))
        .collect();
    let report = HoldsReport {
        total_holds: holds.len(),
        per_kind,
        per_layer,
        strands_per_kind,
        max_gap_m,
        strands: strands.len(),
        joints: joints.len(),
        touching_joints: strand_stats.0,
        free_joints: strand_stats.1,
        avg_strand_m: strand_stats.2,
        max_strand_m: strand_stats.3,
        took_ms,
    };
    let bake = HangingBake {
        key,
        took_ms,
        rooms: field.rooms.clone(),
        lightmaps: field.lightmaps.clone(),
        kind_names,
        holds,
        strands,
        joints,
        max_gap_m,
    };
    Ok((bake, report))
}

/// 3D spatial hash of shaped rock triangles near strand holds for fast
/// gravity-draping collision tests.
struct RockGrid3D {
    cell: f32,
    tris: Vec<([Vec3; 3], Vec3)>,
    /// What each triangle is (`TRI_*`).
    class: Vec<u8>,
    cells: HashMap<[i32; 3], Vec<u32>>,
}

/// A mesh that blocks hanging strands and that no climber walks on.
const TRI_OTHER: u8 = 0;
/// The wall bake's shaped rock.
const TRI_WALL: u8 = 1;
/// A trunk host's triangle that the wall bake reshaped. It blocks hanging strands.
const TRI_TRUNK_SHAPED: u8 = 2;
/// A trunk host's own triangle. Only climbers on trunks see it.
const TRI_TRUNK: u8 = 3;

impl RockGrid3D {
    fn nearest(&self, p: Vec3, max_dist: f32) -> Option<(Vec3, Vec3, f32)> {
        self.nearest_of(p, max_dist, |c| c != TRI_TRUNK)
    }

    /// The nearest point of the wall bake's rock alone.
    fn nearest_wall(&self, p: Vec3, max_dist: f32) -> Option<(Vec3, Vec3, f32)> {
        self.nearest_of(p, max_dist, |c| c == TRI_WALL)
    }

    /// The nearest point of a trunk host alone.
    fn nearest_trunk(&self, p: Vec3, max_dist: f32) -> Option<(Vec3, Vec3, f32)> {
        self.nearest_of(p, max_dist, |c| c >= TRI_TRUNK_SHAPED)
    }

    fn nearest_of(
        &self,
        p: Vec3,
        max_dist: f32,
        wanted: impl Fn(u8) -> bool,
    ) -> Option<(Vec3, Vec3, f32)> {
        let cx = (p.x / self.cell).floor() as i32;
        let cy = (p.y / self.cell).floor() as i32;
        let cz = (p.z / self.cell).floor() as i32;
        let mut best_d2 = max_dist * max_dist;
        let mut best: Option<(Vec3, Vec3)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(list) = self.cells.get(&[cx + dx, cy + dy, cz + dz]) else {
                        continue;
                    };
                    for &idx in list {
                        if !wanted(self.class[idx as usize]) {
                            continue;
                        }
                        let (tri, n) = &self.tris[idx as usize];
                        let q = closest_3d(p, tri);
                        let d2 = p.distance_squared(q);
                        if d2 < best_d2 {
                            best_d2 = d2;
                            best = Some((q, *n));
                        }
                    }
                }
            }
        }
        best.map(|(q, n)| (q, n, best_d2.sqrt()))
    }
}

/// Grows every downward-hanging `KindShape::Strand` hold under gravity,
/// draping over the shaped rock and stopping above the floor and walkways.
/// A strand's stem and leaves take one lightmap value, read at its hold. A
/// climber on a trunk often starts at the dark foot and climbs metres into the
/// light, so it takes the trunk's lightmap place at 30%, 55% or 80% of its
/// length instead, whichever of the three has the middle shade.
fn light_trunk_strands(
    rules: &HangingRules,
    field: &Field,
    holds: &[PlacedHold],
    strands: &mut [PlacedStrand],
    joints: &[StrandJoint],
) {
    const CELL: f32 = 0.25;
    let is_trunk = |host: u16| {
        rules
            .hosts
            .get(usize::from(host))
            .is_some_and(|h| h.is_trunk)
    };
    let cell_of = |p: Vec3| (p / CELL).floor().as_ivec3().to_array();
    let mut grid: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (idx, s) in field.samples.iter().enumerate() {
        if is_trunk(s.host) && s.lightmap != u16::MAX {
            grid.entry(cell_of(Vec3::from_array(s.position)))
                .or_default()
                .push(idx as u32);
        }
    }
    let nearest = |p: Vec3, host: u16| -> Option<&FieldSample> {
        let c = cell_of(p);
        let mut best: Option<(f32, &FieldSample)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(list) = grid.get(&[c[0] + dx, c[1] + dy, c[2] + dz]) else {
                        continue;
                    };
                    for &i in list {
                        let s = &field.samples[i as usize];
                        if s.host != host {
                            continue;
                        }
                        let d = p.distance_squared(Vec3::from_array(s.position));
                        if best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, s));
                        }
                    }
                }
            }
        }
        best.map(|(_, s)| s)
    };
    for strand in strands.iter_mut() {
        let Some(hold) = holds.get(strand.hold as usize) else {
            continue;
        };
        if !is_trunk(hold.host) {
            continue;
        }
        let first = strand.first_joint as usize;
        let count = usize::from(strand.joint_count);
        let Some(js) = joints.get(first..first + count) else {
            continue;
        };
        let mut picks: Vec<&FieldSample> = [0.30f32, 0.55, 0.80]
            .iter()
            .filter_map(|&t| {
                let j = js.iter().min_by(|a, b| {
                    (a.along - t).abs().total_cmp(&(b.along - t).abs())
                })?;
                nearest(Vec3::from_array(j.position), hold.host)
            })
            .collect();
        if picks.is_empty() {
            continue;
        }
        picks.sort_by(|a, b| a.measures[M_SHADE].total_cmp(&b.measures[M_SHADE]));
        let pick = picks[picks.len() / 2];
        strand.uv2 = pick.uv2;
        strand.lightmap = pick.lightmap;
    }
}

fn grow_strands(
    rules: &HangingRules,
    holds: &[PlacedHold],
    inputs: &HangingInputs,
) -> (Vec<PlacedStrand>, Vec<StrandJoint>, (usize, usize, f32, f32)) {
    let on_trunk = |h: &PlacedHold| {
        rules
            .hosts
            .get(usize::from(h.host))
            .is_some_and(|host| host.is_trunk)
    };
    let trunk_hosts: Vec<&crate::hanging::HostSpec> = rules
        .hosts
        .iter()
        .filter(|host| host.is_trunk && host.from == HostSource::Mesh)
        .collect();
    let strand_holds: Vec<usize> = holds
        .iter()
        .enumerate()
        .filter_map(|(idx, h)| {
            let k = rules.kinds.get(usize::from(h.kind))?;
            (k.shape == KindShape::Strand && (k.lean < 0.5 || on_trunk(h))).then_some(idx)
        })
        .collect();
    if strand_holds.is_empty() {
        return (Vec::new(), Vec::new(), (0, 0, 0.0, 0.0));
    }

    // Mark 1.0 m XY columns within 1.5 m of any strand hold so we only index
    // rock triangles that strands can actually touch.
    const COL_CELL: f32 = 1.0;
    let mut active_cols: HashMap<(i32, i32), (f32, f32)> = HashMap::new();
    for &h_idx in &strand_holds {
        let h = &holds[h_idx];
        let climbs = rules
            .kinds
            .get(usize::from(h.kind))
            .is_some_and(|k| k.lean >= 0.0);
        let z_hi = h.position[2] + if climbs { h.length_m + 0.8 } else { 0.8 };
        let z_lo = h.position[2] - h.length_m - 1.2;
        let cx = (h.position[0] / COL_CELL).floor() as i32;
        let cy = (h.position[1] / COL_CELL).floor() as i32;
        for dx in -2..=2 {
            for dy in -2..=2 {
                active_cols
                    .entry((cx + dx, cy + dy))
                    .and_modify(|(lo, hi)| {
                        *lo = lo.min(z_lo);
                        *hi = hi.max(z_hi);
                    })
                    .or_insert((z_lo, z_hi));
            }
        }
    }

    let sky_rooms: Vec<String> = inputs
        .area_data
        .look()
        .and_then(|look| crate::look_file::Look::area(Some(&look)).map(|a| a.sky_rooms.clone()))
        .unwrap_or_else(Vec::new);
    let wall_shapes = inputs.wall_shapes.as_deref();
    const ROCK_CELL: f32 = 0.50;
    let mut rock_tris: Vec<([Vec3; 3], Vec3)> = Vec::new();
    let mut rock_class: Vec<u8> = Vec::new();
    let mut rock_cells: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    let mut floor_tris: Vec<[Vec3; 3]> = inputs.walk_faces.clone();

    let mut insert_rock = |corners: [Vec3; 3], face_n: Vec3, class: u8| {
        let bmin = corners[0].min(corners[1]).min(corners[2]);
        let bmax = corners[0].max(corners[1]).max(corners[2]);
        let cx0 = (bmin.x / COL_CELL).floor() as i32;
        let cx1 = (bmax.x / COL_CELL).floor() as i32;
        let cy0 = (bmin.y / COL_CELL).floor() as i32;
        let cy1 = (bmax.y / COL_CELL).floor() as i32;
        let mut overlaps = false;
        'col: for cx in cx0..=cx1 {
            for cy in cy0..=cy1 {
                if let Some(&(zlo, zhi)) = active_cols.get(&(cx, cy))
                    && bmax.z >= zlo
                    && bmin.z <= zhi
                {
                    overlaps = true;
                    break 'col;
                }
            }
        }
        if !overlaps {
            return;
        }
        let x0 = (bmin.x / ROCK_CELL).floor() as i32;
        let x1 = (bmax.x / ROCK_CELL).floor() as i32;
        let y0 = (bmin.y / ROCK_CELL).floor() as i32;
        let y1 = (bmax.y / ROCK_CELL).floor() as i32;
        let z0 = (bmin.z / ROCK_CELL).floor() as i32;
        let z1 = (bmax.z / ROCK_CELL).floor() as i32;
        if (x1 - x0 + 1) * (y1 - y0 + 1) * (z1 - z0 + 1) > 128 {
            return;
        }
        let idx = rock_tris.len() as u32;
        rock_tris.push((corners, face_n));
        rock_class.push(class);
        for rx in x0..=x1 {
            for ry in y0..=y1 {
                for rz in z0..=z1 {
                    rock_cells.entry([rx, ry, rz]).or_default().push(idx);
                }
            }
        }
    };

    for room in &inputs.rooms {
        if sky_rooms
            .iter()
            .any(|sky| sky.eq_ignore_ascii_case(&room.name))
        {
            continue;
        }
        let Some(model_idx) = room.model else {
            continue;
        };
        let room_walkable = !room.floor.is_empty();
        let placed = &inputs.models[model_idx];
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        let replaced = crate::replacement::draw_meshes(&inputs.area_data, &placed.ir, true);
        let parts: &[MeshIr] = replaced.as_deref().unwrap_or(&placed.ir.meshes);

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
            let bark_part = bark_shaped(inputs, part, node_name, to_game);
            let part = bark_part.as_ref().unwrap_or(part);
            // A tree reshaped by the wall bake still blocks strands, but no
            // creeper climbs it: the trunks get their own dressing.
            let is_tree = node_name.to_ascii_lowercase().contains("tree");
            let is_trunk_host = trunk_hosts
                .iter()
                .any(|host| host.matches_mesh(part.texture.as_deref(), node_name));

            if let Some(ws) = wall_shapes
                && ws.baked()
                && ws.shapes(part, node_name)
                && let Some((_, entry)) = ws.entry_of(part, to_game)
            {
                let has_contact = entry.contact.len() == entry.positions.len();
                for tri in entry.indices.as_chunks::<3>().0 {
                    let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                    if i0 >= entry.positions.len()
                        || i1 >= entry.positions.len()
                        || i2 >= entry.positions.len()
                    {
                        continue;
                    }
                    let p0 = to_game.transform_point3(Vec3::from_array(entry.positions[i0]));
                    let p1 = to_game.transform_point3(Vec3::from_array(entry.positions[i1]));
                    let p2 = to_game.transform_point3(Vec3::from_array(entry.positions[i2]));
                    let cross = (p1 - p0).cross(p2 - p0);
                    let len = cross.length();
                    if len < 2.0e-6 {
                        continue;
                    }
                    let face_n = cross / len;
                    let corners = [p0, p1, p2];
                    let class = if !is_tree {
                        TRI_WALL
                    } else if is_trunk_host {
                        TRI_TRUNK_SHAPED
                    } else {
                        TRI_OTHER
                    };
                    insert_rock(corners, face_n, class);
                    if has_contact {
                        let avg_c =
                            (entry.contact[i0] + entry.contact[i1] + entry.contact[i2]) / 3.0;
                        if avg_c < 0.35 && face_n.z > 0.55 {
                            floor_tris.push(corners);
                        }
                    }
                }
                continue;
            }

            if let Some(fs) = inputs.floor_shapes.as_deref()
                && fs.baked()
                && fs.shapes(part)
                && let Some(entry) = fs.entry_of(part, to_game)
            {
                for tri in entry.indices.as_chunks::<3>().0 {
                    let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                    if i0 < entry.positions.len()
                        && i1 < entry.positions.len()
                        && i2 < entry.positions.len()
                    {
                        let p0 = to_game.transform_point3(Vec3::from_array(entry.positions[i0]));
                        let p1 = to_game.transform_point3(Vec3::from_array(entry.positions[i1]));
                        let p2 = to_game.transform_point3(Vec3::from_array(entry.positions[i2]));
                        floor_tris.push([p0, p1, p2]);
                    }
                }
                continue;
            }

            if !room_walkable && part.lightmap.is_none() {
                continue;
            }
            // Trees are not rock: a strand that touched a trunk would hug it.
            // Only the climbers on trunks see a trunk's own triangles.
            if is_tree {
                if is_trunk_host {
                    for tri in part.indices.as_chunks::<3>().0 {
                        let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                        if i0 >= part.positions.len()
                            || i1 >= part.positions.len()
                            || i2 >= part.positions.len()
                        {
                            continue;
                        }
                        let p0 = to_game.transform_point3(Vec3::from_array(part.positions[i0]));
                        let p1 = to_game.transform_point3(Vec3::from_array(part.positions[i1]));
                        let p2 = to_game.transform_point3(Vec3::from_array(part.positions[i2]));
                        let cross = (p1 - p0).cross(p2 - p0);
                        let len = cross.length();
                        if len >= 2.0e-6 {
                            insert_rock([p0, p1, p2], cross / len, TRI_TRUNK);
                        }
                    }
                }
                continue;
            }
            let tex_lower = part.texture.as_deref().map(str::to_ascii_lowercase);
            let is_transparent = part.dangly.is_some()
                || part.alpha < 0.99
                || tex_lower
                    .as_deref()
                    .is_some_and(|t| inputs.transparent_textures.contains(t));
            if is_transparent {
                continue;
            }
            for tri in part.indices.as_chunks::<3>().0 {
                let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                if i0 >= part.positions.len()
                    || i1 >= part.positions.len()
                    || i2 >= part.positions.len()
                {
                    continue;
                }
                let p0 = to_game.transform_point3(Vec3::from_array(part.positions[i0]));
                let p1 = to_game.transform_point3(Vec3::from_array(part.positions[i1]));
                let p2 = to_game.transform_point3(Vec3::from_array(part.positions[i2]));
                let cross = (p1 - p0).cross(p2 - p0);
                let len = cross.length();
                if len < 2.0e-6 {
                    continue;
                }
                let face_n = cross / len;
                let corners = [p0, p1, p2];
                insert_rock(corners, face_n, TRI_OTHER);
                if face_n.z > 0.35 {
                    floor_tris.push(corners);
                }
            }
        }
    }

    let rock_grid = RockGrid3D {
        cell: ROCK_CELL,
        tris: rock_tris,
        class: rock_class,
        cells: rock_cells,
    };
    let floor_grid2d = Grid2D::build(&floor_tris, 1.0);
    let walk_grid2d = Grid2D::build(&inputs.walk_faces, 2.0);

    const STEP: f32 = 0.16;
    let trace_one = |hold_idx: usize,
                     h: &PlacedHold,
                     start_p: Vec3,
                     start_n: Vec3,
                     radius: f32,
                     length_m: f32,
                     is_root: bool,
                     is_lip_mat: bool,
                     pure_creeper: bool,
                     wall_hugger: bool,
                     seed: u32,
                     init_vel: Vec2|
     -> Option<(PlacedStrand, Vec<StrandJoint>)> {
        let clearance = radius + if is_lip_mat { 0.008 } else { 0.010 };
        let max_steps = ((length_m / STEP).round() as usize).clamp(3, 63);
        let mut vel_xy = init_vel;

        let phase_x = rand01(seed ^ 0x41a7_39b1) * std::f32::consts::TAU;
        let phase_y = rand01(seed ^ 0x6c2f_8d13) * std::f32::consts::TAU;
        let phase_z = rand01(seed ^ 0x2b99_2ddf) * std::f32::consts::TAU;
        let drift_bias = (rand01(seed ^ 0x7a91_2e4f) - 0.5)
            * if is_lip_mat {
                0.85
            } else if pure_creeper {
                0.56
            } else if wall_hugger {
                0.38
            } else {
                0.42
            };
        let in_corridor = h.sky < 0.08;
        let meander_amp = if is_root {
            0.26
        } else if is_lip_mat {
            0.16
        } else if pure_creeper {
            0.14
        } else if wall_hugger {
            if in_corridor { 0.14 } else { 0.20 }
        } else if in_corridor {
            0.16
        } else {
            0.30
        };
        let out_wave_amp = if is_root {
            if in_corridor { 0.032 } else { 0.095 }
        } else if is_lip_mat {
            0.028
        } else if wall_hugger {
            if in_corridor { 0.014 } else { 0.032 }
        } else if in_corridor {
            0.020
        } else {
            0.095
        };
        let curl_freq = if is_root {
            0.34
        } else if is_lip_mat {
            0.38
        } else if wall_hugger {
            0.34
        } else {
            0.26
        } + rand01(seed ^ 0x91e1_0da5) * 0.24;

        let mut joints = Vec::with_capacity(max_steps + 1);
        joints.push(StrandJoint {
            position: start_p.to_array(),
            normal: start_n.to_array(),
            along: 0.0,
            touching: 1.0,
        });

        let mut cur = start_p;
        let mut prev_n = start_n;
        let mut total_len = 0.0f32;
        let mut stall = 0u32;
        let mut hugging = wall_hugger || is_lip_mat;
        let mut free_steps = 0u32;
        // The way out of the wall, along which a strand slides off a ledge or brow.
        let wall_out = Vec2::new(start_n.x, start_n.y)
            .try_normalize()
            .unwrap_or_else(|| {
                let ang = rand01(seed ^ 0x51a7_3319) * std::f32::consts::TAU;
                Vec2::new(ang.cos(), ang.sin())
            });
        let mut on_ledge;
        let mut ledge_steps = 0u32;

        for step_i in 1..=max_steps {
            let s = step_i as f32;
            let side_3d = prev_n
                .cross(Vec3::Z)
                .try_normalize()
                .unwrap_or(Vec3::X);
            let side_xy = Vec2::new(side_3d.x, side_3d.y);
            let out_xy = Vec2::new(prev_n.x, prev_n.y)
                .try_normalize()
                .unwrap_or(wall_out);

            // Multi-frequency 3D organic sinuous bend + botanical node kink.
            let kink_scale = if is_root {
                0.058
            } else if !hugging {
                0.042
            } else {
                0.030
            };
            let kink_side = (rand01(seed ^ (step_i as u32).wrapping_mul(0x9e37_79b9)) - 0.5) * kink_scale;
            let kink_out = (rand01(seed ^ (step_i as u32).wrapping_mul(0x85eb_ca6b)) - 0.5) * (kink_scale * 0.80);
            // When draping across a protruding rock shelf, bend noticeably sideways
            // along the shelf before spilling over its front lip so curtains visibly
            // rest and step across strata instead of falling like plumb lines.
            let ledge_sign = if (seed & 4) == 0 { 1.0 } else { -1.0 };
            let ledge_slide = if !is_root && (ledge_steps > 0 || prev_n.z > 0.18) {
                ledge_sign * 0.21
            } else {
                0.0
            };
            let ledge_boost = if hugging && prev_n.z > 0.16 { 2.10 } else { 1.0 };

            let tangent_wave = if hugging {
                ((s * curl_freq + phase_x).sin() * 0.65
                    + (s * curl_freq * 2.75 + phase_y).cos() * 0.35)
                    * meander_amp
                    * ledge_boost
                    + drift_bias * STEP * ledge_boost
                    + ledge_slide
                    + kink_side
            } else {
                // Free-hanging curtains curve organically in 3D instead of ruler-straight wires.
                ((s * curl_freq + phase_x).sin() * 0.58
                    + (s * curl_freq * 2.35 + phase_y).cos() * 0.42)
                    * meander_amp
                    + drift_bias * STEP
                    + kink_side
            };
            let normal_wave = if hugging {
                kink_out * 0.5
            } else {
                ((s * curl_freq * 0.88 + phase_z).cos() * 0.62
                    + (s * curl_freq * 2.15 + phase_x).sin() * 0.38)
                    * out_wave_amp
                    + kink_out
            };

            // On a horizontal brow top (lip mat) or a protruding rock shelf, roll
            // outward over the rock edge instead of driving straight into the stone.
            let frac = step_i as f32 / max_steps as f32;
            let lip_roll = is_lip_mat && prev_n.z > 0.32;
            let lip_flare = if is_lip_mat && frac > 0.65 {
                0.032 * (frac - 0.65) / 0.35
            } else {
                0.0
            };
            let dz = if lip_roll {
                -STEP * 0.34
            } else if ledge_steps > 0 && prev_n.z > 0.20 {
                -STEP * 0.34
            } else {
                -STEP
            };
            let roll_out = if lip_roll {
                out_xy * (STEP * 0.85)
            } else if ledge_steps > 0 && prev_n.z > 0.22 {
                wall_out * (STEP * 0.88)
            } else {
                Vec2::ZERO
            };

            let desired = Vec3::new(
                vel_xy.x + roll_out.x + side_xy.x * tangent_wave + out_xy.x * (normal_wave + lip_flare),
                vel_xy.y + roll_out.y + side_xy.y * tangent_wave + out_xy.y * (normal_wave + lip_flare),
                dz,
            )
            .try_normalize()
            .unwrap_or(-Vec3::Z)
                * STEP;
            let mut next = cur + desired;
            vel_xy *= if is_root { 0.82 } else if is_lip_mat { 0.78 } else { 0.74 };

            let search_r = if hugging { 0.50 } else { 0.32 };
            on_ledge = false;
            let (touching, joint_n, near_rock) =
                if let Some((closest, tri_n, dist)) = rock_grid.nearest(next, search_r) {
                    let signed = (next - closest).dot(tri_n);
                    let hug_target = closest + tri_n * clearance;
                    if dist < clearance || (dist < 0.16 && signed < clearance) {
                        next = hug_target;
                        let seg = next - cur;
                        let seg_len = seg.length();
                        if seg_len > STEP * 1.45 {
                            next = cur + seg * (STEP * 1.45 / seg_len);
                        }
                        let hn = Vec2::new(tri_n.x, tri_n.y);
                        let into = vel_xy.dot(hn);
                        if into < 0.0 {
                            vel_xy -= hn * into;
                        }
                        if !hugging {
                            vel_xy += hn * 0.014;
                        }
                        if tri_n.z > 0.18 {
                            on_ledge = true;
                            ledge_steps += 1;
                            // Rest on the protruding shelf and slide gently toward its front edge.
                            vel_xy += wall_out * 0.068;
                        } else {
                            ledge_steps = 0;
                        }
                        free_steps = 0;
                        (1.0, tri_n, true)
                    } else if (hugging || step_i <= 3) && tri_n.z > if in_corridor { -0.52 } else { -0.28 } {
                        // Actively hug rock contours, rest on strata ledges, and drape
                        // smoothly over lips before detaching into free air at undercuts.
                        let pull = if is_lip_mat {
                            if frac > 0.72 { 0.35 } else { 0.88 }
                        } else if hugging {
                            if in_corridor { 0.92 } else { 0.84 }
                        } else {
                            0.58
                        };
                        next = next.lerp(hug_target, pull);
                        let seg = next - cur;
                        let seg_len = seg.length();
                        if seg_len > STEP * 1.45 {
                            next = cur + seg * (STEP * 1.45 / seg_len);
                        }
                        if tri_n.z > 0.18 {
                            on_ledge = true;
                            ledge_steps += 1;
                        } else {
                            ledge_steps = 0;
                        }
                        let post_dist = (next - closest).length();
                        free_steps = 0;
                        (smooth(0.28, clearance + 0.025, post_dist), tri_n, true)
                    } else {
                        if hugging && tri_n.z <= if in_corridor { -0.52 } else { -0.28 } {
                            hugging = false;
                        }
                        ledge_steps = 0;
                        free_steps += 1;
                        (smooth(0.22, clearance + 0.02, dist), tri_n, true)
                    }
                } else {
                    hugging = false;
                    ledge_steps = 0;
                    free_steps += 1;
                    (0.0, prev_n, false)
                };

            if rules.clears.iter().any(|c| c.holds(next)) {
                break;
            }
            // Lip mats and pure creepers keep short overhanging tips instead of long free ropes.
            if (pure_creeper || is_lip_mat) && free_steps >= 4 {
                break;
            }

            let step_prog = if on_ledge || hugging || is_lip_mat {
                cur.distance(next)
            } else {
                cur.z - next.z
            };
            if step_prog < 0.022 {
                stall += 1;
                let most = if on_ledge || hugging || is_lip_mat {
                    12
                } else if pure_creeper {
                    6
                } else {
                    4
                };
                if stall >= most {
                    break;
                }
            } else {
                stall = 0;
            }

            // Stop 15 cm above the ground. A rock ledge/stratum shelf is not ground:
            // the strand rests on it, slides over its lip and drapes down the next tier.
            if let Some(fz) = floor_grid2d.ray_down(next.x, next.y, next.z + 0.25, 2.0)
                && next.z <= fz + 0.15
                && !on_ledge
                && !rock_grid
                    .nearest(Vec3::new(next.x, next.y, fz), 0.18)
                    .is_some_and(|(_, n, _)| n.z > 0.22)
            {
                break;
            }
            if let Some(wz) = walk_grid2d.ray_down(next.x, next.y, next.z + 0.25, 1.0)
                && next.z <= wz + 0.15
            {
                break;
            }
            // Away from the rock, stop 2.3 m above any ground, walkable or not, so
            // that no free strand hangs in front of a person's face.
            if !near_rock
                && let Some(gz) = walk_grid2d
                    .ray_down(next.x, next.y, next.z + 0.25, 4.0)
                    .into_iter()
                    .chain(floor_grid2d.ray_down(next.x, next.y, next.z + 0.25, 4.0))
                    .reduce(f32::max)
                && next.z <= gz + 2.30
            {
                break;
            }

            total_len += cur.distance(next);
            joints.push(StrandJoint {
                position: next.to_array(),
                normal: joint_n.to_array(),
                along: 0.0,
                touching,
            });
            cur = next;
            prev_n = joint_n;
        }

        if joints.len() < 3 || total_len < 0.30 {
            return None;
        }
        let denom = (joints.len() - 1) as f32;
        let mut bmin = Vec3::splat(f32::INFINITY);
        let mut bmax = Vec3::splat(f32::NEG_INFINITY);
        for (idx, j) in joints.iter_mut().enumerate() {
            j.along = idx as f32 / denom;
            let jp = Vec3::from_array(j.position);
            bmin = bmin.min(jp);
            bmax = bmax.max(jp);
        }
        let center = (bmin + bmax) * 0.5;
        let bound_radius = (bmax - center).length() + radius + 0.15;

        let strand = PlacedStrand {
            hold: hold_idx as u32,
            first_joint: 0,
            joint_count: joints.len() as u16,
            radius_m: radius,
            length_m: total_len,
            kind: h.kind,
            room: h.room,
            lightmap: h.lightmap,
            uv2: h.uv2,
            sky: h.sky,
            seed,
            center: center.to_array(),
            bound_radius,
        };
        Some((strand, joints))
    };

    // A climber walks over the rock: each step goes along the surface, is pressed
    // back onto it, and turns a little, with a pull upward. It stops where the rock
    // ends or turns under an overhang. It goes over ledges.
    //
    // A climber on a trunk walks over the trunk instead. It is steered toward a
    // path that leans `spiral` radians from straight up toward the trunk's
    // horizontal tangent, so that a liana winds around the trunk as it climbs.
    const CLIMB_STEP: f32 = 0.11;
    let climb_one = |hold_idx: usize,
                     h: &PlacedHold,
                     start_p: Vec3,
                     start_n: Vec3,
                     start_dir: Vec3,
                     radius: f32,
                     length_m: f32,
                     seed: u32,
                     on_trunk: bool,
                     spiral: f32,
                     seek: f32|
     -> Option<(PlacedStrand, Vec<StrandJoint>)> {
        let clearance = if on_trunk {
            radius + 0.006
        } else {
            radius * 0.78 + 0.004
        };
        let max_steps = ((length_m / CLIMB_STEP).round() as usize).clamp(3, 110);
        let turn_freq = 0.18 + rand01(seed ^ 0x2f6b_1d3a) * 0.22;
        let winds = on_trunk && spiral.abs() > 0.05;
        let turn_amp = (0.10 + rand01(seed ^ 0x7c15_9e01) * 0.12) * if winds { 0.70 } else { 1.0 };
        let steer = if winds {
            0.30 + rand01(seed ^ 0x3b4f_91d7) * 0.35
        } else if on_trunk {
            0.30
        } else {
            0.0
        };
        let phase = rand01(seed ^ 0x13a9_c7e5) * std::f32::consts::TAU;
        // Horizontal strata seam runners (seek >= 0.94) keep zero upward pull so thick
        // woody stems snake cleanly across horizontal rock grooves instead of turning upward.
        let climb_pull = if !on_trunk && seek >= 0.94 {
            0.0
        } else {
            0.02 + rand01(seed ^ 0x4d2b_6f17) * 0.10
        };

        let mut joints = Vec::with_capacity(max_steps + 1);
        joints.push(StrandJoint {
            position: start_p.to_array(),
            normal: start_n.to_array(),
            along: 0.0,
            touching: 1.0,
        });
        let mut cur = start_p;
        let mut n = start_n;
        let mut dir = (start_dir - n * start_dir.dot(n))
            .try_normalize()
            .unwrap_or_else(|| n.cross(Vec3::X).normalize());
        let mut total_len = 0.0f32;
        let mut sharp = 0u32;
        for step_i in 1..=max_steps {
            let s = step_i as f32;
            let turn = ((s * turn_freq + phase).sin() * 0.7
                + (s * turn_freq * 2.9 + phase * 1.7).cos() * 0.3)
                * turn_amp
                + (rand01(seed ^ (step_i as u32).wrapping_mul(0x9e37_79b9)) - 0.5) * 0.10;
            // A winding liana kinks now and then, about every 1.5 m, by 20 to
            // 35 degrees, where an old stem once bent round a twig or a knot.
            let kink_roll = rand01(seed ^ (step_i as u32).wrapping_mul(0x632b_e5ab));
            let turn = if winds && step_i > 2 && kink_roll < 0.075 {
                let size = 0.35 + rand01(seed ^ (step_i as u32).wrapping_mul(0x85eb_ca77)) * 0.26;
                turn + if kink_roll < 0.0375 { size } else { -size }
            } else {
                turn
            };
            let side = n.cross(dir).try_normalize().unwrap_or(Vec3::X);
            let up_t = Vec3::Z - n * n.z;
            let mut d = dir * turn.cos() + side * turn.sin();
            let mut in_seam = false;
            // A creeper's main stem keeps to the rock's recesses: it probes 24 cm
            // ahead along a 5-ray fan (0, +-33, +-68 deg) and turns toward both
            // deeper recesses and concave seams/joints (including horizontal strata
            // grooves), staying off protruding rock bosses.
            if seek > 0.0 && !on_trunk {
                const LOOK: f32 = 0.24;
                let mut best = (f32::INFINITY, d);
                let mut ahead_score = 0.0;
                for (k, ang) in [0.0f32, -0.58, 0.58, -1.18, 1.18].into_iter().enumerate() {
                    let dk = (d * ang.cos() + side * ang.sin()).normalize();
                    let Some((c, cn, _)) = rock_grid.nearest_wall(cur + dk * LOOK, 0.42) else {
                        continue;
                    };
                    // Negative depth = recessed behind current face; negative dk.dot(cn) = concave seam wall ahead.
                    let depth = (c - cur).dot(n);
                    let concave = (dk.dot(cn)).min(0.0) * 0.06;
                    let score = depth + concave;
                    if k == 0 {
                        ahead_score = score;
                    }
                    if score < best.0 {
                        best = (score, dk);
                    }
                }
                if best.0 < -0.016 {
                    in_seam = true;
                }
                if best.0 < ahead_score - 0.008 {
                    d = (d * (1.0 - seek) + best.1 * seek).try_normalize().unwrap_or(d);
                }
            }
            if let Some(up_t) = up_t.try_normalize() {
                // Inside a rock seam (such as a horizontal strata groove), relax the
                // upward pull so woody runners track laterally along the seam.
                let eff_pull = if in_seam { climb_pull * 0.18 } else { climb_pull };
                d = (d + up_t * eff_pull).normalize();
                if steer > 0.0 {
                    let around = Vec3::Z.cross(n).try_normalize().unwrap_or(side);
                    let target = up_t * spiral.cos() + around * spiral.sin();
                    d = (d * (1.0 - steer) + target * steer)
                        .try_normalize()
                        .unwrap_or(d);
                }
            }
            let guess = cur + d * CLIMB_STEP;
            if rules.clears.iter().any(|c| c.holds(guess)) {
                break;
            }
            let found = if on_trunk {
                rock_grid.nearest_trunk(guess, 0.32)
            } else {
                rock_grid.nearest_wall(guess, 0.28)
            };
            let Some((closest, tri_n, _)) = found else {
                break;
            };
            if tri_n.z < if on_trunk { -0.30 } else { -0.58 } {
                break;
            }
            let next = closest + tri_n * clearance;
            let seg = next - cur;
            let seg_len = seg.length();
            // A creeper's woody runner stays glued to the rock: it stops rather than
            // bridging across a hollow or corner into open air.
            let reach = if !on_trunk { 1.35 } else { 2.2 };
            if seg_len < 0.02 || seg_len > CLIMB_STEP * reach {
                break;
            }
            if !on_trunk {
                let mid = (cur + next) * 0.5;
                let mid_ok = rock_grid
                    .nearest_wall(mid, 0.14)
                    .is_some_and(|(_, _, dist)| dist <= clearance + 0.045);
                if !mid_ok {
                    break;
                }
            }
            if let Some(wz) = walk_grid2d.ray_down(next.x, next.y, next.z + 0.25, 2.0)
                && next.z <= wz + 0.12
            {
                break;
            }
            // A liana stops where the trunk turns too thin for it: a surface that
            // turns more than 35 degrees in each of two steps running is a limb
            // under about 20 cm across, round which it would only wind like a
            // collar. One sharp turn alone is a facet of the trunk's mesh.
            sharp = if tri_n.dot(n) < 0.82 { sharp + 1 } else { 0 };
            if winds && step_i > 4 && sharp >= 2 {
                break;
            }
            n = (n * 0.35 + tri_n * 0.65).try_normalize().unwrap_or(tri_n);
            dir = seg / seg_len;
            total_len += seg_len;
            joints.push(StrandJoint {
                position: next.to_array(),
                normal: n.to_array(),
                along: 0.0,
                touching: 1.0,
            });
            cur = next;
        }
        if joints.len() < 4 || total_len < 0.30 {
            return None;
        }
        // Smooth wall creeper splines with 2 surface-projected Laplacian passes so
        // thick woody runners curve organically over rock facets instead of polygonal zigzags.
        if !on_trunk && joints.len() >= 5 {
            for _ in 0..2 {
                let prev_pts: Vec<Vec3> = joints.iter().map(|j| Vec3::from_array(j.position)).collect();
                for idx in 1..joints.len() - 1 {
                    let avg = prev_pts[idx - 1] * 0.25 + prev_pts[idx] * 0.50 + prev_pts[idx + 1] * 0.25;
                    if let Some((c, tn, d)) = rock_grid.nearest_wall(avg, 0.16)
                        && d < 0.14
                    {
                        joints[idx].position = (c + tn * clearance).to_array();
                    }
                }
            }
        }
        let denom = (joints.len() - 1) as f32;
        let mut bmin = Vec3::splat(f32::INFINITY);
        let mut bmax = Vec3::splat(f32::NEG_INFINITY);
        for (idx, j) in joints.iter_mut().enumerate() {
            j.along = idx as f32 / denom;
            let jp = Vec3::from_array(j.position);
            bmin = bmin.min(jp);
            bmax = bmax.max(jp);
        }
        let center = (bmin + bmax) * 0.5;
        Some((
            PlacedStrand {
                hold: hold_idx as u32,
                first_joint: 0,
                joint_count: joints.len() as u16,
                radius_m: radius,
                length_m: total_len,
                kind: h.kind,
                room: h.room,
                lightmap: h.lightmap,
                uv2: h.uv2,
                sky: h.sky,
                seed,
                center: center.to_array(),
                bound_radius: (bmax - center).length() + radius + 0.15,
            },
            joints,
        ))
    };

    let grown: Vec<Vec<(PlacedStrand, Vec<StrandJoint>)>> =
        on_all_cores(strand_holds.len(), 128, |i| {
            let hold_idx = strand_holds[i];
            let h = &holds[hold_idx];
            let kind = &rules.kinds[usize::from(h.kind)];
            let radius = (kind.radius_m * h.scale).clamp(0.004, 0.08);
            let trunk = on_trunk(h);
            if kind.lean >= 0.0 || trunk {
                // A climber: a main stem up or across the rock, and side shoots
                // that leave it at 25 to 60 degrees, so that each plant spreads
                // into a patch. On a trunk the main stem goes up or winds round.
                let n0 = Vec3::from_array(h.normal).try_normalize().unwrap_or(Vec3::Y);
                let start = Vec3::from_array(h.position);
                let on_host = if trunk {
                    rock_grid.nearest_trunk(start, 0.05)
                } else {
                    rock_grid.nearest_wall(start, 0.05)
                };
                if on_host.is_none() {
                    return Vec::new();
                }
                // Each liana winds at its own angle, so that the lianas of a
                // trunk do not run side by side like stripes.
                let spiral =
                    kind.spiral_deg.to_radians() * (0.55 + rand01(h.seed ^ 0x1d87_2b41) * 0.80);
                let winds = trunk && spiral.abs() > 0.05;
                let (main_radius, seek) = if trunk {
                    (radius, 0.0)
                } else {
                    (
                        (radius * kind.main_girth).clamp(0.004, 0.08),
                        kind.crack_seek,
                    )
                };
                let p0 = start + n0 * if trunk { radius + 0.006 } else { main_radius * 0.78 + 0.004 };
                let up_t = (Vec3::Z - n0 * n0.z).try_normalize().unwrap_or(Vec3::X);
                let side_t = n0.cross(up_t).normalize();
                // On rock walls, seam creepers (crack_seek >= 0.94) run ~90% horizontally
                // along strata grooves, while general wall creepers climb diagonally/horizontally.
                let horiz_prob = if seek >= 0.94 { 0.90 } else { 0.62 };
                let a0 = if trunk {
                    (rand01(h.seed ^ 0x5bd1_e995) - 0.5) * 1.1
                } else if rand01(h.seed ^ 0x71a2_9c31) < horiz_prob {
                    let sign = if (h.seed & 2) == 0 { 1.0 } else { -1.0 };
                    sign * (1.38 + (rand01(h.seed ^ 0x5bd1_e995) - 0.5) * 0.36)
                } else {
                    (rand01(h.seed ^ 0x5bd1_e995) - 0.5) * 2.0
                };
                let dir0 = up_t * a0.cos() + side_t * a0.sin();
                let mut out = Vec::new();
                let Some(main) = climb_one(
                    hold_idx, h, p0, n0, dir0, main_radius, h.length_m, h.seed, trunk, spiral,
                    seek,
                ) else {
                    return out;
                };
                let shoots = if winds {
                    (rand01(h.seed ^ 0x27d4_eb2f) * 2.0) as u32
                } else if trunk {
                    2 + (rand01(h.seed ^ 0x27d4_eb2f) * 3.0) as u32
                } else {
                    3 + (rand01(h.seed ^ 0x27d4_eb2f) * 4.0) as u32
                };
                for b in 0..shoots {
                    let b_seed = h.seed.wrapping_mul(0x85eb_ca6b) ^ (b + 1).wrapping_mul(0xc2b2_ae35);
                    let frac = if trunk {
                        0.15 + rand01(b_seed ^ 0x11) * 0.65
                    } else {
                        // Leave the lower woody root stretch cleaner; fan leafy shoots along mid-to-upper spine.
                        0.22 + (b as f32 / shoots.max(1) as f32) * 0.62 + (rand01(b_seed ^ 0x11) - 0.5) * 0.12
                    }
                    .clamp(0.14, 0.86);
                    let k = ((main.1.len() - 1) as f32 * frac) as usize;
                    let k = k.clamp(1, main.1.len() - 2);
                    let jp = Vec3::from_array(main.1[k].position);
                    let jn = Vec3::from_array(main.1[k].normal);
                    let along_dir = (Vec3::from_array(main.1[k + 1].position) - jp)
                        .try_normalize()
                        .unwrap_or(up_t);
                    let sign = if (b + (h.seed & 1)) % 2 == 0 { 1.0 } else { -1.0 };
                    let ang = sign * (0.48 + rand01(b_seed ^ 0x22) * 0.56);
                    let side = jn.cross(along_dir).try_normalize().unwrap_or(side_t);
                    let bdir = along_dir * ang.cos() + side * ang.sin();
                    let b_len = if trunk {
                        h.length_m * (1.0 - frac) * (0.45 + rand01(b_seed ^ 0x33) * 0.45)
                    } else {
                        (0.32 + rand01(b_seed ^ 0x33) * 0.68).min(h.length_m * 0.55)
                    };
                    let b_rad = if trunk {
                        (radius * if winds { 0.45 } else { 0.70 }).max(0.004)
                    } else {
                        (radius * (0.40 + rand01(b_seed ^ 0x44) * 0.18)).max(0.0032)
                    };
                    if let Some(shoot) = climb_one(
                        hold_idx,
                        h,
                        jp,
                        jn,
                        bdir,
                        b_rad,
                        b_len.max(0.32),
                        b_seed,
                        trunk,
                        if winds { spiral * 0.6 } else { 0.0 },
                        seek * 0.55,
                    ) {
                        out.push(shoot);
                    }
                }
                out.insert(0, main);
                return out;
            }
            let clearance = radius + 0.010;
            let is_root = kind.name.to_ascii_lowercase().contains("root");
            let is_lip_mat = !is_root && (kind.name.to_ascii_lowercase().contains("lip") || (kind.lean > -0.65 && kind.lean < -0.05));
            let pure_creeper = !is_root && !is_lip_mat && kind.lean.abs() < 0.5;
            let in_corridor = h.sky < 0.08;
            let hug_prob = if in_corridor { 0.96 } else { 0.84 };
            let wall_hugger =
                !is_root && (is_lip_mat || pure_creeper || rand01(h.seed ^ 0x517c_c1b7) < hug_prob);
            let n0 = Vec3::from_array(h.normal).try_normalize().unwrap_or(Vec3::Z);
            let p0 = Vec3::from_array(h.position) + n0 * clearance;
            let horiz_n = Vec2::new(n0.x, n0.y).try_normalize().unwrap_or(Vec2::ZERO);
            let lip_kick = if is_lip_mat {
                0.048
            } else if wall_hugger {
                0.010
            } else if n0.z > 0.05 {
                0.032
            } else {
                0.018
            };

            let mut out = Vec::with_capacity(6);
            let Some(primary) = trace_one(
                hold_idx,
                h,
                p0,
                n0,
                radius,
                h.length_m,
                is_root,
                is_lip_mat,
                pure_creeper,
                wall_hugger,
                h.seed,
                horiz_n * lip_kick,
            ) else {
                return out;
            };

            // 1. Secondary forked offshoot or graceful catenary swag loop off longer curtains.
            // Keep catenary swag loops strictly on open-sky cliffs (h.sky > 0.08) so dark
            // corridors never get air-bridging loops cutting across the camera.
            if !is_root && !is_lip_mat && primary.1.len() >= 8 {
                let fork_roll = rand01(h.seed ^ 0x61c8_8647);
                if h.sky > 0.08 && fork_roll < 0.34 && primary.1.len() >= 9 {
                    // Catenary swag loop: branches off mid-strand, arcs sideways across
                    // 0.65-1.45 m with natural parabolic sag, and catches near the rock.
                    let loop_seed = h.seed.wrapping_mul(2654435761) ^ 0x7f4a_7c15;
                    let frac = 0.16 + rand01(loop_seed ^ 0x11) * 0.38;
                    let f_idx = ((primary.1.len() - 1) as f32 * frac).round() as usize;
                    let f_idx = f_idx.clamp(2, primary.1.len().saturating_sub(3));
                    let fj = &primary.1[f_idx];
                    let p_a = Vec3::from_array(fj.position);
                    let fn_v = Vec3::from_array(fj.normal).try_normalize().unwrap_or(n0);
                    let side_3d = fn_v.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
                    let sign = if (loop_seed & 1) == 0 { 1.0 } else { -1.0 };
                    let span = 0.65 + rand01(loop_seed ^ 0x22) * 0.85;
                    let drop_end = (rand01(loop_seed ^ 0x33) - 0.35) * 0.55;
                    let sag = 0.40 + rand01(loop_seed ^ 0x44) * 0.48;
                    let target_b = p_a + side_3d * (sign * span) + Vec3::Z * drop_end;
                    if let Some((cb, cn, dist_b)) = rock_grid.nearest(target_b, 0.85)
                        && dist_b < 0.85
                        && !rules.clears.iter().any(|c| c.holds(cb))
                    {
                        let p_b = cb + cn * (radius + 0.012);
                        let steps = 9usize;
                        let mut ljoints = Vec::with_capacity(steps + 1);
                        let mut llen = 0.0f32;
                        let mut prev = p_a;
                        let mut bmin = Vec3::splat(f32::INFINITY);
                        let mut bmax = Vec3::splat(f32::NEG_INFINITY);
                        let mut ok = true;
                        for k in 0..=steps {
                            let t = k as f32 / steps as f32;
                            let mut pt = p_a.lerp(p_b, t);
                            let arch = 4.0 * t * (1.0 - t);
                            pt.z -= sag * arch;
                            pt += fn_v * (0.04 * arch);
                            if rules.clears.iter().any(|c| c.holds(pt)) {
                                ok = false;
                                break;
                            }
                            if k > 0 {
                                llen += prev.distance(pt);
                            }
                            bmin = bmin.min(pt);
                            bmax = bmax.max(pt);
                            let jn = fn_v.lerp(cn, t).try_normalize().unwrap_or(fn_v);
                            ljoints.push(StrandJoint {
                                position: pt.to_array(),
                                normal: jn.to_array(),
                                along: t,
                                touching: if k == 0 || k == steps { 0.85 } else { 0.0 },
                            });
                            prev = pt;
                        }
                        if ok && llen > 0.35 {
                            let center = (bmin + bmax) * 0.5;
                            let lrad = (radius * 0.62).clamp(0.0030, 0.05);
                            out.push((
                                PlacedStrand {
                                    hold: hold_idx as u32,
                                    first_joint: 0,
                                    joint_count: ljoints.len() as u16,
                                    radius_m: lrad,
                                    length_m: llen,
                                    kind: h.kind,
                                    room: h.room,
                                    lightmap: h.lightmap,
                                    uv2: h.uv2,
                                    sky: h.sky,
                                    seed: loop_seed,
                                    center: center.to_array(),
                                    bound_radius: (bmax - center).length() + lrad + 0.15,
                                },
                                ljoints,
                            ));
                        }
                    }
                } else if fork_roll < 0.48 {
                    let fork_seed = h.seed.wrapping_mul(2654435761) ^ 0x3c6e_f372;
                    let frac = 0.22 + rand01(fork_seed ^ 0x1111) * 0.40;
                    let f_idx = ((primary.1.len() - 1) as f32 * frac).round() as usize;
                    let f_idx = f_idx.clamp(2, primary.1.len().saturating_sub(4));
                    let fj = &primary.1[f_idx];
                    let fp = Vec3::from_array(fj.position);
                    let fn_v = Vec3::from_array(fj.normal)
                        .try_normalize()
                        .unwrap_or(n0);
                    let side_3d = fn_v.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
                    let sign = if (fork_seed & 1) == 0 { 1.0 } else { -1.0 };
                    let f_kick = Vec2::new(side_3d.x, side_3d.y) * (sign * (0.075 + rand01(fork_seed ^ 0x2222) * 0.065))
                        + Vec2::new(fn_v.x, fn_v.y) * if in_corridor { 0.008 } else { 0.020 };
                    let f_rad = (radius * (0.55 + rand01(fork_seed ^ 0x3333) * 0.22)).clamp(0.0032, 0.06);
                    let f_len = (h.length_m * (0.28 + rand01(fork_seed ^ 0x4444) * 0.36)).clamp(0.45, 2.4);
                    if let Some(fork_strand) = trace_one(
                        hold_idx,
                        h,
                        fp,
                        fn_v,
                        f_rad,
                        f_len,
                        false,
                        false,
                        pure_creeper,
                        wall_hugger && rand01(fork_seed ^ 0x5555) < if in_corridor { 0.96 } else { 0.70 },
                        fork_seed,
                        f_kick,
                    ) {
                        out.push(fork_strand);
                    }
                }
            }

            // 2. Tightly bundled sibling strands with torn-lace staggered lengths.
            if !is_root {
                let r_bundle = rand01(h.seed ^ 0xa5a5_5a5a);
                let extra = if is_lip_mat {
                    3 + (r_bundle * 3.0) as usize
                } else if r_bundle < 0.35 {
                    6usize
                } else if r_bundle < 0.68 {
                    4usize
                } else if r_bundle < 0.88 {
                    3usize
                } else {
                    2usize
                };
                let side_3d = n0.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X);
                for b in 0..extra {
                    let b_seed = h.seed.wrapping_mul(1664525).wrapping_add(1013904223 ^ (b as u32 * 0x45d9f3b));
                    let lat = (rand01(b_seed ^ 0x1357) - 0.5) * if is_lip_mat { 0.24 } else { 0.28 };
                    let vz = (rand01(b_seed ^ 0x2468) - 0.5) * 0.08;
                    let b_rad = (radius * (0.52 + rand01(b_seed ^ 0x3579) * 0.54)).clamp(0.0030, 0.07);
                    // Stagger lengths dramatically (40% short shoulder, 40% mid veil, 20% long accent)
                    let r_len = rand01(b_seed ^ 0x468a);
                    let len_mul = if is_lip_mat {
                        0.45 + r_len * 0.60
                    } else if r_len < 0.42 {
                        0.20 + rand01(b_seed ^ 0x468b) * 0.26
                    } else if r_len < 0.80 {
                        0.48 + rand01(b_seed ^ 0x468b) * 0.34
                    } else {
                        0.82 + rand01(b_seed ^ 0x468b) * 0.26
                    };
                    let b_len = (h.length_m * len_mul).clamp(0.38, h.length_m * 1.08);
                    let cand = Vec3::from_array(h.position) + side_3d * lat + Vec3::Z * vz;
                    let (bp, bn) = if let Some((closest, tri_n, _)) = rock_grid.nearest(cand, 0.25) {
                        (closest + tri_n * (b_rad + 0.010), tri_n)
                    } else {
                        (cand + n0 * (b_rad + 0.010), n0)
                    };
                    let b_hug = is_lip_mat || pure_creeper || rand01(b_seed ^ 0x579b) < hug_prob;
                    let b_kick = Vec2::new(bn.x, bn.y).try_normalize().unwrap_or(Vec2::ZERO)
                        * if is_lip_mat {
                            0.045
                        } else if b_hug {
                            0.010
                        } else {
                            0.022
                        };
                    if let Some(sib) = trace_one(
                        hold_idx,
                        h,
                        bp,
                        bn,
                        b_rad,
                        b_len,
                        false,
                        is_lip_mat,
                        pure_creeper,
                        b_hug,
                        b_seed,
                        b_kick,
                    ) {
                        out.push(sib);
                    }
                }
            }

            out.insert(0, primary);
            out
        });

    let mut strands = Vec::new();
    let mut all_joints = Vec::new();
    let mut touching_joints = 0usize;
    let mut free_joints = 0usize;
    let mut sum_len = 0.0f64;
    let mut max_len = 0.0f32;
    for item in grown.into_iter().flatten() {
        let (mut strand, js) = item;
        strand.first_joint = all_joints.len() as u32;
        sum_len += f64::from(strand.length_m);
        if strand.length_m > max_len {
            max_len = strand.length_m;
        }
        for j in &js {
            if j.touching >= 0.5 {
                touching_joints += 1;
            } else {
                free_joints += 1;
            }
        }
        all_joints.extend(js);
        strands.push(strand);
    }
    let avg_len = if strands.is_empty() {
        0.0
    } else {
        (sum_len / strands.len() as f64) as f32
    };
    (
        strands,
        all_joints,
        (touching_joints, free_joints, avg_len, max_len),
    )
}

/// Streams every host triangle against a 3D spatial hash of placed holds to
/// record each hold's exact Euclidean distance to the shaped host mesh.
fn verify_hold_gaps(
    holds: &mut [PlacedHold],
    rules: &HangingRules,
    inputs: &HangingInputs,
) -> f32 {
    if holds.is_empty() {
        return 0.0;
    }
    const CELL: f32 = 0.25;
    let mut best_sq = vec![f32::INFINITY; holds.len()];
    let mut hold_grid: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, h) in holds.iter().enumerate() {
        let key = [
            (h.position[0] / CELL).floor() as i32,
            (h.position[1] / CELL).floor() as i32,
            (h.position[2] / CELL).floor() as i32,
        ];
        hold_grid.entry(key).or_default().push(i as u32);
    }

    let wall_shapes = inputs.wall_shapes.as_deref();
    let wall_host = rules
        .hosts
        .iter()
        .position(|h| h.from == HostSource::WallBake)
        .map(|i| i as u16);

    let mut check_tri = |tri: [Vec3; 3], host: u16| {
        let pad = Vec3::splat(0.05);
        let bmin = tri[0].min(tri[1]).min(tri[2]) - pad;
        let bmax = tri[0].max(tri[1]).max(tri[2]) + pad;
        let x0 = (bmin.x / CELL).floor() as i32;
        let x1 = (bmax.x / CELL).floor() as i32;
        let y0 = (bmin.y / CELL).floor() as i32;
        let y1 = (bmax.y / CELL).floor() as i32;
        let z0 = (bmin.z / CELL).floor() as i32;
        let z1 = (bmax.z / CELL).floor() as i32;
        for cx in x0..=x1 {
            for cy in y0..=y1 {
                for cz in z0..=z1 {
                    let Some(list) = hold_grid.get(&[cx, cy, cz]) else {
                        continue;
                    };
                    for &h_idx in list {
                        let i = h_idx as usize;
                        if holds[i].host != host {
                            continue;
                        }
                        let p = Vec3::from_array(holds[i].position);
                        let c = closest_3d(p, &tri);
                        let d2 = p.distance_squared(c);
                        if d2 < best_sq[i] {
                            best_sq[i] = d2;
                        }
                    }
                }
            }
        }
    };

    for room in &inputs.rooms {
        let Some(model_idx) = room.model else {
            continue;
        };
        let placed = &inputs.models[model_idx];
        let rest = crate::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = crate::scene::placement(placed);
        let replaced = crate::replacement::draw_meshes(&inputs.area_data, &placed.ir, true);
        let parts: &[MeshIr] = replaced.as_deref().unwrap_or(&placed.ir.meshes);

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
            let bark_part = bark_shaped(inputs, part, node_name, to_game);
            let part = bark_part.as_ref().unwrap_or(part);

            // A tree the wall bake reshapes belongs to its trunk host, as in the field.
            let trunk_host = node_name
                .to_ascii_lowercase()
                .contains("tree")
                .then(|| {
                    rules.hosts.iter().position(|h| {
                        h.from == HostSource::Mesh
                            && h.is_trunk
                            && h.matches_mesh(part.texture.as_deref(), node_name)
                    })
                })
                .flatten()
                .map(|i| i as u16);
            if let Some(host) = trunk_host.or(wall_host)
                && let Some(ws) = wall_shapes
                && ws.baked()
                && ws.shapes(part, node_name)
                && let Some((_, entry)) = ws.entry_of(part, to_game)
            {
                for tri in entry.indices.as_chunks::<3>().0 {
                    let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                    if i0 < entry.positions.len()
                        && i1 < entry.positions.len()
                        && i2 < entry.positions.len()
                    {
                        check_tri(
                            [
                                to_game.transform_point3(Vec3::from_array(entry.positions[i0])),
                                to_game.transform_point3(Vec3::from_array(entry.positions[i1])),
                                to_game.transform_point3(Vec3::from_array(entry.positions[i2])),
                            ],
                            host,
                        );
                    }
                }
                continue;
            }

            let tex_lower = part.texture.as_deref().map(str::to_ascii_lowercase);
            let is_transparent = part.dangly.is_some()
                || part.alpha < 0.99
                || tex_lower
                    .as_deref()
                    .is_some_and(|t| inputs.transparent_textures.contains(t));
            if is_transparent {
                continue;
            }
            let matched_host = rules
                .hosts
                .iter()
                .enumerate()
                .find(|(_, h)| {
                    h.from == HostSource::Mesh
                        && h.matches_mesh(part.texture.as_deref(), node_name)
                })
                .map(|(i, _)| i as u16);
            if let Some(host) = matched_host {
                for tri in part.indices.as_chunks::<3>().0 {
                    let [i0, i1, i2] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                    if i0 < part.positions.len()
                        && i1 < part.positions.len()
                        && i2 < part.positions.len()
                    {
                        check_tri(
                            [
                                to_game.transform_point3(Vec3::from_array(part.positions[i0])),
                                to_game.transform_point3(Vec3::from_array(part.positions[i1])),
                                to_game.transform_point3(Vec3::from_array(part.positions[i2])),
                            ],
                            host,
                        );
                    }
                }
            }
        }
    }

    let mut max_gap = 0.0f32;
    for (hold, d2) in holds.iter_mut().zip(best_sq) {
        let gap = if d2.is_finite() { d2.sqrt() } else { 99.0 };
        hold.surface_gap_m = gap;
        if gap > max_gap {
            max_gap = gap;
        }
    }
    max_gap
}

fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

fn rand01(seed: u32) -> f32 {
    (hash_u32(seed) >> 8) as f32 / (1u32 << 24) as f32
}

fn hash_tri(corners: &[Vec3; 3], idx: u32) -> u32 {
    let c = (corners[0] + corners[1] + corners[2]) * (1.0 / 3.0);
    let q = (c * 100.0).round().as_ivec3();
    hash_u32(
        (q.x as u32).wrapping_mul(0x8da6_b343)
            ^ (q.y as u32).wrapping_mul(0xd816_3841)
            ^ (q.z as u32).wrapping_mul(0x517c_c1b7)
            ^ idx.wrapping_mul(0xcb1a_b31f),
    )
}

/// 16 directions evenly distributed over the upper hemisphere (+Z).
fn fibonacci_hemisphere(n: usize) -> Vec<Vec3> {
    let golden = std::f32::consts::PI * (3.0 - 5.0f32.sqrt());
    (0..n)
        .map(|i| {
            let z = ((i as f32 + 0.5) / n as f32).clamp(0.08, 0.99);
            let r = (1.0 - z * z).sqrt();
            let theta = golden * i as f32;
            Vec3::new(r * theta.cos(), r * theta.sin(), z).normalize()
        })
        .collect()
}

/// 3D spatial grid of area-uniform samples for local surface shape queries
/// (`up`, `crease`, `lip`).
struct SampleGrid {
    cell: f32,
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    hosts: Vec<u16>,
    cells: HashMap<[i32; 3], Vec<u32>>,
}

impl SampleGrid {
    fn build(samples: &[(FieldSample, u32)], cell: f32) -> SampleGrid {
        let mut positions = Vec::with_capacity(samples.len());
        let mut normals = Vec::with_capacity(samples.len());
        let mut hosts = Vec::with_capacity(samples.len());
        let mut cells: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
        for (i, (s, _)) in samples.iter().enumerate() {
            let p = Vec3::from_array(s.position);
            let n = Vec3::from_array(s.normal);
            positions.push(p);
            normals.push(n);
            hosts.push(s.host);
            let key = [
                (p.x / cell).floor() as i32,
                (p.y / cell).floor() as i32,
                (p.z / cell).floor() as i32,
            ];
            cells.entry(key).or_default().push(i as u32);
        }
        SampleGrid {
            cell,
            positions,
            normals,
            hosts,
            cells,
        }
    }

    /// Computes `(smoothed_normal, crease_depth_m, lip_turn, has_above)` at
    /// `(p, n)` among samples of the same host.
    fn local_shape(&self, p: Vec3, n: Vec3, host: u16) -> (Vec3, f32, f32, bool) {
        const UP_R: f32 = 0.50;
        const CREASE_R: f32 = 0.40;
        const LIP_R: f32 = 0.45;
        let cx = (p.x / self.cell).floor() as i32;
        let cy = (p.y / self.cell).floor() as i32;
        let cz = (p.z / self.cell).floor() as i32;

        let mut n_sum = Vec3::ZERO;
        let mut p_sum = Vec3::ZERO;
        let mut p_w = 0.0f32;
        let mut up_upper = 0.0f32;
        let mut w_upper = 0.0f32;
        let mut up_lower = 0.0f32;
        let mut w_lower = 0.0f32;
        let mut has_above = false;

        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(list) = self.cells.get(&[cx + dx, cy + dy, cz + dz]) else {
                        continue;
                    };
                    for &idx in list {
                        let i = idx as usize;
                        if self.hosts[i] != host {
                            continue;
                        }
                        let q = self.positions[i];
                        let d2 = p.distance_squared(q);
                        if d2 > UP_R * UP_R {
                            continue;
                        }
                        let dist = d2.sqrt();
                        let qn = self.normals[i];
                        // Ignore back-facing opposite sides of thin slabs.
                        if qn.dot(n) < -0.5 && dist > 0.15 {
                            continue;
                        }
                        let w_up = 1.0 - dist / UP_R;
                        n_sum += qn * w_up;

                        if dist <= CREASE_R {
                            let w_c = 1.0 - dist / CREASE_R;
                            p_sum += q * w_c;
                            p_w += w_c;
                        }
                        if dist <= LIP_R && dist > 0.04 {
                            let dz_rel = q.z - p.z;
                            if dz_rel > 0.10 {
                                has_above = true;
                            }
                            let w_l = 1.0 - dist / LIP_R;
                            if dz_rel >= -0.04 {
                                up_upper += qn.z * w_l;
                                w_upper += w_l;
                            } else if dz_rel < -0.06 {
                                up_lower += qn.z * w_l;
                                w_lower += w_l;
                            }
                        }
                    }
                }
            }
        }

        let n_smooth = n_sum.try_normalize().unwrap_or(n);
        let crease = if p_w > 1.0e-5 {
            let mean_p = p_sum / p_w;
            (mean_p - p).dot(n_smooth).max(0.0)
        } else {
            0.0
        };
        let lip_turn = if w_upper > 1.0e-4 && w_lower > 1.0e-4 {
            let diff = (up_upper / w_upper) - (up_lower / w_lower);
            smooth(0.15, 0.75, diff)
        } else {
            0.0
        };
        (n_smooth, crease, lip_turn, has_above)
    }
}

/// 0.10 m horizontal voxel map of upward-facing host triangles (`n.z > 0.6`)
/// for measuring connected ledge width (`ledge`) without sample-spacing gaps.
struct LedgeGrid {
    /// `(ix, iy)` -> Z values of upward-facing surface layers in that column.
    columns: HashMap<(i32, i32), Vec<f32>>,
}

impl LedgeGrid {
    fn build(host_tris: &[HostTri], floor_grid: &Grid2D) -> LedgeGrid {
        let mut columns: HashMap<(i32, i32), Vec<f32>> = HashMap::new();
        for tri in host_tris {
            let avg_contact = (tri.contact[0] + tri.contact[1] + tri.contact[2]) / 3.0;
            if avg_contact < 0.45 {
                continue;
            }
            let n = (tri.normals[0] + tri.normals[1] + tri.normals[2])
                .try_normalize()
                .unwrap_or(Vec3::ZERO);
            if n.z <= 0.55 {
                continue;
            }
            let c = (tri.corners[0] + tri.corners[1] + tri.corners[2]) * (1.0 / 3.0);
            let floor_hit = floor_grid
                .ray_down(c.x, c.y, c.z + 0.50, 2.0)
                .or_else(|| floor_grid.nearest_below_z(c, 2.0, 0.50));
            if let Some(fz) = floor_hit
                && c.z - fz < 0.45
            {
                continue;
            }
            let lo_x = tri.corners[0].x.min(tri.corners[1].x).min(tri.corners[2].x);
            let hi_x = tri.corners[0].x.max(tri.corners[1].x).max(tri.corners[2].x);
            let lo_y = tri.corners[0].y.min(tri.corners[1].y).min(tri.corners[2].y);
            let hi_y = tri.corners[0].y.max(tri.corners[1].y).max(tri.corners[2].y);
            let ix0 = (lo_x / LEDGE_STEP_M).floor() as i32;
            let ix1 = (hi_x / LEDGE_STEP_M).floor() as i32;
            let iy0 = (lo_y / LEDGE_STEP_M).floor() as i32;
            let iy1 = (hi_y / LEDGE_STEP_M).floor() as i32;
            if (ix1 - ix0 + 1) * (iy1 - iy0 + 1) > 4096 {
                continue;
            }
            for ix in ix0..=ix1 {
                let cx = (ix as f32 + 0.5) * LEDGE_STEP_M;
                for iy in iy0..=iy1 {
                    let cy = (iy as f32 + 0.5) * LEDGE_STEP_M;
                    if let Some(z) = vertical_hit_z(&tri.corners, cx, cy) {
                        let col = columns.entry((ix, iy)).or_default();
                        if !col.iter().any(|&ez| (ez - z).abs() < 0.12) {
                            col.push(z);
                        }
                    }
                }
            }
        }
        LedgeGrid { columns }
    }

    fn nearest_z(&self, ix: i32, iy: i32, target_z: f32, tol: f32) -> Option<f32> {
        let col = self.columns.get(&(ix, iy))?;
        let mut best: Option<(f32, f32)> = None;
        for &z in col {
            let d = (z - target_z).abs();
            if d <= tol && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, z));
            }
        }
        best.map(|(_, z)| z)
    }

    fn width_at(&self, p: Vec3, n: Vec3, on_ledge: bool) -> f32 {
        // On a lip, step slightly inward and up to find the ledge behind it.
        let seed_xy = if on_ledge {
            p.truncate()
        } else {
            let h = Vec2::new(n.x, n.y).try_normalize().unwrap_or(Vec2::ZERO);
            p.truncate() - h * 0.18
        };
        let sx = (seed_xy.x / LEDGE_STEP_M).floor() as i32;
        let sy = (seed_xy.y / LEDGE_STEP_M).floor() as i32;

        // Find starting upward voxel within 2 cells.
        let mut start: Option<(Vec2, f32)> = None;
        let mut best_d2 = f32::INFINITY;
        for dx in -2..=2 {
            for dy in -2..=2 {
                if let Some(z) = self.nearest_z(sx + dx, sy + dy, p.z + 0.05, 0.30) {
                    let cx = (sx + dx) as f32 * LEDGE_STEP_M + 0.5 * LEDGE_STEP_M;
                    let cy = (sy + dy) as f32 * LEDGE_STEP_M + 0.5 * LEDGE_STEP_M;
                    let d2 = Vec2::new(cx, cy).distance_squared(seed_xy);
                    if d2 < best_d2 {
                        best_d2 = d2;
                        start = Some((Vec2::new(cx, cy), z));
                    }
                }
            }
        }
        let Some((origin, start_z)) = start else {
            return 0.0;
        };

        let axes = [
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(0.707_106_77, 0.707_106_77),
            Vec2::new(0.707_106_77, -0.707_106_77),
        ];
        let max_steps = (MAX_LEDGE_M / LEDGE_STEP_M).ceil() as i32;
        let mut min_span = MAX_LEDGE_M;
        for axis in axes {
            let walk_dir = |dir: Vec2| -> f32 {
                let mut cur_z = start_z;
                let mut reached = 0.0f32;
                let mut miss = 0u32;
                for step in 1..=max_steps {
                    let q = origin + dir * (step as f32 * LEDGE_STEP_M);
                    let ix = (q.x / LEDGE_STEP_M).floor() as i32;
                    let iy = (q.y / LEDGE_STEP_M).floor() as i32;
                    if let Some(nz) = self.nearest_z(ix, iy, cur_z, 0.16) {
                        cur_z = nz;
                        reached = step as f32 * LEDGE_STEP_M;
                        miss = 0;
                    } else {
                        // Allow a single empty 10 cm sample gap if the next step hits.
                        miss += 1;
                        if miss >= 2 {
                            break;
                        }
                    }
                }
                reached
            };
            let span = (walk_dir(axis) + walk_dir(-axis) + LEDGE_STEP_M).min(MAX_LEDGE_M);
            min_span = min_span.min(span);
        }
        min_span
    }
}

/// 2D XY uniform grid of triangles for fast vertical raycasts (`floor`, `drop`,
/// `roof`), `top`, and horizontal distance queries (`walk`, `water`).
struct Grid2D {
    cell: f32,
    tris: Vec<[Vec3; 3]>,
    cells: HashMap<(i32, i32), Vec<u32>>,
    /// Per-cell max Z across all triangles overlapping that cell, for fast `top`.
    cell_max_z: HashMap<(i32, i32), f32>,
    /// Very large triangles (such as wide water or floor quads) checked on
    /// every query instead of duplicating them into thousands of cells.
    large: Vec<u32>,
}

impl Grid2D {
    fn build(tris: &[[Vec3; 3]], cell: f32) -> Grid2D {
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        let mut cell_max_z: HashMap<(i32, i32), f32> = HashMap::new();
        let mut large: Vec<u32> = Vec::new();
        for (idx, t) in tris.iter().enumerate() {
            let lo_x = t[0].x.min(t[1].x).min(t[2].x);
            let hi_x = t[0].x.max(t[1].x).max(t[2].x);
            let lo_y = t[0].y.min(t[1].y).min(t[2].y);
            let hi_y = t[0].y.max(t[1].y).max(t[2].y);
            let max_z = t[0].z.max(t[1].z).max(t[2].z);
            let ix0 = (lo_x / cell).floor() as i32;
            let ix1 = (hi_x / cell).floor() as i32;
            let iy0 = (lo_y / cell).floor() as i32;
            let iy1 = (hi_y / cell).floor() as i32;
            if (ix1 - ix0 + 1) * (iy1 - iy0 + 1) > 256 {
                large.push(idx as u32);
                continue;
            }
            for ix in ix0..=ix1 {
                for iy in iy0..=iy1 {
                    cells.entry((ix, iy)).or_default().push(idx as u32);
                    let e = cell_max_z.entry((ix, iy)).or_insert(f32::NEG_INFINITY);
                    if max_z > *e {
                        *e = max_z;
                    }
                }
            }
        }
        Grid2D {
            cell,
            tris: tris.to_vec(),
            cells,
            cell_max_z,
            large,
        }
    }

    /// Highest triangle intersection strictly below `z0` (within `max_dist`).
    fn ray_down(&self, x: f32, y: f32, z0: f32, max_dist: f32) -> Option<f32> {
        let ix = (x / self.cell).floor() as i32;
        let iy = (y / self.cell).floor() as i32;
        let min_z = z0 - max_dist;
        let mut best: Option<f32> = None;
        let mut test = |idx: u32| {
            if let Some(z) = vertical_hit_z(&self.tris[idx as usize], x, y)
                && z <= z0
                && z >= min_z
                && best.is_none_or(|b| z > b)
            {
                best = Some(z);
            }
        };
        if let Some(list) = self.cells.get(&(ix, iy)) {
            for &idx in list {
                test(idx);
            }
        }
        for &idx in &self.large {
            test(idx);
        }
        best
    }

    /// Lowest triangle intersection strictly above `z0` (within `max_dist`).
    fn ray_up(&self, x: f32, y: f32, z0: f32, max_dist: f32) -> Option<f32> {
        let ix = (x / self.cell).floor() as i32;
        let iy = (y / self.cell).floor() as i32;
        let max_z = z0 + max_dist;
        let mut best: Option<f32> = None;
        let mut test = |idx: u32| {
            if let Some(z) = vertical_hit_z(&self.tris[idx as usize], x, y)
                && z >= z0
                && z <= max_z
                && best.is_none_or(|b| z < b)
            {
                best = Some(z);
            }
        };
        if let Some(list) = self.cells.get(&(ix, iy)) {
            for &idx in list {
                test(idx);
            }
        }
        for &idx in &self.large {
            test(idx);
        }
        best
    }

    /// Z of the horizontally nearest floor triangle within `radius` that lies
    /// below `p.z + above_tol` (expanding ring search so wide radii stay fast).
    fn nearest_below_z(&self, p: Vec3, radius: f32, above_tol: f32) -> Option<f32> {
        let p2 = p.truncate();
        let cx = (p.x / self.cell).floor() as i32;
        let cy = (p.y / self.cell).floor() as i32;
        let max_ring = (radius / self.cell).ceil() as i32;
        let max_z = p.z + above_tol;
        let mut best_d2 = radius * radius;
        let mut best_z: Option<f32> = None;
        for &idx in &self.large {
            let t = &self.tris[idx as usize];
            let q = closest_3d(p, t);
            if q.z <= max_z {
                let d2 = q.truncate().distance_squared(p2);
                if d2 <= best_d2 {
                    best_d2 = d2;
                    best_z = Some(q.z);
                }
            }
        }
        for ring in 0..=max_ring {
            let min_possible = ((ring - 1).max(0) as f32) * self.cell;
            if min_possible * min_possible >= best_d2 && best_z.is_some() {
                break;
            }
            for dx in -ring..=ring {
                for dy in -ring..=ring {
                    if ring > 0 && dx.abs() != ring && dy.abs() != ring {
                        continue;
                    }
                    if let Some(list) = self.cells.get(&(cx + dx, cy + dy)) {
                        for &idx in list {
                            let t = &self.tris[idx as usize];
                            let q = closest_3d(p, t);
                            if q.z <= max_z {
                                let d2 = q.truncate().distance_squared(p2);
                                if d2 <= best_d2 {
                                    best_d2 = d2;
                                    best_z = Some(q.z);
                                }
                            }
                        }
                    }
                }
            }
        }
        best_z
    }

    /// Highest Z of any triangle coming within `radius` horizontally of `(x, y)`.
    fn max_z_within(&self, x: f32, y: f32, radius: f32) -> Option<f32> {
        let r_cells = (radius / self.cell).ceil() as i32;
        let cx = (x / self.cell).floor() as i32;
        let cy = (y / self.cell).floor() as i32;
        let r2 = radius * radius;
        let p = Vec2::new(x, y);
        let mut best = f32::NEG_INFINITY;
        for dx in -r_cells..=r_cells {
            for dy in -r_cells..=r_cells {
                let key = (cx + dx, cy + dy);
                if self.cell_max_z.get(&key).is_none_or(|&mz| mz <= best) {
                    continue;
                }
                let Some(list) = self.cells.get(&key) else {
                    continue;
                };
                for &idx in list {
                    let t = &self.tris[idx as usize];
                    let mz = t[0].z.max(t[1].z).max(t[2].z);
                    if mz <= best {
                        continue;
                    }
                    let c2 = closest_2d(p, [t[0].truncate(), t[1].truncate(), t[2].truncate()]);
                    if c2.distance_squared(p) <= r2 {
                        best = mz;
                    }
                }
            }
        }
        for &idx in &self.large {
            let t = &self.tris[idx as usize];
            let mz = t[0].z.max(t[1].z).max(t[2].z);
            if mz > best {
                let c2 = closest_2d(p, [t[0].truncate(), t[1].truncate(), t[2].truncate()]);
                if c2.distance_squared(p) <= r2 {
                    best = mz;
                }
            }
        }
        best.is_finite().then_some(best)
    }

    /// 2D horizontal distance from `p` to the nearest triangle (capped at `max_dist`).
    fn nearest_2d(&self, p: Vec2, max_dist: f32) -> f32 {
        if self.tris.is_empty() {
            return max_dist;
        }
        let cx = (p.x / self.cell).floor() as i32;
        let cy = (p.y / self.cell).floor() as i32;
        let max_ring = (max_dist / self.cell).ceil() as i32;
        let mut best_d2 = max_dist * max_dist;
        for &idx in &self.large {
            let t = &self.tris[idx as usize];
            let q = closest_2d(p, [t[0].truncate(), t[1].truncate(), t[2].truncate()]);
            best_d2 = best_d2.min(q.distance_squared(p));
        }
        for ring in 0..=max_ring {
            let min_possible = ((ring - 1).max(0) as f32) * self.cell;
            if min_possible * min_possible >= best_d2 {
                break;
            }
            for dx in -ring..=ring {
                for dy in -ring..=ring {
                    if ring > 0 && dx.abs() != ring && dy.abs() != ring {
                        continue;
                    }
                    let Some(list) = self.cells.get(&(cx + dx, cy + dy)) else {
                        continue;
                    };
                    for &idx in list {
                        let t = &self.tris[idx as usize];
                        let q = closest_2d(p, [t[0].truncate(), t[1].truncate(), t[2].truncate()]);
                        let d2 = q.distance_squared(p);
                        if d2 < best_d2 {
                            best_d2 = d2;
                        }
                    }
                }
            }
        }
        best_d2.sqrt().min(max_dist)
    }

    /// 3D distance from `p` to the nearest triangle (capped at `max_dist`).
    fn nearest_3d(&self, p: Vec3, max_dist: f32) -> f32 {
        if self.tris.is_empty() {
            return max_dist;
        }
        let cx = (p.x / self.cell).floor() as i32;
        let cy = (p.y / self.cell).floor() as i32;
        let max_ring = (max_dist / self.cell).ceil() as i32;
        let mut best_d2 = max_dist * max_dist;
        for &idx in &self.large {
            let q = closest_3d(p, &self.tris[idx as usize]);
            best_d2 = best_d2.min(q.distance_squared(p));
        }
        for ring in 0..=max_ring {
            let min_possible = ((ring - 1).max(0) as f32) * self.cell;
            if min_possible * min_possible >= best_d2 {
                break;
            }
            for dx in -ring..=ring {
                for dy in -ring..=ring {
                    if ring > 0 && dx.abs() != ring && dy.abs() != ring {
                        continue;
                    }
                    let Some(list) = self.cells.get(&(cx + dx, cy + dy)) else {
                        continue;
                    };
                    for &idx in list {
                        let q = closest_3d(p, &self.tris[idx as usize]);
                        let d2 = q.distance_squared(p);
                        if d2 < best_d2 {
                            best_d2 = d2;
                        }
                    }
                }
            }
        }
        best_d2.sqrt().min(max_dist)
    }
}

/// Z of the point `(x, y)` on triangle `t`, if `(x, y)` lies inside `t`'s XY
/// projection.
fn vertical_hit_z(t: &[Vec3; 3], x: f32, y: f32) -> Option<f32> {
    let (ax, ay) = (t[0].x, t[0].y);
    let (bx, by) = (t[1].x - ax, t[1].y - ay);
    let (cx, cy) = (t[2].x - ax, t[2].y - ay);
    let det = bx * cy - by * cx;
    if det.abs() < 1.0e-8 {
        return None;
    }
    let inv = 1.0 / det;
    let (px, py) = (x - ax, y - ay);
    let u = (px * cy - py * cx) * inv;
    let v = (bx * py - by * px) * inv;
    const EPS: f32 = -1.0e-4;
    if u >= EPS && v >= EPS && u + v <= 1.0 - EPS {
        Some(t[0].z + u * (t[1].z - t[0].z) + v * (t[2].z - t[0].z))
    } else {
        None
    }
}

/// Closest point in 2D on triangle `[a, b, c]` to `p` (Ericson, Real-Time
/// Collision Detection, 5.1.5).
fn closest_2d(p: Vec2, [a, b, c]: [Vec2; 3]) -> Vec2 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

/// Closest point in 3D on triangle `[a, b, c]` to `p`.
fn closest_3d(p: Vec3, &[a, b, c]: &[Vec3; 3]) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

/// Precomputed triangle for Möller–Trumbore ray intersection.
#[derive(Clone, Copy)]
struct BvhTri {
    a: Vec3,
    ab: Vec3,
    ac: Vec3,
    centroid: Vec3,
    min: Vec3,
    max: Vec3,
}

#[derive(Clone, Copy)]
struct BvhNode {
    min: Vec3,
    max: Vec3,
    /// Leaf: start index in `tris`. Interior: left child index (right is +1).
    first: u32,
    /// Leaf: triangle count (> 0). Interior: 0.
    count: u32,
}

/// Flat AABB BVH for fast 3D occlusion rays (`sky`).
struct Bvh {
    tris: Vec<BvhTri>,
    nodes: Vec<BvhNode>,
}

impl Bvh {
    fn build(source: &[[Vec3; 3]]) -> Bvh {
        if source.is_empty() {
            return Bvh {
                tris: Vec::new(),
                nodes: Vec::new(),
            };
        }
        let mut tris: Vec<BvhTri> = source
            .iter()
            .map(|t| BvhTri {
                a: t[0],
                ab: t[1] - t[0],
                ac: t[2] - t[0],
                centroid: (t[0] + t[1] + t[2]) * (1.0 / 3.0),
                min: t[0].min(t[1]).min(t[2]),
                max: t[0].max(t[1]).max(t[2]),
            })
            .collect();
        let mut nodes = Vec::with_capacity(tris.len() / 3 + 16);
        nodes.push(BvhNode {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
            first: 0,
            count: tris.len() as u32,
        });
        let mut stack = vec![0usize];
        while let Some(node_idx) = stack.pop() {
            let first = nodes[node_idx].first as usize;
            let count = nodes[node_idx].count as usize;
            let slice = &mut tris[first..first + count];
            let mut bmin = Vec3::splat(f32::INFINITY);
            let mut bmax = Vec3::splat(f32::NEG_INFINITY);
            let mut cmin = Vec3::splat(f32::INFINITY);
            let mut cmax = Vec3::splat(f32::NEG_INFINITY);
            for t in slice.iter() {
                bmin = bmin.min(t.min);
                bmax = bmax.max(t.max);
                cmin = cmin.min(t.centroid);
                cmax = cmax.max(t.centroid);
            }
            nodes[node_idx].min = bmin;
            nodes[node_idx].max = bmax;
            if count <= 8 {
                continue;
            }
            let extent = cmax - cmin;
            let axis = if extent.x >= extent.y && extent.x >= extent.z {
                0
            } else if extent.y >= extent.z {
                1
            } else {
                2
            };
            if extent[axis] < 1.0e-5 {
                continue;
            }
            let mid = 0.5 * (cmin[axis] + cmax[axis]);
            let mut left = 0usize;
            let mut right = count;
            while left < right {
                if slice[left].centroid[axis] < mid {
                    left += 1;
                } else {
                    right -= 1;
                    slice.swap(left, right);
                }
            }
            if left == 0 || left == count {
                left = count / 2;
            }
            let left_idx = nodes.len();
            nodes.push(BvhNode {
                min: Vec3::ZERO,
                max: Vec3::ZERO,
                first: first as u32,
                count: left as u32,
            });
            nodes.push(BvhNode {
                min: Vec3::ZERO,
                max: Vec3::ZERO,
                first: (first + left) as u32,
                count: (count - left) as u32,
            });
            nodes[node_idx].first = left_idx as u32;
            nodes[node_idx].count = 0;
            stack.push(left_idx + 1);
            stack.push(left_idx);
        }
        Bvh { tris, nodes }
    }

    fn any_hit(&self, orig: Vec3, dir: Vec3, t_min: f32, t_max: f32) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let inv = Vec3::new(
            if dir.x.abs() > 1.0e-8 { 1.0 / dir.x } else { f32::INFINITY },
            if dir.y.abs() > 1.0e-8 { 1.0 / dir.y } else { f32::INFINITY },
            if dir.z.abs() > 1.0e-8 { 1.0 / dir.z } else { f32::INFINITY },
        );
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp] as usize];
            if !aabb_hit(node.min, node.max, orig, inv, t_min, t_max) {
                continue;
            }
            if node.count > 0 {
                let start = node.first as usize;
                let end = start + node.count as usize;
                for tri in &self.tris[start..end] {
                    if ray_tri_hit(orig, dir, tri, t_min, t_max) {
                        return true;
                    }
                }
            } else if sp + 2 <= stack.len() {
                stack[sp] = node.first;
                stack[sp + 1] = node.first + 1;
                sp += 2;
            }
        }
        false
    }
}

#[inline]
fn aabb_hit(bmin: Vec3, bmax: Vec3, orig: Vec3, inv: Vec3, t_min: f32, t_max: f32) -> bool {
    let t0 = (bmin - orig) * inv;
    let t1 = (bmax - orig) * inv;
    let lo = t0.min(t1);
    let hi = t0.max(t1);
    let enter = lo.x.max(lo.y).max(lo.z).max(t_min);
    let exit = hi.x.min(hi.y).min(hi.z).min(t_max);
    exit >= enter
}

#[inline]
fn ray_tri_hit(orig: Vec3, dir: Vec3, tri: &BvhTri, t_min: f32, t_max: f32) -> bool {
    let pvec = dir.cross(tri.ac);
    let det = tri.ab.dot(pvec);
    if det.abs() < 1.0e-7 {
        return false;
    }
    let inv_det = 1.0 / det;
    let tvec = orig - tri.a;
    let u = tvec.dot(pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let qvec = tvec.cross(tri.ab);
    let v = dir.dot(qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = tri.ac.dot(qvec) * inv_det;
    t >= t_min && t <= t_max
}
