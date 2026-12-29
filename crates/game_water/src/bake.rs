//! The water field's bake (`kjk_game::water_field`): an area's bodies of
//! water, and its measures on two grids seen from above.
//!
//! 1. **Roles.** Each mesh of the area takes its role and its liquid from
//!    the water files (`water_files`). A texture they leave out takes a
//!    role from its TXI: a cube map, a bump map and `wateralpha` make it
//!    a sea when its `wateralpha` is 1. A see-through one (a `wateralpha`
//!    below 1), such as Telos's puddles of `dxn_water03`, is left out: it
//!    keeps the old drawing until the files name it. A texture without
//!    those fields is never water here.
//! 2. **Bodies.** The flat triangles of the meshes of each role and liquid
//!    are put in buckets by height, 0.1 m apart. Each bucket is a body,
//!    and its height is the mean of its triangles, weighted by their area.
//! 3. **The floor.** Every solid triangle of the rooms, seen from above,
//!    gives the floor's height under each cell: the highest one that lies
//!    under the body's surface plus 1.5 m, so a walkway above the water is
//!    not taken for the sea floor. Where two bodies cover a cell, the higher
//!    one is its surface.
//!    Where nothing lies under the water, the floor is the shore's `deep_m`
//!    below the surface.
//! 4. **Contacts.** The steep triangles that cross the surface (cliffs,
//!    rocks, pylons, hulls) mark the cells where the water meets a wall.
//! 5. **Distances.** The signed distance to the water's edge, and the
//!    distance to the nearest contact, come from exact distance transforms.
//! 6. **Arrival.** A swell crest starts in deep water as a straight front,
//!    and each cell gets the time the front takes to reach it. It slows in
//!    shallow water by the dispersion of water waves at the swell's period,
//!    so the fronts bend toward the shore and crowd together as the sea
//!    gets shallow. The time comes from a shortest-path search over the
//!    grid, with 16 neighbours a cell so the fronts stay round.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use bevy::math::{Mat4, Vec2, Vec3, Vec4};

use kjk_game::viewer::LoadedScene;
use kjk_game::water_field::{
    Body, FumeSource, GpuBody, GpuLiquid, MAX_BODIES, MAX_LIQUIDS, SprayLine, WaterField,
    WaterParams, field_image,
};
use kjk_game::water_files::{Role, WaterFiles};

/// The side of the fine grid and of the coarse grid, in cells.
const FINE_N: usize = 1024;
const COARSE_N: usize = 512;
/// How far past the walkable ground the fine grid reaches, in metres.
const FINE_MARGIN_M: f32 = 40.0;
/// The coarse grid's largest half width around the walkable ground, in
/// metres.
const COARSE_REACH_M: f32 = 1500.0;
/// How far above a body's surface a solid triangle still counts as its floor.
const FLOOR_ABOVE_M: f32 = 1.5;
/// The band around the surface in which a steep triangle is a contact.
const CONTACT_BELOW_M: f32 = 0.6;
const CONTACT_ABOVE_M: f32 = 2.0;
/// The earth's gravity, in m/s².
const G: f32 = 9.81;
/// UV units scrolled per second per unit of an Odyssey mesh's `uv_scroll`
/// (`crates/game/src/falls.rs` and `crates/game_render/src/spawn.rs`).
const UV_PER_SCROLL: f32 = 50.0;

/// One triangle of the area in Bevy's world.
pub(super) struct Tri {
    pub(super) v: [Vec3; 3],
    pub(super) uv: [Vec2; 3],
    /// The index of its texture in `Baked::textures`, or none.
    pub(super) texture: Option<usize>,
}

/// A water triangle with its role, its liquid's index, its texture's name in
/// lower case, and the flow it scrolls with, if any.
pub(super) type WaterTri = (Tri, Role, Option<usize>, String, Option<Vec2>);

/// What a mesh is to the field.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A water surface of a body, with its role and its liquid's number.
    Water(Role, Option<usize>),
    /// The shore strip, which lies over the floor and is part of no body.
    Shore,
    /// Anything that stands in the area: rooms, rocks, hulls.
    Solid,
    /// Not drawn as a surface here: see-through or decals.
    Skip,
}

/// Bakes the water field of `scene` from `files`.
pub fn bake(scene: &LoadedScene, files: &WaterFiles) -> Option<WaterField> {
    let to_bevy = kjk_game::scene::game_to_bevy();
    let liquid_names: Vec<String> = files.liquids.keys().take(MAX_LIQUIDS).cloned().collect();
    let liquid_index = |name: &str| liquid_names.iter().position(|n| n == name);

    let mut water: Vec<WaterTri> = Vec::new();
    let mut solids: Vec<Tri> = Vec::new();
    let mut walk_min = Vec2::splat(f32::MAX);
    let mut walk_max = Vec2::splat(f32::MIN);
    for room in &scene.rooms {
        for tri in &room.floor {
            for p in tri {
                let v = to_bevy * Vec3::from_array(*p);
                walk_min = walk_min.min(Vec2::new(v.x, v.z));
                walk_max = walk_max.max(Vec2::new(v.x, v.z));
            }
        }
    }
    let mut floor_textures: Vec<String> = Vec::new();
    // The ways the water's original textures scroll, which give the sea's
    // direction where the files give none.
    let mut scrolls: Vec<Vec2> = Vec::new();
    for placed in &scene.models {
        let frame = kjk_game::scene::placement(placed);
        for mesh in &placed.ir.meshes {
            if mesh.skin.is_some() || mesh.dangly.is_some() {
                continue;
            }
            let name = mesh.texture.as_deref().unwrap_or("");
            let facts = facts(scene, mesh.texture.as_deref());
            let kind = kind_of(files, name, facts, mesh.alpha, &liquid_index);
            if kind == Kind::Skip {
                continue;
            }
            let node: Mat4 = frame * kjk_game::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            let paints = matches!(kind, Kind::Water(..))
                && files.texture(name).is_some_and(|e| e.paint_depth.is_some());
            let texture = match kind {
                _ if !name.is_empty() && (kind == Kind::Solid || paints) => {
                    let lower = name.to_ascii_lowercase();
                    Some(match floor_textures.iter().position(|t| *t == lower) {
                        Some(at) => at,
                        None => {
                            floor_textures.push(lower);
                            floor_textures.len() - 1
                        }
                    })
                }
                _ => None,
            };
            let mut mesh_flow: Option<Vec2> = None;
            if let (Kind::Water(..), Some(scroll)) = (kind, mesh.uv_scroll)
                && let Some(way) = scroll_way(mesh, node, to_bevy, scroll)
            {
                if let Some(dir) = way.try_normalize() {
                    scrolls.push(dir);
                    mesh_flow = Some(way);
                }
                bevy::log::debug!(
                    "water field: {name} scrolls its pattern toward game angle {:.0} degrees, {:.3} m per unit of scroll",
                    (-way.y).atan2(way.x).to_degrees(),
                    way.length()
                );
            }
            for tri in mesh.indices.as_chunks::<3>().0 {
                let get = |i: u32| mesh.positions.get(i as usize).copied();
                let (Some(a), Some(b), Some(c)) = (get(tri[0]), get(tri[1]), get(tri[2])) else {
                    continue;
                };
                let uv = |i: u32| {
                    Vec2::from_array(mesh.uv1.get(i as usize).copied().unwrap_or([0.0; 2]))
                };
                let world = |p: [f32; 3]| to_bevy * node.transform_point3(Vec3::from_array(p));
                let t = Tri {
                    v: [world(a), world(b), world(c)],
                    uv: [uv(tri[0]), uv(tri[1]), uv(tri[2])],
                    texture,
                };
                match kind {
                    Kind::Water(role, liquid) => {
                        let tri_flow = if role == Role::River {
                            mesh.uv_scroll
                                .and_then(|s| tri_scroll_way(&t.v, &t.uv, s))
                                .or_else(|| {
                                    mesh_flow.map(|w| (w * UV_PER_SCROLL).clamp_length_max(12.0))
                                })
                        } else {
                            mesh_flow
                        };
                        water.push((t, role, liquid, name.to_ascii_lowercase(), tri_flow))
                    }
                    Kind::Solid => solids.push(t),
                    Kind::Shore | Kind::Skip => {}
                }
            }
        }
    }
    // The rivers as a mod's rooms draw them, which can be longer than KOTOR's
    // own that the water above is read from. A mod's stones may stand in them
    // where KOTOR has none.
    let drawn_rooms: Vec<_> = (scene.rooms.iter())
        .filter_map(|room| scene.models.get(room.model?))
        .filter_map(|placed| {
            let meshes = kjk_game::replacement::draw_meshes(&scene.area_data, &placed.ir, true)?;
            let frame = Mat4::from_quat(to_bevy) * kjk_game::scene::placement(placed);
            let rest = kjk_game::scene::node_rest_transforms(&placed.ir.nodes);
            Some((meshes, frame, rest))
        })
        .collect();
    let mut rivers: Vec<[Vec3; 3]> = Vec::new();
    let mut stones: Vec<(usize, [Vec3; 3])> = Vec::new();
    let mut drawn_textures: Vec<&str> = Vec::new();
    for want_rivers in [true, false] {
        let at_river = around(&rivers);
        for (meshes, frame, rest) in &drawn_rooms {
            for mesh in meshes.iter() {
                let name = mesh.texture.as_deref().unwrap_or("");
                let facts = facts(scene, mesh.texture.as_deref());
                let kind = kind_of(files, name, facts, mesh.alpha, &liquid_index);
                if (want_rivers && !matches!(kind, Kind::Water(Role::River, _)))
                    || (!want_rivers && (kind != Kind::Solid || rivers.is_empty()))
                {
                    continue;
                }
                let node = *frame * rest.get(mesh.node).copied().unwrap_or(Mat4::IDENTITY);
                let corner = |i: u32| mesh.positions.get(i as usize).copied();
                let triangles = (mesh.indices.as_chunks::<3>().0.iter()).filter_map(|[a, b, c]| {
                    let corners = [corner(*a)?, corner(*b)?, corner(*c)?];
                    Some(corners.map(|p| node.transform_point3(Vec3::from_array(p))))
                });
                if want_rivers {
                    rivers.extend(triangles);
                    continue;
                }
                let texture =
                    (drawn_textures.iter().position(|t| *t == name)).unwrap_or_else(|| {
                        drawn_textures.push(name);
                        drawn_textures.len() - 1
                    });
                stones.extend(
                    triangles
                        .filter(|corners| meets(around(std::slice::from_ref(corners)), at_river))
                        .map(|corners| (texture, corners)),
                );
            }
        }
    }
    // The height range of every mesh the files name, for the log.
    let mut named: std::collections::BTreeMap<String, (f32, f32, usize)> = Default::default();
    for placed in &scene.models {
        let frame = kjk_game::scene::placement(placed);
        for mesh in &placed.ir.meshes {
            let Some(name) = mesh
                .texture
                .as_deref()
                .filter(|t| files.texture(t).is_some())
            else {
                continue;
            };
            let node: Mat4 = frame * kjk_game::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            let entry = named
                .entry(name.to_ascii_lowercase())
                .or_insert((f32::MAX, f32::MIN, 0));
            for p in &mesh.positions {
                let y = (to_bevy * node.transform_point3(Vec3::from_array(*p))).y;
                entry.0 = entry.0.min(y);
                entry.1 = entry.1.max(y);
            }
            entry.2 += 1;
        }
    }
    bevy::log::debug!("water field: the named meshes' heights (low, high, meshes): {named:?}");
    let falls = crate::fall::find(scene, files);
    let mut bodies = bodies_of(&water, &liquid_names);
    // A body the falls draw in the water system's place is left out.
    bodies.retain(|b| !falls.takes_over(b.height, b.bounds));
    // An area with falls but no body of water still bakes a field, which
    // holds only the ground the falls keep wet.
    if bodies.is_empty() && falls.wet_zones().is_empty() {
        return None;
    }
    if walk_min.x > walk_max.x && bodies.is_empty() {
        return None;
    }
    if walk_min.x > walk_max.x {
        walk_min = Vec2::new(bodies[0].bounds.x, bodies[0].bounds.y);
        walk_max = Vec2::new(bodies[0].bounds.z, bodies[0].bounds.w);
    }
    let fine_min = walk_min - Vec2::splat(FINE_MARGIN_M);
    let fine_max = walk_max + Vec2::splat(FINE_MARGIN_M);
    let (fine_min, fine_span) = square(fine_min, fine_max);
    let mut coarse_min = Vec2::splat(f32::MAX);
    let mut coarse_max = Vec2::splat(f32::MIN);
    for body in &bodies {
        coarse_min = coarse_min.min(Vec2::new(body.bounds.x, body.bounds.y));
        coarse_max = coarse_max.max(Vec2::new(body.bounds.z, body.bounds.w));
    }
    let centre = 0.5 * (walk_min + walk_max);
    coarse_min = coarse_min
        .max(centre - Vec2::splat(COARSE_REACH_M))
        .min(fine_min);
    coarse_max = coarse_max
        .min(centre + Vec2::splat(COARSE_REACH_M))
        .max(fine_min + Vec2::splat(fine_span));
    let (coarse_min, coarse_span) = square(coarse_min, coarse_max);

    let textures = floor_colours(scene, &floor_textures);
    // The painted seas' depths: per texture, the depths at the darkest and
    // the lightest paint, and the range of paint over them all.
    let paint: Vec<Option<[f32; 2]>> = floor_textures
        .iter()
        .map(|name| files.texture(name).and_then(|e| e.paint_depth))
        .collect();
    let paint_range = textures
        .iter()
        .zip(&paint)
        .filter(|(_, p)| p.is_some())
        .fold((f32::MAX, f32::MIN), |(lo, hi), (t, _)| {
            (lo.min(t.green.0), hi.max(t.green.1))
        });
    let shore = &files.shore;
    let sea = &files.sea;
    // The sea's one direction, which its swell, its wind waves and its surf
    // all take: the files' swell_dir, else the way the original's water
    // scrolls, else the way the sea floor rises toward the shore.
    let swell_dir = swell_direction(files).or_else(|| {
        let sum: Vec2 = scrolls.iter().copied().sum();
        sum.try_normalize()
    });
    let grid = |min: Vec2, span: f32, n: usize| Grid {
        min,
        cell: span / n as f32,
        n,
    };
    let fine = grid(fine_min, fine_span, FINE_N);
    let coarse = grid(coarse_min, coarse_span, COARSE_N);
    let layers = Layers {
        bodies: &bodies,
        water: &water,
        solids: &solids,
        rivers: &rivers,
        stones: &stones,
        textures: &textures,
        texture_names: &floor_textures,
        paint: &paint,
        paint_range,
        liquid_names: &liquid_names,
        wet_zones: falls.wet_zones(),
        deep_m: shore.deep_m.max(1.0),
        shelf: shore.shelf.max(0.005),
        swell_period: sea.swell_period.max(1.0),
        swell_m: if shore.spray > 0.0 {
            sea.swell_height
        } else {
            0.0
        },
        break_ratio: shore.break_ratio.max(0.1),
        corners: [
            fine.min,
            fine.min + Vec2::splat(fine.cell * fine.n as f32),
            coarse.min,
            coarse.min + Vec2::splat(coarse.cell * coarse.n as f32),
        ],
    };
    let ((fine_data, swell_dir, fine_floor, fine_offset, spray), early) =
        layers.stored_both(&fine, &coarse, swell_dir);
    bevy::log::debug!(
        "water field: {} stretches of the break line throw spray",
        spray.len()
    );
    let (coarse_data, _, coarse_floor, coarse_offset, _) =
        early.unwrap_or_else(|| layers.stored(&coarse, Some(swell_dir)));
    let deep_floor = coarse_floor.or(fine_floor);

    let mut params = WaterParams {
        // A field with no body draws no water: it only holds wetness.
        info: Vec4::new(
            if bodies.is_empty() { 0.0 } else { 1.0 },
            bodies.len() as f32,
            liquid_names.len() as f32,
            0.0,
        ),
        fine: Vec4::new(fine_min.x, fine_min.y, 1.0 / fine_span, 1.0 / fine_span),
        coarse: Vec4::new(
            coarse_min.x,
            coarse_min.y,
            1.0 / coarse_span,
            1.0 / coarse_span,
        ),
        origins: Vec4::new(
            fine_offset,
            coarse_offset,
            if falls.wet_zones().is_empty() {
                0.0
            } else {
                1.0
            },
            0.0,
        ),
        ..WaterParams::default()
    };
    // The sea has one direction, the swell's, and the wind waves blow that
    // way too.
    params.wind = Vec4::new(sea.wind_speed, swell_dir.x, swell_dir.y, sea.whitecaps);
    params.swell = Vec4::new(sea.swell_height, sea.swell_period, swell_dir.x, swell_dir.y);
    let tiles = crate::waves::TILES_M;
    params.tiles = Vec4::new(tiles[0], tiles[1], tiles[2], sea.wave_scale);
    params.shore_a = Vec4::new(
        shore.break_ratio,
        shore.run_up_m,
        shore.run_up_max_m,
        shore.foam_linger_s,
    );
    params.shore_b = Vec4::new(shore.foam, shore.dry_s, shore.wet, shore.wet_band_m);
    params.shore_c = Vec4::new(shore.collar, shore.collar_m, shore.spray, shore.deep_m);
    params.surf = Vec4::new(
        shore.surf.clamp(0.0, 1.0),
        shore.surf_m.max(0.5),
        shore.swell_show.clamp(0.0, 1.0),
        0.0,
    );
    let wet = &files.wet;
    params.wet = Vec4::new(
        wet.colour.clamp(0.0, 1.0),
        wet.roughness.clamp(0.0, 1.0),
        wet.rise_m.max(0.0),
        0.0,
    );
    for (slot, body) in params.bodies.iter_mut().zip(&bodies) {
        let liquid = body
            .liquid
            .as_deref()
            .and_then(&liquid_index)
            .map_or(-1.0, |i| i as f32);
        *slot = GpuBody {
            info: Vec4::new(body.height, liquid, role_number(body.role), 1.0),
            flow: Vec4::new(body.flow.x, body.flow.y, body.flow.z, 0.0),
        };
    }
    for (slot, name) in params.liquids.iter_mut().zip(&liquid_names) {
        *slot = crate::colour::gpu_liquid(scene, files, name, &bodies, deep_floor);
    }
    let fumes = fume_sources(
        &bodies,
        &params.liquids,
        &liquid_names,
        files,
        walk_min,
        walk_max,
    );
    let _: &[GpuLiquid] = &params.liquids;
    bevy::log::info!(
        "water field: {} bodies {:?}, {} fume sources, fine {:.0} m at {:.2} m, coarse {:.0} m at {:.2} m, swell toward ({:.2}, {:.2})",
        bodies.len(),
        bodies
            .iter()
            .map(|b| (b.role, b.height, b.liquid.clone(), b.textures.clone()))
            .collect::<Vec<_>>(),
        fumes.len(),
        fine_span,
        fine.cell,
        coarse_span,
        coarse.cell,
        swell_dir.x,
        swell_dir.y
    );
    Some(WaterField {
        bodies,
        fine: field_image(FINE_N as u32, fine_data),
        coarse: field_image(COARSE_N as u32, coarse_data),
        params,
        spray,
        fumes,
    })
}

/// Builds rising GPU fume/steam/mist sources across any `Role::Liquid` body
/// whose recipe sets `fumes > 0`. Places emitters evenly within the visible
/// margin around walkable ground so large swamps do not spawn distant puffs.
fn fume_sources(
    bodies: &[Body],
    gpu_liquids: &[GpuLiquid; MAX_LIQUIDS],
    liquid_names: &[String],
    files: &WaterFiles,
    walk_min: Vec2,
    walk_max: Vec2,
) -> Vec<FumeSource> {
    let mut out = Vec::new();
    let vis_min = walk_min - Vec2::splat(24.0);
    let vis_max = walk_max + Vec2::splat(24.0);
    for body in bodies {
        if body.role != Role::Liquid {
            continue;
        }
        let Some(name) = body.liquid.as_deref() else {
            continue;
        };
        let Some(idx) = liquid_names.iter().position(|n| n == name) else {
            continue;
        };
        let Some(liq) = files.liquids.get(name) else {
            continue;
        };
        if liq.fumes <= 0.001 {
            continue;
        }
        let colour = crate::colour::fume_colour(liq, &gpu_liquids[idx]);
        let min_x = body.bounds.x.max(vis_min.x);
        let min_z = body.bounds.y.max(vis_min.y);
        let max_x = body.bounds.z.min(vis_max.x);
        let max_z = body.bounds.w.min(vis_max.y);
        if max_x <= min_x || max_z <= min_z {
            continue;
        }
        let span_x = max_x - min_x;
        let span_z = max_z - min_z;
        let step = (liq.fume_size_m * 3.5).clamp(4.0, 14.0);
        let nx = ((span_x / step).ceil() as usize).clamp(1, 4);
        let nz = ((span_z / step).ceil() as usize).clamp(1, 4);
        for iz in 0..nz {
            let z0 = min_z + (iz as f32 + 0.15) * (span_z / nz as f32);
            let z1 = min_z + (iz as f32 + 0.85) * (span_z / nz as f32);
            for ix in 0..nx {
                let x = min_x + (ix as f32 + 0.5) * (span_x / nx as f32);
                let radius = (0.42 * (span_x / nx as f32)).clamp(0.8, 5.0);
                out.push(FumeSource {
                    from: Vec3::new(x, body.height, z0),
                    to: Vec3::new(x, body.height, z1),
                    radius,
                    density: liq.fumes.clamp(0.0, 1.0),
                    rise: liq.fume_rise.max(0.08),
                    size_m: liq.fume_size_m.max(0.4),
                    glow: liq.fume_glow.clamp(0.0, 1.0),
                    colour,
                });
            }
        }
    }
    out
}

/// World-space XZ flow velocity in metres per second for one river triangle
/// from its UV mapping and Odyssey `uv_scroll`.
fn tri_scroll_way(v: &[Vec3; 3], uv: &[Vec2; 3], scroll: [f32; 2]) -> Option<Vec2> {
    let a = Vec2::new(v[0].x, v[0].z);
    let b = Vec2::new(v[1].x, v[1].z);
    let c = Vec2::new(v[2].x, v[2].z);
    let (e1, e2) = (b - a, c - a);
    let (f1, f2) = (uv[1] - uv[0], uv[2] - uv[0]);
    let det = e1.x * e2.y - e1.y * e2.x;
    if det.abs() < 1e-6 {
        return None;
    }
    let inv = bevy::math::Mat2::from_cols(e1, e2).inverse();
    let m = bevy::math::Mat2::from_cols(f1, f2) * inv;
    if m.determinant().abs() < 1e-9 {
        return None;
    }
    let vel = m.inverse() * (-Vec2::from_array(scroll) * UV_PER_SCROLL);
    (vel.is_finite() && vel.length_squared() > 1e-6).then(|| vel.clamp_length_max(12.0))
}

/// The way, in Bevy's xz, that a scrolling texture's pattern moves across
/// a mesh's first triangle with any area, per unit of scroll: the material
/// adds the scroll to the UVs, so the pattern moves against it.
fn scroll_way(
    mesh: &asset_odyssey::model::MeshIr,
    node: Mat4,
    to_bevy: bevy::math::Quat,
    scroll: [f32; 2],
) -> Option<Vec2> {
    for tri in mesh.indices.as_chunks::<3>().0 {
        let p = |i: u32| {
            let v =
                to_bevy * node.transform_point3(Vec3::from_array(*mesh.positions.get(i as usize)?));
            Some(Vec2::new(v.x, v.z))
        };
        let uv = |i: u32| Some(Vec2::from_array(*mesh.uv1.get(i as usize)?));
        let (Some(a), Some(b), Some(c)) = (p(tri[0]), p(tri[1]), p(tri[2])) else {
            continue;
        };
        let (Some(ua), Some(ub), Some(uc)) = (uv(tri[0]), uv(tri[1]), uv(tri[2])) else {
            continue;
        };
        // The UVs as a function of xz: uv = ua + m (xz - a).
        let (e1, e2) = (b - a, c - a);
        let (f1, f2) = (ub - ua, uc - ua);
        let det = e1.x * e2.y - e1.y * e2.x;
        if det.abs() < 1e-6 {
            continue;
        }
        let inv = bevy::math::Mat2::from_cols(e1, e2).inverse();
        let m = bevy::math::Mat2::from_cols(f1, f2) * inv;
        if m.determinant().abs() < 1e-9 {
            continue;
        }
        return Some(m.inverse() * -Vec2::from_array(scroll));
    }
    None
}

fn role_number(role: Role) -> f32 {
    match role {
        Role::Sea => 0.0,
        Role::Shore => 1.0,
        Role::River => 2.0,
        Role::Pool => 3.0,
        _ => 4.0,
    }
}

fn facts<'a>(
    scene: &'a LoadedScene,
    texture: Option<&str>,
) -> Option<&'a asset_odyssey::texture::TextureFacts> {
    let name = texture?;
    scene
        .textures
        .get(name)
        .or_else(|| scene.textures.get(&name.to_ascii_lowercase()))
        .map(|ir| &ir.facts)
}

fn kind_of(
    files: &WaterFiles,
    name: &str,
    facts: Option<&asset_odyssey::texture::TextureFacts>,
    alpha: f32,
    liquid_index: &impl Fn(&str) -> Option<usize>,
) -> Kind {
    if let Some(entry) = files.texture(name) {
        let liquid = entry.liquid.as_deref().and_then(liquid_index);
        return match entry.role {
            Role::Shore => Kind::Shore,
            Role::NotWater => Kind::Solid,
            role if role.is_body() => Kind::Water(role, liquid),
            _ => Kind::Skip,
        };
    }
    if let Some(facts) = facts
        && facts.envmap.is_some()
        && facts.bumpmap.is_some()
        && let Some(water_alpha) = facts.water_alpha
    {
        // A see-through pool the files leave out keeps the old drawing, so
        // it stays out of the field, and only the floor seen through it
        // counts.
        if water_alpha < 1.0 {
            bevy::log::debug!(
                "water field: {name} is see-through water the map does not name, so it keeps the old drawing"
            );
        }
        return if water_alpha >= 1.0 {
            Kind::Water(Role::Sea, None)
        } else {
            Kind::Skip
        };
    }
    let see_through = alpha < 0.99
        || facts
            .is_some_and(|f| f.decal || f.blending != asset_odyssey::texture::Blending::Default);
    if see_through { Kind::Skip } else { Kind::Solid }
}

/// The bodies of the water triangles: buckets by role, liquid and height.
fn bodies_of(water: &[WaterTri], liquids: &[String]) -> Vec<Body> {
    struct Bucket {
        role: Role,
        liquid: Option<usize>,
        height: f32,
        weight: f32,
        min: Vec2,
        max: Vec2,
        textures: Vec<String>,
        flow_sum: Vec2,
        flow_weight: f32,
    }
    let mut buckets: Vec<Bucket> = Vec::new();
    for (tri, role, liquid, texture, flow) in water {
        let n = (tri.v[1] - tri.v[0]).cross(tri.v[2] - tri.v[0]);
        let len = n.length();
        let min_ny = if *role == Role::River { 0.15 } else { 0.9 };
        if len < 1e-6 || (n.y / len).abs() < min_ny {
            continue;
        }
        let area = 0.5 * len;
        let y = (tri.v[0].y + tri.v[1].y + tri.v[2].y) / 3.0;
        let lo = tri
            .v
            .iter()
            .fold(Vec2::splat(f32::MAX), |m, v| m.min(Vec2::new(v.x, v.z)));
        let hi = tri
            .v
            .iter()
            .fold(Vec2::splat(f32::MIN), |m, v| m.max(Vec2::new(v.x, v.z)));
        let found = buckets.iter_mut().find(|b| {
            b.role == *role
                && b.liquid == *liquid
                && (*role == Role::River || (b.height / b.weight - y).abs() < 0.1)
        });
        let bucket = match found {
            Some(bucket) => bucket,
            None => {
                buckets.push(Bucket {
                    role: *role,
                    liquid: *liquid,
                    height: 0.0,
                    weight: 0.0,
                    min: lo,
                    max: hi,
                    textures: Vec::new(),
                    flow_sum: Vec2::ZERO,
                    flow_weight: 0.0,
                });
                buckets.last_mut().expect("just pushed")
            }
        };
        bucket.height += y * area;
        bucket.weight += area;
        bucket.min = bucket.min.min(lo);
        bucket.max = bucket.max.max(hi);
        if let Some(f) = flow {
            bucket.flow_sum += *f * area;
            bucket.flow_weight += area;
        }
        if !bucket.textures.contains(texture) {
            bucket.textures.push(texture.clone());
        }
    }
    buckets.sort_by(|a, b| b.weight.partial_cmp(&a.weight).unwrap_or(Ordering::Equal));
    buckets
        .into_iter()
        .take(MAX_BODIES)
        .map(|b| {
            let flow = if b.flow_weight > 0.0 {
                let mean = b.flow_sum / b.flow_weight;
                let speed = mean.length();
                if speed > 1e-4 {
                    Vec3::new(mean.x / speed, mean.y / speed, speed)
                } else {
                    Vec3::ZERO
                }
            } else {
                Vec3::ZERO
            };
            Body {
                role: b.role,
                liquid: b.liquid.map(|i| liquids[i].clone()),
                height: b.height / b.weight,
                bounds: Vec4::new(b.min.x, b.min.y, b.max.x, b.max.y),
                textures: b.textures,
                flow,
            }
        })
        .collect()
}

/// A square around `min` and `max`, as its corner and its side.
fn square(min: Vec2, max: Vec2) -> (Vec2, f32) {
    let span = (max - min).max_element().max(32.0);
    let centre = 0.5 * (min + max);
    (centre - Vec2::splat(0.5 * span), span)
}

/// The swell's direction of travel in Bevy's xz, when the sea file gives
/// one.
fn swell_direction(files: &WaterFiles) -> Option<Vec2> {
    let deg = files.sea.swell_dir?;
    let r = deg.to_radians();
    Some(Vec2::new(r.cos(), -r.sin()))
}

/// Each floor texture, kept small enough to look up its colour.
fn floor_colours(scene: &LoadedScene, names: &[String]) -> Vec<FloorTexture> {
    names
        .iter()
        .map(|name| {
            let ir = scene.textures.get(name).or_else(|| {
                scene
                    .textures
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(name))
                    .map(|(_, v)| v)
            });
            FloorTexture::of(ir)
        })
        .collect()
}

/// A floor texture, kept at a small size to look up its colour.
pub(crate) struct FloorTexture {
    pub(super) side: (usize, usize),
    pub(super) rgb: Vec<Vec3>,
    /// The darkest and the lightest green of the level of at most 64 texels
    /// a side, which sets the range of a painted sea's depths.
    pub(super) green: (f32, f32),
}

impl FloorTexture {
    /// The level of at most 512 texels a side is kept and read with a
    /// bilinear filter. The level of 64 texels read at its nearest texel
    /// drew Lehon's painted sea, about 6 m a texel, as blocks with straight
    /// edges (round 10).
    fn of(ir: Option<&asset_odyssey::texture::TextureIr>) -> FloorTexture {
        let grey = FloorTexture {
            side: (1, 1),
            rgb: vec![Vec3::splat(0.4)],
            green: (0.4, 0.4),
        };
        let Some(ir) = ir else { return grey };
        if ir.cube || ir.mips.is_empty() {
            return grey;
        }
        let decoded = ir.decoded();
        let level_of = |most: usize| {
            let mut level = 0;
            while level + 1 < decoded.mips.len()
                && ((decoded.width as usize >> level) > most
                    || (decoded.height as usize >> level) > most)
            {
                level += 1;
            }
            let w = (decoded.width as usize >> level).max(1);
            let h = (decoded.height as usize >> level).max(1);
            let data = &decoded.mips[level];
            (data.len() >= w * h * 4).then(|| {
                let rgb: Vec<Vec3> = data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .take(w * h)
                    .map(|p| Vec3::new(lin(p[0]), lin(p[1]), lin(p[2])))
                    .collect();
                ((w, h), rgb)
            })
        };
        let (Some((side, rgb)), Some((_, small))) = (level_of(512), level_of(64)) else {
            return grey;
        };
        let green = small.iter().fold((f32::MAX, f32::MIN), |(lo, hi), c| {
            (lo.min(c.y), hi.max(c.y))
        });
        FloorTexture { side, rgb, green }
    }

    fn at(&self, uv: Vec2) -> Vec3 {
        let (w, h) = self.side;
        let x = uv.x.rem_euclid(1.0) * w as f32 - 0.5;
        let y = uv.y.rem_euclid(1.0) * h as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let texel = |dx: f32, dy: f32| {
            let tx = ((x0 + dx) as i64).rem_euclid(w as i64) as usize;
            let ty = ((y0 + dy) as i64).rem_euclid(h as i64) as usize;
            self.rgb[ty * w + tx]
        };
        let top = texel(0.0, 0.0).lerp(texel(1.0, 0.0), fx);
        let bottom = texel(0.0, 1.0).lerp(texel(1.0, 1.0), fx);
        top.lerp(bottom, fy)
    }
}

/// An sRGB byte as linear light.
pub(crate) fn lin(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub(super) struct Grid {
    pub(super) min: Vec2,
    pub(super) cell: f32,
    pub(super) n: usize,
}

impl Grid {
    fn centre(&self, x: usize, z: usize) -> Vec2 {
        self.min + Vec2::new(x as f32 + 0.5, z as f32 + 0.5) * self.cell
    }

    /// The cells whose centres a triangle's extent covers.
    fn cover(&self, v: &[Vec3; 3]) -> Option<(usize, usize, usize, usize)> {
        let lo = v
            .iter()
            .fold(Vec2::splat(f32::MAX), |m, p| m.min(Vec2::new(p.x, p.z)));
        let hi = v
            .iter()
            .fold(Vec2::splat(f32::MIN), |m, p| m.max(Vec2::new(p.x, p.z)));
        let a = ((lo - self.min) / self.cell - 0.5).ceil();
        let b = ((hi - self.min) / self.cell - 0.5).floor();
        let n = self.n as f32 - 1.0;
        if b.x < 0.0 || b.y < 0.0 || a.x > n || a.y > n {
            return None;
        }
        let a = a.max(Vec2::ZERO);
        let b = b.min(Vec2::splat(n));
        if a.x > b.x || a.y > b.y {
            return None;
        }
        Some((a.x as usize, a.y as usize, b.x as usize, b.y as usize))
    }
}

/// The barycentric weights of `p` in the triangle's xz, when it is inside.
fn inside(v: &[Vec3; 3], p: Vec2) -> Option<[f32; 3]> {
    let d = (v[1].z - v[2].z) * (v[0].x - v[2].x) + (v[2].x - v[1].x) * (v[0].z - v[2].z);
    if d.abs() < 1e-8 {
        return None;
    }
    let w0 = ((v[1].z - v[2].z) * (p.x - v[2].x) + (v[2].x - v[1].x) * (p.y - v[2].z)) / d;
    let w1 = ((v[2].z - v[0].z) * (p.x - v[2].x) + (v[0].x - v[2].x) * (p.y - v[2].z)) / d;
    let w2 = 1.0 - w0 - w1;
    (w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4).then_some([w0, w1, w2])
}

/// The layers of one grid, as `Layers::bake` gives them.
pub(super) type Baked = (Vec<u8>, Vec2, Option<Vec3>, f32, Vec<SprayLine>);

pub(super) struct Layers<'a> {
    pub(super) bodies: &'a [Body],
    pub(super) water: &'a [WaterTri],
    pub(super) solids: &'a [Tri],
    /// The rivers' triangles as a mod draws them, where one does.
    pub(super) rivers: &'a [[Vec3; 3]],
    /// The triangles at a river's surface that a mod draws, each with the
    /// number of its texture.
    pub(super) stones: &'a [(usize, [Vec3; 3])],
    pub(super) textures: &'a [FloorTexture],
    /// The floor textures' names, for the log.
    pub(super) texture_names: &'a [String],
    pub(super) liquid_names: &'a [String],
    /// The places the falls keep wet, which the wetness measure holds.
    pub(super) wet_zones: &'a [crate::fall::WetZone],
    pub(super) deep_m: f32,
    pub(super) shelf: f32,
    pub(super) swell_period: f32,
    /// The swell's height in deep water, 0 when the shore throws no spray.
    pub(super) swell_m: f32,
    /// The share of the depth at which a wave breaks.
    pub(super) break_ratio: f32,
    /// Per floor texture, the depths a painted sea's texture gives at its
    /// darkest and lightest paint.
    pub(super) paint: &'a [Option<[f32; 2]>],
    /// The darkest and the lightest paint's green, over every painted sea.
    pub(super) paint_range: (f32, f32),
    /// The corners of both grids, so their arrival times share one origin.
    pub(super) corners: [Vec2; 4],
}

impl Layers<'_> {
    /// Water with no floor under it (`depth` infinite) takes the depth of
    /// the nearest water that has one, plus the shore's shelf grade times
    /// the distance to it, at most the deep depth (and at least 30 m), so
    /// the sea does not turn deep in one step where the rooms' floor ends.
    fn shelve(&self, grid: &Grid, depth: &mut [f32]) {
        let n = grid.n;
        let deepest = self.deep_m.max(30.0);
        let mut heap = BinaryHeap::new();
        for (cell, d) in depth.iter().enumerate() {
            if d.is_finite() && *d > 0.0 {
                heap.push(Visit(*d, cell));
            }
        }
        let step = [
            grid.cell * self.shelf,
            grid.cell * std::f32::consts::SQRT_2 * self.shelf,
        ];
        while let Some(Visit(d, cell)) = heap.pop() {
            if d > depth[cell] {
                continue;
            }
            let (x, z) = ((cell % n) as i32, (cell / n) as i32);
            for (dx, dz) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let (nx, nz) = (x + dx, z + dz);
                if nx < 0 || nz < 0 || nx >= n as i32 || nz >= n as i32 {
                    continue;
                }
                let next = nz as usize * n + nx as usize;
                let nd = (d + step[usize::from(dx != 0 && dz != 0)]).min(deepest);
                if nd < depth[next] {
                    depth[next] = nd;
                    heap.push(Visit(nd, next));
                }
            }
        }
        for d in depth.iter_mut() {
            if !d.is_finite() {
                *d = deepest;
            }
        }
    }

    /// The three layers of `grid`, as RGBA16Float halves, the swell's
    /// direction (`swell_dir`, or the way the sea floor rises toward the
    /// shore when it is none), and the mean colour of the textured floor
    /// under the deep water, when some lies there.
    pub(super) fn bake(&self, grid: &Grid, swell_dir: Option<Vec2>) -> Baked {
        let n = grid.n;
        let cells = n * n;
        // The body over each cell, and its surface.
        let mut body = vec![-1i32; cells];
        let mut painted = vec![f32::INFINITY; cells];
        let mut paint_rgb = vec![Vec3::splat(-1.0); cells];
        let mut river_surface = vec![f32::NAN; cells];
        let mut river_flow = vec![Vec2::ZERO; cells];
        let mut river_flow_w = vec![0.0f32; cells];
        let mut is_river_cell = vec![false; cells];
        for (tri, role, liquid, _, tri_flow) in self.water {
            let tri_y = (tri.v[0].y + tri.v[1].y + tri.v[2].y) / 3.0;
            let liq_name = liquid.map(|i| self.liquid_names[i].as_str());
            let Some((index, _)) = self
                .bodies
                .iter()
                .enumerate()
                .filter(|(_, b)| b.role == *role && b.liquid.as_deref() == liq_name)
                .map(|(i, b)| (i, (b.height - tri_y).abs()))
                .filter(|(_, dy)| *role == Role::River || *dy < 0.18)
                .min_by(|a, b| a.1.total_cmp(&b.1))
            else {
                continue;
            };
            let Some((x0, z0, x1, z1)) = grid.cover(&tri.v) else {
                continue;
            };
            let is_river = *role == Role::River;
            for z in z0..=z1 {
                for x in x0..=x1 {
                    if let Some(w) = inside(&tri.v, grid.centre(x, z)) {
                        let at = z * n + x;
                        let cell = &mut body[at];
                        let local_y = if is_river {
                            w[0] * tri.v[0].y + w[1] * tri.v[1].y + w[2] * tri.v[2].y
                        } else {
                            self.bodies[index].height
                        };
                        let cur_y = if *cell < 0 {
                            f32::NEG_INFINITY
                        } else if river_surface[at].is_finite() {
                            river_surface[at]
                        } else {
                            self.bodies[*cell as usize].height
                        };
                        // The higher body wins: it is the surface seen from
                        // above, as a raised pool over a sea, or Lehon's
                        // painted sea 0.2 m over its far ocean's plane.
                        if *cell < 0 || cur_y < local_y {
                            *cell = index as i32;
                            painted[at] = f32::INFINITY;
                            paint_rgb[at] = Vec3::splat(-1.0);
                            if is_river {
                                river_surface[at] = local_y;
                                is_river_cell[at] = true;
                                if let Some(fv) = tri_flow {
                                    river_flow[at] = *fv;
                                    river_flow_w[at] = 1.0;
                                }
                            } else {
                                river_surface[at] = f32::NAN;
                                is_river_cell[at] = false;
                                river_flow[at] = Vec2::ZERO;
                                river_flow_w[at] = 0.0;
                            }
                            if let Some(t) = tri.texture
                                && let Some([dark_m, light_m]) = self.paint[t]
                            {
                                let uv = tri.uv[0] * w[0] + tri.uv[1] * w[1] + tri.uv[2] * w[2];
                                let (lo, hi) = self.paint_range;
                                let paint = self.textures[t].at(uv);
                                let light = ((paint.y - lo) / (hi - lo).max(1e-4)).clamp(0.0, 1.0);
                                painted[at] = dark_m + (light_m - dark_m) * light;
                                paint_rgb[at] = paint;
                            }
                        } else if is_river
                            && is_river_cell[at]
                            && (cur_y - local_y).abs() < 0.25
                            && let Some(fv) = tri_flow
                        {
                            river_flow[at] += *fv;
                            river_flow_w[at] += 1.0;
                        }
                    }
                }
            }
        }
        for cell in 0..cells {
            if river_flow_w[cell] > 1.0 {
                river_flow[cell] /= river_flow_w[cell];
            }
        }
        // A cell outside every body's mesh takes the nearest body.
        // How far each cell lies inside the meshes of its own body, so a
        // pool can fade where its own mesh ends, even where a lower pool's
        // mesh carries on under it. A sea needs none and keeps 50 m.
        let mut to_mesh_edge = vec![0.0f32; cells];
        for (index, b) in self.bodies.iter().enumerate() {
            let own: Vec<bool> = body.iter().map(|c| *c == index as i32).collect();
            if !own.iter().any(|o| *o) {
                continue;
            }
            if matches!(b.role, Role::Sea | Role::Shore) {
                for (cell, o) in own.iter().enumerate() {
                    if *o {
                        to_mesh_edge[cell] = 50.0;
                    }
                }
                continue;
            }
            // A pool does not end where a same-level or higher pool of the same
            // liquid overlaps it — it carries on underneath, where the shader
            // smoothly fades it out under the higher pool's first 0.8 m. Only
            // dry ground or a lower pool marks an exterior edge of this body,
            // preventing a discontinuous jump from own_edge=0 to under=1 along
            // the grid's cell staircase.
            let foreign: Vec<bool> = body
                .iter()
                .map(|&c| {
                    if c < 0 {
                        return true;
                    }
                    let ob = &self.bodies[c as usize];
                    !(ob.role == b.role && ob.liquid == b.liquid && ob.height >= b.height - 0.30)
                })
                .collect();
            let inside = distance(&foreign, n, grid.cell);
            for (cell, o) in own.iter().enumerate() {
                if *o {
                    to_mesh_edge[cell] = inside[cell];
                }
            }
        }
        fill_nearest(&mut body, n);
        // Propagate exact sloping river elevations into adjacent bank, rock,
        // and pier cells so bed depth, obstacle contacts, and bank wetness
        // follow the local river surface along its slope.
        if is_river_cell.iter().any(|&r| r) {
            fill_nearest_river_surface(&mut river_surface, &body, self.bodies, n, 24);
        }
        let surface = |cell: usize| {
            let b = body[cell];
            if b < 0 {
                f32::NAN
            } else if river_surface[cell].is_finite() {
                river_surface[cell]
            } else {
                self.bodies[b as usize].height
            }
        };
        // The floor, its colour, and the contacts.
        let mut floor = vec![f32::NEG_INFINITY; cells];
        let mut colour = vec![Vec3::splat(-1.0); cells];
        let mut contact = vec![false; cells];
        for tri in self.solids {
            let Some((x0, z0, x1, z1)) = grid.cover(&tri.v) else {
                // A small steep triangle may cover no centre: its points
                // still mark contacts below.
                self.mark_contact(grid, tri, &surface, &is_river_cell, &mut contact);
                continue;
            };
            let nrm = (tri.v[1] - tri.v[0]).cross(tri.v[2] - tri.v[0]);
            let ny = (nrm.y / nrm.length().max(1e-9)).abs();
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let cell = z * n + x;
                    let Some(w) = inside(&tri.v, grid.centre(x, z)) else {
                        continue;
                    };
                    let y = w[0] * tri.v[0].y + w[1] * tri.v[1].y + w[2] * tri.v[2].y;
                    let top = surface(cell);
                    let floor_above = if is_river_cell[cell] {
                        0.65
                    } else {
                        FLOOR_ABOVE_M
                    };
                    if !top.is_nan() && y <= top + floor_above && y > floor[cell] {
                        floor[cell] = y;
                        if let Some(t) = tri.texture {
                            let uv = tri.uv[0] * w[0] + tri.uv[1] * w[1] + tri.uv[2] * w[2];
                            colour[cell] = self.textures[t].at(uv);
                        }
                    }
                    // On rivers, only solids crossing within 0.48 m of the
                    // local waterline (rocks, bridge piers, islands, banks,
                    // roots) mark contact so overhanging bridge spans above the
                    // stream do not register as submerged walls.
                    let contact_above = if is_river_cell[cell] {
                        0.48
                    } else {
                        CONTACT_ABOVE_M
                    };
                    if ny < 0.72
                        && !top.is_nan()
                        && y > top - CONTACT_BELOW_M
                        && y < top + contact_above
                    {
                        contact[cell] = true;
                    }
                }
            }
            if ny < 0.72 {
                self.mark_contact(grid, tri, &surface, &is_river_cell, &mut contact);
            }
        }
        // Where a mod draws the river's rooms, its stones take the place of
        // KOTOR's, which may not be drawn at all.
        if !self.stones.is_empty() {
            let stands = stones_in_river(self.stones, &river_surface, grid);
            for cell in (0..cells).filter(|&cell| is_river_cell[cell]) {
                contact[cell] = stands[cell];
            }
        }
        {
            let mut by_texture: std::collections::BTreeMap<&str, usize> = Default::default();
            for tri in self.solids {
                let nrm = (tri.v[1] - tri.v[0]).cross(tri.v[2] - tri.v[0]);
                if (nrm.y / nrm.length().max(1e-9)).abs() >= 0.72 {
                    continue;
                }
                let centre = (tri.v[0] + tri.v[1] + tri.v[2]) / 3.0;
                let g = (Vec2::new(centre.x, centre.z) - grid.min) / grid.cell;
                if g.x < 0.0 || g.y < 0.0 || g.x >= n as f32 || g.y >= n as f32 {
                    continue;
                }
                let top = surface(g.y as usize * n + g.x as usize);
                let lo = tri.v.iter().map(|v| v.y).fold(f32::MAX, f32::min);
                let hi = tri.v.iter().map(|v| v.y).fold(f32::MIN, f32::max);
                if !top.is_nan() && lo < top + CONTACT_ABOVE_M && hi > top - CONTACT_BELOW_M {
                    let name = tri
                        .texture
                        .map_or("(none)", |t| self.texture_names[t].as_str());
                    *by_texture.entry(name).or_default() += 1;
                }
            }
            bevy::log::debug!(
                "water field: steep triangles at the waterline, by texture: {by_texture:?}"
            );
        }
        // Under a painted sea the colour layer holds the paint.
        for cell in 0..cells {
            if paint_rgb[cell].x >= 0.0 {
                colour[cell] = paint_rgb[cell];
            }
        }
        let mut depth = vec![0.0f32; cells];
        for cell in 0..cells {
            let top = surface(cell);
            depth[cell] = if top.is_nan() {
                -50.0
            } else if floor[cell].is_finite() {
                // Under a painted sea the rooms' floor only finds the
                // waterline: the paint gives the depth, held down near the
                // waterline below.
                let room = top - floor[cell];
                if painted[cell].is_finite() && room > 0.0 {
                    painted[cell]
                } else {
                    room
                }
            } else {
                painted[cell]
            };
        }
        self.shelve(grid, &mut depth);
        {
            let finite: Vec<f32> = painted.iter().copied().filter(|d| d.is_finite()).collect();
            let wet: Vec<f32> = depth.iter().copied().filter(|d| *d > 0.0).collect();
            bevy::log::debug!(
                "water field: {} of {} cells painted (range {:?}, depths {:.1} to {:.1}); wet cells' mean depth {:.2} m",
                finite.len(),
                cells,
                self.paint_range,
                finite.iter().copied().fold(f32::MAX, f32::min),
                finite.iter().copied().fold(f32::MIN, f32::max),
                wet.iter().sum::<f32>() / wet.len().max(1) as f32,
            );
        }
        // Where the floor drops steeply from land into deep water in one
        // or two cells, the water meets a wall too.
        for z in 1..n - 1 {
            for x in 1..n - 1 {
                let cell = z * n + x;
                if depth[cell] <= 0.0 {
                    continue;
                }
                let around = [cell - 1, cell + 1, cell - n, cell + n];
                if around.iter().any(|&o| depth[o] < -0.4) && depth[cell] > 1.2 + 1.5 * grid.cell {
                    contact[cell] = true;
                }
            }
        }
        let wet: Vec<bool> = depth.iter().map(|d| *d > 0.0).collect();
        let dry: Vec<bool> = wet.iter().map(|w| !w).collect();
        let to_dry = distance(&dry, n, grid.cell);
        let to_wet = distance(&wet, n, grid.cell);
        // A painted sea's depth falls to the waterline at the shore's shelf
        // grade, from a few centimetres at the line itself.
        for cell in 0..cells {
            if wet[cell] && painted[cell].is_finite() {
                depth[cell] = depth[cell].min(0.05 + self.shelf * to_dry[cell]);
            }
        }
        let edge: Vec<f32> = (0..cells)
            .map(|c| if wet[c] { to_dry[c] } else { -to_wet[c] })
            .collect();
        let to_contact = distance(&contact, n, grid.cell);
        if is_river_cell.iter().any(|&r| r) {
            bake_river_flow(
                grid,
                &is_river_cell,
                &river_surface,
                &depth,
                &edge,
                &to_contact,
                &mut river_flow,
            );
        }
        let swell_dir = swell_dir.unwrap_or_else(|| shoreward(&depth, n, self.deep_m));
        let arrival = self.arrival(grid, &depth, swell_dir);
        let (dir, slowness) = gradient(&arrival, n, grid.cell, swell_dir);
        // The f16 the shader reads keeps 11 bits, so each grid stores its
        // times from its own earliest, which the shader adds back before the
        // two grids blend: a few hundred seconds kept only a quarter of a
        // second, which drew the swash's front in steps.
        let offset = arrival.iter().copied().fold(f32::MAX, f32::min).max(0.0);

        let of_river: Vec<bool> = (body.iter())
            .map(|&b| b >= 0 && self.bodies[b as usize].role == Role::River)
            .collect();
        let away = away_from_river(is_river_cell, self.rivers, grid);

        let mut out = Vec::with_capacity(cells * 4 * 2 * 4);
        let mut push = |v: [f32; 4]| {
            for c in v {
                let c = if c.is_finite() {
                    c.clamp(-60000.0, 60000.0)
                } else {
                    0.0
                };
                out.extend_from_slice(&asset_odyssey::lightmap::f32_to_f16(c).to_le_bytes());
            }
        };
        for cell in 0..cells {
            // Each cell without water of its own takes the level of the
            // nearest body, so without this a river drew its wet line round
            // every pit behind its banks that is deeper than the river.
            if of_river[cell] && away[cell] > RIVER_MEETS_M {
                let away = away[cell].min(200.0);
                push([-50.0, -away, away, body[cell] as f32]);
                continue;
            }
            push([
                depth[cell].clamp(-50.0, 500.0),
                edge[cell].clamp(-200.0, 2000.0),
                to_contact[cell].min(500.0),
                body[cell] as f32,
            ]);
        }
        for cell in 0..cells {
            push([
                arrival[cell] - offset,
                dir[cell].x,
                dir[cell].y,
                slowness[cell],
            ]);
        }
        let wet: Vec<(f32, f32)> = (0..cells)
            .map(|cell| self.wetness(grid.centre(cell % n, cell / n)))
            .collect();
        for cell in 0..cells {
            let c = colour[cell];
            push([wet[cell].0, c.x, c.y, c.z]);
        }
        for cell in 0..cells {
            let (wet_val, wet_base) = wet[cell];
            let base = if wet_val > 0.001 {
                wet_base
            } else if river_surface[cell].is_finite() {
                river_surface[cell]
            } else {
                0.0
            };
            let rf = river_flow[cell];
            push([base, to_mesh_edge[cell].min(50.0), rf.x, rf.y]);
        }
        let (mut floor_sum, mut floor_n) = (Vec3::ZERO, 0usize);
        for cell in 0..cells {
            if depth[cell] > 0.5 * self.deep_m && colour[cell].x >= 0.0 {
                floor_sum += colour[cell];
                floor_n += 1;
            }
        }
        // Only a floor under at least a twentieth of the deep water counts.
        let deep_cells = depth.iter().filter(|d| **d > 0.5 * self.deep_m).count();
        let deep_floor =
            (floor_n > 0 && floor_n * 20 >= deep_cells).then(|| floor_sum / floor_n as f32);
        let spray = self.break_line(grid, &depth, &edge, &body, &dir);
        (out, swell_dir, deep_floor, offset, spray)
    }

    /// Stretches of the line where the swell breaks, at least 5 m apart and
    /// 5 m long, along the shore: where the water is about as deep as the
    /// depth at which the swell, grown by Green's law, reaches the break
    /// ratio of the depth. The cells nearest the waterline come first, so
    /// the stretches follow the surf in front of the beach and not the far
    /// flats of a shallow lagoon that are as deep. At most `MAX_SPRAY` of
    /// them.
    fn break_line(
        &self,
        grid: &Grid,
        depth: &[f32],
        edge: &[f32],
        body: &[i32],
        dir: &[Vec2],
    ) -> Vec<SprayLine> {
        const SPACING_M: f32 = 5.0;
        const MAX_SPRAY: usize = 192;
        if self.swell_m <= 0.0 {
            return Vec::new();
        }
        // H (deep / d)^0.25 = ratio d, so d = (H deep^0.25 / ratio)^0.8.
        let breaks = (self.swell_m * self.deep_m.powf(0.25) / self.break_ratio).powf(0.8);
        let n = grid.n;
        let mut cells: Vec<usize> = (0..n * n)
            .filter(|&cell| {
                let d = depth[cell];
                d >= 0.85 * breaks && d <= 1.15 * breaks && edge[cell] > 0.0
            })
            .collect();
        cells.sort_by(|&a, &b| edge[a].total_cmp(&edge[b]));
        let mut out: Vec<SprayLine> = Vec::new();
        for cell in cells {
            let Some(at) = usize::try_from(body[cell])
                .ok()
                .and_then(|b| self.bodies.get(b))
            else {
                continue;
            };
            if !matches!(at.role, Role::Sea | Role::Shore) {
                continue;
            }
            let p = grid.centre(cell % n, cell / n);
            let spaced = SPACING_M * SPACING_M;
            if out.iter().any(|l| {
                Vec2::new(0.5 * (l.from.x + l.to.x), 0.5 * (l.from.z + l.to.z)).distance_squared(p)
                    < spaced
            }) {
                continue;
            }
            let travel = dir[cell].normalize_or(Vec2::Y);
            let along = travel.perp() * (0.5 * SPACING_M);
            let liquid = (at.liquid.as_deref())
                .and_then(|name| self.liquid_names.iter().position(|l| l == name))
                .unwrap_or(0);
            out.push(SprayLine {
                from: Vec3::new(p.x - along.x, at.height, p.y - along.y),
                to: Vec3::new(p.x + along.x, at.height, p.y + along.y),
                travel,
                liquid,
            });
            if out.len() >= MAX_SPRAY {
                break;
            }
        }
        out
    }

    /// How wet the falls keep the ground at `at`, from 0 to 1, and the
    /// height the wettest zone there rises from: a zone's full wetness over
    /// the inner 60 % of a circle's radius, fading out to its edge, and over
    /// the whole of a box.
    fn wetness(&self, at: Vec2) -> (f32, f32) {
        self.wet_zones
            .iter()
            .fold((0.0f32, 0.0f32), |(wet, from), zone| {
                let (here, base) = match *zone {
                    crate::fall::WetZone::Circle {
                        centre,
                        radius,
                        wetness,
                        base,
                    } => {
                        let r = radius.max(0.01);
                        let t = ((at.distance(centre) - 0.6 * r) / (0.4 * r)).clamp(0.0, 1.0);
                        (wetness * (1.0 - t * t * (3.0 - 2.0 * t)), base)
                    }
                    crate::fall::WetZone::Box {
                        min,
                        max,
                        wetness,
                        base,
                    } => {
                        let inside = at.cmpge(min).all() && at.cmple(max).all();
                        (if inside { wetness } else { 0.0 }, base)
                    }
                };
                let here = here.clamp(0.0, 1.0);
                if here > wet {
                    (here, base)
                } else {
                    (wet, from)
                }
            })
    }

    fn mark_contact(
        &self,
        grid: &Grid,
        tri: &Tri,
        surface: &impl Fn(usize) -> f32,
        is_river_cell: &[bool],
        contact: &mut [bool],
    ) {
        let n = grid.n;
        let step = 0.45 * grid.cell;
        for (a, b) in [
            (tri.v[0], tri.v[1]),
            (tri.v[1], tri.v[2]),
            (tri.v[2], tri.v[0]),
        ] {
            let steps = ((b - a).length() / step).ceil().max(1.0) as usize;
            for s in 0..=steps {
                let p = a.lerp(b, s as f32 / steps as f32);
                let g = (Vec2::new(p.x, p.z) - grid.min) / grid.cell;
                if g.x < 0.0 || g.y < 0.0 || g.x >= n as f32 || g.y >= n as f32 {
                    continue;
                }
                let cell = g.y as usize * n + g.x as usize;
                let top = surface(cell);
                let contact_above = if is_river_cell[cell] {
                    0.48
                } else {
                    CONTACT_ABOVE_M
                };
                if !top.is_nan() && p.y > top - CONTACT_BELOW_M && p.y < top + contact_above {
                    contact[cell] = true;
                }
            }
        }
    }

    /// The time a swell crest takes to reach each cell from deep water.
    fn arrival(&self, grid: &Grid, depth: &[f32], swell_dir: Vec2) -> Vec<f32> {
        let n = grid.n;
        let omega = std::f32::consts::TAU / self.swell_period;
        let deep_speed = G / omega;
        let speed = |d: f32| phase_speed(omega, d.max(0.08));
        let mut time = vec![f32::INFINITY; n * n];
        let mut heap = BinaryHeap::new();
        for z in 0..n {
            for x in 0..n {
                let cell = z * n + x;
                if depth[cell] >= self.deep_m {
                    // A straight front in deep water.
                    let p = grid.centre(x, z);
                    let t = p.dot(swell_dir) / deep_speed;
                    time[cell] = t;
                    heap.push(Visit(t, cell));
                }
            }
        }
        if heap.is_empty() {
            // No deep water in the grid: start from its wettest cells.
            let most = depth.iter().copied().fold(f32::MIN, f32::max);
            for (cell, d) in depth.iter().enumerate() {
                if *d >= most * 0.8 && *d > 0.0 {
                    let p = grid.centre(cell % n, cell / n);
                    let t = p.dot(swell_dir) / deep_speed;
                    time[cell] = t;
                    heap.push(Visit(t, cell));
                }
            }
        }
        const STEPS: [(i32, i32); 16] = [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
            (2, 1),
            (2, -1),
            (-2, 1),
            (-2, -1),
            (1, 2),
            (1, -2),
            (-1, 2),
            (-1, -2),
        ];
        let lengths: Vec<f32> = STEPS
            .iter()
            .map(|(dx, dz)| ((dx * dx + dz * dz) as f32).sqrt() * grid.cell)
            .collect();
        // The swash runs up the beach, so the fronts go on over the land at
        // the speed of the thinnest water. They cover the whole grid: a
        // shore strip can lie tens of metres inland of the field's
        // waterline, as Lehon's and Telos's do, and a cell left out would
        // take a time far from its neighbours', whose jump would draw the
        // grid's cells into the swash's edge.
        while let Some(Visit(t, cell)) = heap.pop() {
            if t > time[cell] {
                continue;
            }
            let (x, z) = ((cell % n) as i32, (cell / n) as i32);
            for (k, (dx, dz)) in STEPS.iter().enumerate() {
                let (nx, nz) = (x + dx, z + dz);
                if nx < 0 || nz < 0 || nx >= n as i32 || nz >= n as i32 {
                    continue;
                }
                let next = nz as usize * n + nx as usize;
                let d = 0.5 * (depth[cell] + depth[next]);
                let nt = t + lengths[k] / speed(d);
                if nt < time[next] {
                    time[next] = nt;
                    heap.push(Visit(nt, next));
                }
            }
        }
        // Cells it never reached, cut off from every deep cell, take the
        // latest time.
        let latest = time
            .iter()
            .copied()
            .filter(|t| t.is_finite())
            .fold(0.0f32, f32::max);
        for t in &mut time {
            if !t.is_finite() {
                *t = latest;
            }
        }
        // The search over the grid leaves faceted fronts, whose steps would
        // show as zigzag crests on a coarse grid, so the times are smoothed
        // by three passes of a 3 by 3 mean.
        for _ in 0..3 {
            let before = time.clone();
            for z in 1..n - 1 {
                for x in 1..n - 1 {
                    let mut sum = 0.0f32;
                    for dz in -1i32..=1 {
                        for dx in -1i32..=1 {
                            sum += before[(z as i32 + dz) as usize * n + (x as i32 + dx) as usize];
                        }
                    }
                    time[z * n + x] = sum / 9.0;
                }
            }
        }
        // The f16 the shader reads keeps 11 bits, so the times start near 0:
        // at the earliest a straight deep front would reach the grids'
        // corners. Both grids take that same origin, so the waves keep their
        // phase where the fine grid gives way to the coarse.
        let (lo, hi) = (
            self.corners
                .iter()
                .copied()
                .reduce(Vec2::min)
                .unwrap_or(Vec2::ZERO),
            self.corners
                .iter()
                .copied()
                .reduce(Vec2::max)
                .unwrap_or(Vec2::ZERO),
        );
        let origin = [lo, hi, Vec2::new(lo.x, hi.y), Vec2::new(hi.x, lo.y)]
            .iter()
            .map(|p| p.dot(swell_dir) / deep_speed)
            .fold(f32::MAX, f32::min);
        for t in &mut time {
            *t = (*t - origin).max(0.0);
        }
        time
    }
}

#[derive(PartialEq)]
struct Visit(f32, usize);
impl Eq for Visit {}
impl PartialOrd for Visit {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Visit {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.partial_cmp(&self.0).unwrap_or(Ordering::Equal)
    }
}

/// The phase speed of water waves of angular frequency `omega` at depth
/// `d`: the root of the dispersion relation `omega² = g k tanh(k d)`.
pub(crate) fn phase_speed(omega: f32, d: f32) -> f32 {
    // Newton on k from the deep or the shallow guess, whichever is larger.
    let mut k = (omega * omega / G).max(omega / (G * d).sqrt());
    for _ in 0..8 {
        let t = (k * d).tanh();
        let f = G * k * t - omega * omega;
        let df = G * t + G * k * d * (1.0 - t * t);
        k -= f / df.max(1e-6);
        k = k.max(1e-4);
    }
    omega / k
}

/// Gives each cell of `body` that has none the body of its nearest cell
/// that has one, by a breadth-first fill.
fn fill_nearest(body: &mut [i32], n: usize) {
    let mut queue: std::collections::VecDeque<usize> =
        (0..n * n).filter(|&c| body[c] >= 0).collect();
    if queue.is_empty() {
        return;
    }
    while let Some(cell) = queue.pop_front() {
        let (x, z) = (cell % n, cell / n);
        let mut visit = |next: usize| {
            if body[next] < 0 {
                body[next] = body[cell];
                queue.push_back(next);
            }
        };
        if x > 0 {
            visit(cell - 1);
        }
        if x + 1 < n {
            visit(cell + 1);
        }
        if z > 0 {
            visit(cell - n);
        }
        if z + 1 < n {
            visit(cell + n);
        }
    }
}

/// How far above a river's surface a stone's side still counts as its waterline.
const WATERLINE_M: f32 = 0.48;
/// The longest side of a stone in a river. What is longer is its bank.
const STONE_M: f32 = 9.0;

/// The lowest and the highest corner of the box round `triangles`.
fn around(triangles: &[[Vec3; 3]]) -> (Vec3, Vec3) {
    let start = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    (triangles.iter().flatten()).fold(start, |(lo, hi), p| (lo.min(*p), hi.max(*p)))
}

/// Whether something in the box `thing` can stand at the waterline of the
/// rivers in the box `river`.
fn meets(thing: (Vec3, Vec3), river: (Vec3, Vec3)) -> bool {
    thing.0.cmple(river.1 + Vec3::Y * WATERLINE_M).all() && thing.1.cmpge(river.0).all()
}

/// The cells where a stone comes out of the river whose height over each
/// cell is `surface` (NaN beside it). Triangles of one texture whose cells
/// touch are one thing, and a thing longer than `STONE_M` is a bank.
fn stones_in_river(stones: &[(usize, [Vec3; 3])], surface: &[f32], grid: &Grid) -> Vec<bool> {
    let n = grid.n;
    let mut by_texture: std::collections::BTreeMap<usize, Vec<bool>> = Default::default();
    for (texture, corners) in stones {
        let step = 0.45 * grid.cell;
        let [a, b, c] = *corners;
        let steps = ((b - a).length().max((c - a).length()).max((c - b).length()) / step)
            .ceil()
            .clamp(1.0, 400.0) as usize;
        for i in 0..=steps {
            for j in 0..=steps - i {
                let p =
                    a + (b - a) * (i as f32 / steps as f32) + (c - a) * (j as f32 / steps as f32);
                let g = (Vec2::new(p.x, p.z) - grid.min) / grid.cell;
                if g.x < 0.0 || g.y < 0.0 || g.x >= n as f32 || g.y >= n as f32 {
                    continue;
                }
                let cell = g.y as usize * n + g.x as usize;
                if (0.02..WATERLINE_M).contains(&(p.y - surface[cell])) {
                    by_texture
                        .entry(*texture)
                        .or_insert_with(|| vec![false; n * n])[cell] = true;
                }
            }
        }
    }
    let mut found = vec![false; n * n];
    for mut out in by_texture.into_values() {
        for start in 0..n * n {
            if !std::mem::take(&mut out[start]) {
                continue;
            }
            let mut thing = vec![start];
            let mut at = 0;
            let (mut lo, mut hi) = ((n, n), (0, 0));
            while let Some(&cell) = thing.get(at) {
                at += 1;
                let (x, z) = (cell % n, cell / n);
                lo = (lo.0.min(x), lo.1.min(z));
                hi = (hi.0.max(x), hi.1.max(z));
                for z in z.saturating_sub(1)..=(z + 1).min(n - 1) {
                    for x in x.saturating_sub(1)..=(x + 1).min(n - 1) {
                        if std::mem::take(&mut out[z * n + x]) {
                            thing.push(z * n + x);
                        }
                    }
                }
            }
            let long = (hi.0 - lo.0).max(hi.1 - lo.1) as f32 * grid.cell;
            if long <= STONE_M {
                for cell in thing {
                    found[cell] = true;
                }
            }
        }
    }
    found
}

/// How far from a river's water something can stand and still meet it.
const RIVER_MEETS_M: f32 = 4.0;

/// The distance in metres from each cell to a river's water: to the cells
/// that `known` holds, and to those that the triangles of `rivers` cover.
fn away_from_river(mut known: Vec<bool>, rivers: &[[Vec3; 3]], grid: &Grid) -> Vec<f32> {
    let n = grid.n;
    for corners in rivers {
        let Some((x0, z0, x1, z1)) = grid.cover(corners) else {
            continue;
        };
        for z in z0..=z1 {
            for x in x0..=x1 {
                known[z * n + x] |= inside(corners, grid.centre(x, z)).is_some();
            }
        }
    }
    distance(&known, n, grid.cell)
}

/// The distance in metres from each cell to the nearest set cell of `mask`.
fn distance(mask: &[bool], n: usize, cell: f32) -> Vec<f32> {
    kjk_game::water_sdf::euclidean_distance_transform(mask, n, n, cell, cell)
}

/// The direction of travel of the fronts (`time` grows along it) and how
/// many seconds they take per metre, smoothed over three cells.
fn gradient(time: &[f32], n: usize, cell: f32, fallback: Vec2) -> (Vec<Vec2>, Vec<f32>) {
    let mut dir = vec![fallback; n * n];
    let mut slow = vec![0.0f32; n * n];
    let at = |x: usize, z: usize| time[z * n + x];
    for z in 0..n {
        for x in 0..n {
            let (x0, x1) = (x.saturating_sub(2), (x + 2).min(n - 1));
            let (z0, z1) = (z.saturating_sub(2), (z + 2).min(n - 1));
            let g = Vec2::new(
                (at(x1, z) - at(x0, z)) / ((x1 - x0).max(1) as f32 * cell),
                (at(x, z1) - at(x, z0)) / ((z1 - z0).max(1) as f32 * cell),
            );
            let len = g.length();
            if len > 1e-5 {
                dir[z * n + x] = g / len;
            }
            slow[z * n + x] = len;
        }
    }
    (dir, slow)
}

/// The direction in which the sea floor rises, averaged over the water that
/// is shallower than `deep_m`: the way a swell runs toward the shore.
fn shoreward(depth: &[f32], n: usize, deep_m: f32) -> Vec2 {
    let mut sum = Vec2::ZERO;
    for z in 1..n - 1 {
        for x in 1..n - 1 {
            let c = z * n + x;
            if depth[c] <= 0.0 || depth[c] >= deep_m {
                continue;
            }
            let g = Vec2::new(depth[c + 1] - depth[c - 1], depth[c + n] - depth[c - n]);
            if let Some(g) = g.try_normalize() {
                sum -= g;
            }
        }
    }
    sum.try_normalize().unwrap_or(Vec2::Y)
}

/// Propagates local sloping river surface elevations outward by up to
/// `max_steps` cells into adjacent bank, boulder, island, and bridge-pier
/// cells whose nearest body is a river, so depth, obstacle contacts, and
/// wet bands follow the river's true elevation along its slope.
fn fill_nearest_river_surface(
    river_surface: &mut [f32],
    body: &[i32],
    bodies: &[Body],
    n: usize,
    max_steps: u16,
) {
    let mut dist = vec![u16::MAX; n * n];
    let mut queue = std::collections::VecDeque::new();
    for (cell, y) in river_surface.iter().enumerate() {
        if y.is_finite() {
            dist[cell] = 0;
            queue.push_back(cell);
        }
    }
    while let Some(cell) = queue.pop_front() {
        let d = dist[cell];
        if d >= max_steps {
            continue;
        }
        let y = river_surface[cell];
        let (x, z) = (cell % n, cell / n);
        let mut visit = |next: usize| {
            if dist[next] != u16::MAX {
                return;
            }
            let b = body[next];
            if b >= 0 && bodies[b as usize].role == Role::River {
                river_surface[next] = y;
                dist[next] = d + 1;
                queue.push_back(next);
            }
        };
        if x > 0 {
            visit(cell - 1);
        }
        if x + 1 < n {
            visit(cell + 1);
        }
        if z > 0 {
            visit(cell - n);
        }
        if z + 1 < n {
            visit(cell + n);
        }
    }
}

fn smooth_river_field(mask: &[bool], flow: &mut [Vec2], n: usize, passes: usize, keep_speed: bool) {
    let mut prev = vec![Vec2::ZERO; n * n];
    for _ in 0..passes {
        prev.copy_from_slice(flow);
        for z in 1..n - 1 {
            for x in 1..n - 1 {
                let c = z * n + x;
                if !mask[c] {
                    continue;
                }
                let mut sum = prev[c] * 2.0;
                let mut w = 2.0f32;
                for nb in [
                    c - 1,
                    c + 1,
                    c - n,
                    c + n,
                    c - n - 1,
                    c - n + 1,
                    c + n - 1,
                    c + n + 1,
                ] {
                    if mask[nb] && prev[nb].length_squared() > 1e-6 {
                        sum += prev[nb];
                        w += 1.0;
                    }
                }
                let avg = sum / w;
                if keep_speed && prev[c].length_squared() > 1e-6 {
                    let s = prev[c].length();
                    flow[c] = avg.try_normalize().map_or(prev[c], |d| d * s);
                } else {
                    flow[c] = avg;
                }
            }
        }
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Refines the rasterized per-triangle UV-scroll velocity field on `Role::River`
/// cells into a smooth hydrodynamic current: fills non-scrolling streams from
/// terrain slope or bank tangents, smooths across curves, bends streamlines
/// tangentially around banks, islands, boulders, and bridge piers, speeds up
/// through narrows and steep chutes while calming in wide deep pools, and
/// floods three cells into dry borders so bilinear filtering stays clean at
/// the waterline.
fn bake_river_flow(
    grid: &Grid,
    is_river: &[bool],
    river_surface: &[f32],
    depth: &[f32],
    edge: &[f32],
    to_contact: &[f32],
    flow: &mut [Vec2],
) {
    let n = grid.n;
    let inv2c = 0.5 / grid.cell.max(1e-4);

    // 1. Fill any non-scrolling river cells from local slope or bank tangent.
    //    downhill surface slope, or along the bank tangent when flat.
    let fallback_axis = Vec2::new(0.68, 0.73).normalize();
    for z in 1..n - 1 {
        for x in 1..n - 1 {
            let c = z * n + x;
            if !is_river[c] || flow[c].length_squared() > 1e-6 {
                continue;
            }
            let (yl, yr, yd, yu) = (
                river_surface[c - 1],
                river_surface[c + 1],
                river_surface[c - n],
                river_surface[c + n],
            );
            let mut v = Vec2::ZERO;
            if yl.is_finite() && yr.is_finite() && yd.is_finite() && yu.is_finite() {
                let g = Vec2::new(yr - yl, yu - yd) * inv2c;
                if g.length() > 0.012 {
                    v = -g.normalize() * 0.55;
                }
            }
            if v.length_squared() < 1e-6 {
                let ge = Vec2::new(edge[c + 1] - edge[c - 1], edge[c + n] - edge[c - n]);
                if let Some(en) = ge.try_normalize() {
                    let mut tan = Vec2::new(-en.y, en.x);
                    if tan.dot(fallback_axis) < 0.0 {
                        tan = -tan;
                    }
                    v = tan * 0.38;
                } else {
                    v = fallback_axis * 0.35;
                }
            }
            flow[c] = v;
        }
    }

    // 2. Smooth across mesh triangle boundaries before deflecting.
    smooth_river_field(is_river, flow, n, 5, true);

    // 3. Estimate local channel half-width (max bank distance within ~3.5 m)
    //    so narrow rocky channels speed up and wide pools calm down.
    let reach = ((3.5 / grid.cell).round() as usize).clamp(2, 16);
    let mut local_width = vec![0.0f32; n * n];
    for z in 0..n {
        for x in 0..n {
            let c = z * n + x;
            if !is_river[c] {
                continue;
            }
            let mut m = edge[c].max(0.0);
            for step in [reach / 2, reach] {
                let s = step.max(1);
                if x >= s {
                    m = m.max(edge[c - s]);
                }
                if x + s < n {
                    m = m.max(edge[c + s]);
                }
                if z >= s {
                    m = m.max(edge[c - s * n]);
                }
                if z + s < n {
                    m = m.max(edge[c + s * n]);
                }
            }
            local_width[c] = m;
        }
    }

    // 4. Hydrodynamic deflection around banks, islands, boulders, and bridge
    //    piers, plus narrows/rapids speed modulation and viscous bank drag.
    let before = flow.to_vec();
    for z in 1..n - 1 {
        for x in 1..n - 1 {
            let c = z * n + x;
            if !is_river[c] || before[c].length_squared() < 1e-6 {
                continue;
            }
            let base_speed = before[c].length();
            let mut dir = before[c] / base_speed;

            let d_edge = edge[c].max(0.0);
            let d_contact = to_contact[c].max(0.0);

            let ge = Vec2::new(edge[c + 1] - edge[c - 1], edge[c + n] - edge[c - n]);
            let gc = Vec2::new(
                to_contact[c + 1] - to_contact[c - 1],
                to_contact[c + n] - to_contact[c - n],
            );

            // Deflect around rocks, piers, and walls (contact distance).
            if d_contact < 2.8
                && let Some(nc) = gc.try_normalize()
            {
                let wc = smoothstep(2.8, 0.2, d_contact);
                let into = -dir.dot(nc);
                if into > 0.0 {
                    let mut tan = dir + nc * into;
                    if tan.length_squared() < 0.04 {
                        // Head-on stagnation: split left or right toward open water.
                        let perp = Vec2::new(-nc.y, nc.x);
                        let side = if perp.dot(ge) >= 0.0 { 1.0 } else { -1.0 };
                        tan = perp * side;
                    }
                    if let Some(tn) = tan.try_normalize() {
                        dir = dir.lerp(tn, (wc * 0.88).clamp(0.0, 0.92)).normalize_or(dir);
                    }
                } else if into < -0.15 {
                    // Lee-side convergence: streamlines curve smoothly back together behind an obstacle.
                    let pull = (-nc * (-into) * 0.24 * wc).clamp_length_max(0.35);
                    dir = (dir + pull).normalize_or(dir);
                }
            }

            // Deflect along banks and around mid-stream islands.
            if d_edge < 2.2
                && let Some(ne) = ge.try_normalize()
            {
                let we = smoothstep(2.2, 0.2, d_edge);
                let into = -dir.dot(ne);
                if into > 0.0 {
                    let tan = dir + ne * into;
                    if let Some(tn) = tan.try_normalize() {
                        dir = dir.lerp(tn, (we * 0.82).clamp(0.0, 0.88)).normalize_or(dir);
                    }
                }
            }

            // Speed modulation: narrow/shallow/sloped chutes accelerate, wide
            // deep pools calm, and water dragging along banks slows gently.
            let narrow = 1.0 - smoothstep(1.2, 4.2, local_width[c]);
            let shallow = 1.0 - smoothstep(0.25, 1.35, depth[c].max(0.0));
            let mut slope_boost = 0.0f32;
            let (yl, yr, yd, yu) = (
                river_surface[c - 1],
                river_surface[c + 1],
                river_surface[c - n],
                river_surface[c + n],
            );
            if yl.is_finite() && yr.is_finite() && yd.is_finite() && yu.is_finite() {
                let sg = Vec2::new(yr - yl, yu - yd).length() * inv2c;
                slope_boost = smoothstep(0.03, 0.22, sg) * 0.30;
            }
            let wide_pool =
                smoothstep(4.5, 7.5, local_width[c]) * smoothstep(1.1, 2.2, depth[c].max(0.0));
            let bank_drag = 0.62 + 0.38 * smoothstep(0.0, 1.15, d_edge);
            let rock_drag = 0.72 + 0.28 * smoothstep(0.0, 0.65, d_contact);
            let speed_mul = (1.0 + narrow * 0.24 + shallow * 0.12 + slope_boost - wide_pool * 0.18)
                * bank_drag
                * rock_drag;

            flow[c] = (dir * (base_speed * speed_mul.clamp(0.45, 1.45))).clamp_length_max(12.0);
        }
    }

    // 5. Final smooth inside the river so streamlines turn organically.
    smooth_river_field(is_river, flow, n, 3, false);

    // 6. Flood 3 cells outward onto dry bank and obstacle borders so bilinear
    //    filtering right at the waterline never blends toward zero velocity.
    let mut filled = is_river.to_vec();
    for _ in 0..3 {
        let prev_f = flow.to_vec();
        let prev_m = filled.clone();
        for z in 1..n - 1 {
            for x in 1..n - 1 {
                let c = z * n + x;
                if prev_m[c] {
                    continue;
                }
                let mut sum = Vec2::ZERO;
                let mut cnt = 0.0f32;
                for nb in [c - 1, c + 1, c - n, c + n] {
                    if prev_m[nb] && prev_f[nb].length_squared() > 1e-6 {
                        sum += prev_f[nb];
                        cnt += 1.0;
                    }
                }
                if cnt > 0.0 {
                    flow[c] = sum / cnt;
                    filled[c] = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A river that a mod draws longer than KOTOR's own, which `known` holds.
    #[test]
    fn a_pit_is_away_from_the_river_and_its_longer_part_is_not() {
        let grid = Grid {
            min: Vec2::ZERO,
            cell: 1.0,
            n: 20,
        };
        let known = (0..400).map(|cell| cell % 20 < 4 && cell < 200).collect();
        let corner = |x: f32, z: f32| Vec3::new(x, 0.0, z);
        let longer = [
            [corner(0.0, 0.0), corner(4.0, 0.0), corner(4.0, 20.0)],
            [corner(0.0, 0.0), corner(4.0, 20.0), corner(0.0, 20.0)],
        ];
        let away = away_from_river(known, &longer, &grid);
        for (cell, away) in away.iter().enumerate() {
            let column = cell % 20;
            assert_eq!(*away <= 0.0, column < 4, "cell {cell}");
            assert_eq!(*away > RIVER_MEETS_M, column > 7, "cell {cell}");
        }
    }

    /// A stone counts, a bank as long as the river does not, and neither
    /// does a stone that stays under the water.
    #[test]
    fn a_stone_comes_out_of_the_river_and_the_bank_is_no_stone() {
        let grid = Grid {
            min: Vec2::ZERO,
            cell: 0.5,
            n: 60,
        };
        let surface = vec![1.0; 60 * 60];
        let slab = |x: f32, z: f32, wide: f32, long: f32, y: f32| {
            let corner = |a: f32, b: f32| Vec3::new(x + a * wide, y, z + b * long);
            [
                [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0)],
                [corner(0.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)],
            ]
        };
        let mut stones = Vec::new();
        for (texture, slab) in [
            (0, slab(10.0, 10.0, 1.0, 1.0, 1.2)),
            (0, slab(10.0, 20.0, 1.0, 1.0, 0.8)),
            (1, slab(0.0, 0.0, 2.0, 30.0, 1.2)),
        ] {
            stones.extend(slab.map(|corners| (texture, corners)));
        }
        let found = stones_in_river(&stones, &surface, &grid);
        let at = |x: f32, z: f32| found[(z * 2.0) as usize * 60 + (x * 2.0) as usize];
        assert!(at(10.4, 10.4), "the stone");
        assert!(!at(10.4, 20.4), "the stone under the water");
        assert!(!at(1.0, 15.0), "the bank");
        assert!(!at(20.0, 20.0), "open water");
    }
}
