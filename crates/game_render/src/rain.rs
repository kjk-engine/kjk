//! Rain exposure: how much of the sky's rain reaches a point, from 0 (under
//! a roof or a parked ship) to 1 (open sky). Falling rain, splashes, wet
//! surfaces and puddles all ask it, so they agree on where it rains.
//!
//! The CPU side is `RainExposure::at`; the shader side is `rain_exposure` in
//! `odyssey.wesl`. Both read the area's rain occlusion map (`RainMap`): a
//! top-down picture of the highest solid surface above each point of the
//! area, made once as the area loads. Only an area whose look file has
//! rain (`look_file::AreaLook::rain`) has a map. Everywhere else the map is
//! empty and nothing is wet.
//!
//! The map is drawn on the CPU from the rooms', doors' and placeables'
//! meshes, not from the walkmesh (which has no roofs, awnings or hulls) and
//! not by a GPU render from above: the loader thread already holds every
//! mesh, the CPU side needs the same heights with no read-back, and an area
//! of 100 000 triangles draws in a few milliseconds.

use std::sync::Arc;

use asset_odyssey::texture::Blending;
use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::{Extent3d, ShaderType, TextureDimension, TextureFormat};
use bevy::render::storage::ShaderBuffer;

use kjk_game::viewer::LoadedScene;

pub const RAIN_MAP: Handle<Image> = uuid_handle!("3c1e9a57-0b2d-4f68-a4c1-5d7e8f90a1b2");
/// The puddles' field over the rain map's cells (`PuddleField`), which the
/// wet surfaces read instead of working out its noise for every pixel.
pub const PUDDLE_MAP: Handle<Image> = uuid_handle!("9b4e2c71-5a3d-4e8f-b6c0-2d7f1a9e4c53");
pub const RAIN_MAP_PARAMS: Handle<ShaderBuffer> =
    uuid_handle!("4d2f0b68-1c3e-4079-b5d2-6e8f9a01b2c3");

/// The size of a map cell. A quarter metre places the edge of an awning or
/// a hull to a hand's width, finer than the soft edge (`SOFT_EDGE_M`) blurs.
const CELL_M: f32 = 0.25;
/// The most cells a side may have; a bigger area gets bigger cells.
/// 1024 × 1024 heights are 4 MB on the card.
const MAX_CELLS: usize = 1024;
/// How far the map reaches past the walkable rooms.
const MARGIN_M: f32 = 6.0;
/// Geometry this far above the highest walkable floor is sky or skyline,
/// never a roof (Nar Shaddaa's sky dome sits a kilometre up).
const SKY_ABOVE_FLOOR_M: f32 = 60.0;
/// A surface must stand this far above a point to keep rain off it, so a
/// floor's own bumps, kerbs and plates never cover it.
const COVER_BIAS_M: f32 = 0.35;
/// The half-width of the soft edge between wet and dry.
const SOFT_EDGE_M: f32 = 0.4;
/// The height of a cell nothing covers.
const OPEN_SKY: f32 = -1.0e6;

/// The area's rain occlusion map: the highest solid surface above each
/// cell, in Bevy space.
pub struct RainMap {
    /// The cells' corner with the least X and Z.
    pub min: Vec2,
    pub cell: f32,
    pub width: usize,
    pub depth: usize,
    /// Row by row along Z, `OPEN_SKY` where nothing stands.
    pub heights: Vec<f32>,
    /// The exposure over the look file's rain zones, for the falling rain
    /// (`rain_fall`), when the look file names zones.
    pub cover: Option<RainCover>,
    /// The puddles' field at each cell, when the look file has puddles.
    pub puddles: Option<PuddleField>,
}

/// The puddles' shapes at the middle of each of the rain map's cells, as
/// `odyssey_weather.wesl`'s `puddle_field` works them out: in the first byte of a
/// cell the pools' field, in the second the noise that breaks their edges,
/// from -`RIM_RANGE` (0) to `RIM_RANGE` (255). The field does not change
/// with time or the weather, so it is made once, on the loader thread.
#[derive(Debug)]
pub struct PuddleField(Vec<u8>);

/// How far the noise on the puddles' edges moves the field either way.
const RIM_RANGE: f32 = 0.055;

/// The integer hash of the wet surfaces (`odyssey_weather.wesl`'s `wet_u32_hash`).
fn wet_u32_hash(v: u32) -> u32 {
    let mut x = v;
    x = (x ^ (x >> 15)).wrapping_mul(2_246_822_519);
    x = (x ^ (x >> 13)).wrapping_mul(3_266_489_917);
    x ^ (x >> 16)
}

/// A lattice corner's gradient (`odyssey_weather.wesl`'s `wet_hash22`).
fn wet_hash22(i: IVec2) -> Vec2 {
    let iu = (i + IVec2::splat(65_536)).as_uvec2();
    let h = wet_u32_hash(
        iu.x.wrapping_mul(1973)
            .wrapping_add(iu.y.wrapping_mul(9277)),
    );
    Vec2::new((h & 65_535) as f32, (h >> 16) as f32) * (2.0 / 65_535.0) - Vec2::ONE
}

/// The puddles' gradient noise (`odyssey_weather.wesl`'s `puddle_gnoise2`).
fn puddle_noise(p: Vec2) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let corner = |dx: f32, dz: f32| {
        let o = Vec2::new(dx, dz);
        wet_hash22((i + o).as_ivec2()).dot(f - o)
    };
    let (a, b) = (corner(0.0, 0.0), corner(1.0, 0.0));
    let (c, d) = (corner(0.0, 1.0), corner(1.0, 1.0));
    let mix = |x: f32, y: f32, t: f32| x * (1.0 - t) + y * t;
    0.5 + 0.5 * mix(mix(a, b, u.x), mix(c, d, u.x), u.y)
}

/// Turns `p` by the puddles' octave rotation (`odyssey.wesl`'s `rot`).
fn puddle_turn(p: Vec2) -> Vec2 {
    Vec2::new(0.80 * p.x + 0.60 * p.y, -0.60 * p.x + 0.80 * p.y)
}

/// Four octaves of the puddles' noise (`odyssey_weather.wesl`'s `puddle_fbm`).
fn puddle_fbm(p_in: Vec2) -> f32 {
    let mut p = p_in;
    let mut sum = puddle_noise(p) * 0.52;
    p = puddle_turn(p) * 2.07 + Vec2::new(11.3, 5.7);
    sum += puddle_noise(p) * 0.28;
    p = puddle_turn(p) * 2.13 + Vec2::new(4.1, 17.9);
    sum += puddle_noise(p) * 0.14;
    p = puddle_turn(p) * 2.05 + Vec2::new(19.2, 2.4);
    sum + puddle_noise(p) * 0.06
}

/// The pools' field and the noise on their edges at `xz`, Bevy's x and z
/// (`odyssey_weather.wesl`'s `puddle_field`).
fn puddle_field(xz: Vec2) -> (f32, f32) {
    let q = Vec2::new(
        0.7986 * xz.x + 0.6018 * xz.y,
        -0.6018 * xz.x + 0.7986 * xz.y,
    ) * 0.30;
    let warp = Vec2::new(
        puddle_fbm(q * 0.95 + Vec2::new(5.2, 1.3)) - 0.5,
        puddle_fbm(q * 0.95 + Vec2::new(1.7, 9.2)) - 0.5,
    ) * 1.45;
    let pool = puddle_fbm(q + warp);
    let rim = (puddle_noise(q * 2.9 + warp * 1.6 + Vec2::new(8.4, 3.1)) - 0.5) * 0.11;
    (pool, rim)
}

impl PuddleField {
    /// The field at the middle of each cell of `map`, worked out a row at a
    /// time on Bevy's compute threads.
    fn of(map: &RainMap) -> PuddleField {
        let mut bytes = vec![0u8; map.width * map.depth * 2];
        let pool = bevy::tasks::ComputeTaskPool::get_or_init(bevy::tasks::TaskPool::default);
        pool.scope(|scope| {
            for (z, row) in bytes.chunks_mut(map.width * 2).enumerate() {
                scope.spawn(async move {
                    let at_z = map.min.y + (z as f32 + 0.5) * map.cell;
                    for (x, texel) in row.chunks_mut(2).enumerate() {
                        let at_x = map.min.x + (x as f32 + 0.5) * map.cell;
                        let (field, rim) = puddle_field(Vec2::new(at_x, at_z));
                        let rim = rim / (2.0 * RIM_RANGE) + 0.5;
                        texel[0] = (field.clamp(0.0, 1.0) * 255.0).round() as u8;
                        texel[1] = (rim.clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                });
            }
        });
        PuddleField(bytes)
    }
}

/// The rain's exposure over the box that holds every rain zone, on a grid
/// of at most `COVER_CELLS` cells of about 0.75 m, which the falling rain
/// reads as a 3D texture (`rain_fall`). Made on the loader thread with the
/// rain map.
#[derive(Debug)]
pub struct RainCover {
    /// The box's lowest corner and its size, Bevy space, metres.
    pub min: Vec3,
    pub size: Vec3,
    /// The cells along Bevy x, y and z.
    pub cells: UVec3,
    /// Each cell's exposure, from 0 to 255, x first, then y, then z.
    pub data: Vec<u8>,
}

/// The most cells the cover grid has along each axis (Bevy x, y, z).
const COVER_CELLS: UVec3 = UVec3::new(160, 48, 160);

impl RainMap {
    /// The exposure over the box that holds every one of `zones` (Bevy
    /// space), or none without zones.
    fn cover(&self, zones: &[(Vec3, Vec3)]) -> Option<RainCover> {
        let min = zones.iter().map(|zone| zone.0).reduce(Vec3::min)?;
        let max = zones.iter().map(|zone| zone.1).reduce(Vec3::max)?;
        if min.cmpgt(max).any() {
            return None;
        }
        let size = (max - min).max(Vec3::splat(1.0));
        let cells = (size / 0.75)
            .ceil()
            .as_uvec3()
            .clamp(UVec3::ONE, COVER_CELLS);
        let cell = size / cells.as_vec3();
        let mut data = Vec::with_capacity((cells.x * cells.y * cells.z) as usize);
        for z in 0..cells.z {
            for y in 0..cells.y {
                for x in 0..cells.x {
                    let at = min + (UVec3::new(x, y, z).as_vec3() + 0.5) * cell;
                    data.push((self.exposure(at).clamp(0.0, 1.0) * 255.0).round() as u8);
                }
            }
        }
        Some(RainCover {
            min,
            size,
            cells,
            data,
        })
    }
}

/// The shader's view of `RainMap` (`odyssey.wesl`'s `RainMapParams`).
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct RainMapParams {
    /// `(min_x, min_z, 1 / cell, cell)`.
    pub bounds: Vec4,
    /// `(width, depth, active, 1 with the puddles' field in PUDDLE_MAP)`.
    pub info: Vec4,
    /// `(cover_bias, soft_edge, 0, 0)`.
    pub extra: Vec4,
    /// The weather now against what the surfaces were made with
    /// (`weather_air::AirNow::surfaces`): how wet, how full the puddles, the
    /// rain amount now, and 1 while the weather sets them.
    pub weather: Vec4,
    /// The fog's near and far distances and the height fog against then.
    pub fog: Vec4,
    /// What the fog colour now adds to the one the surfaces were made with.
    pub fog_shift: Vec4,
}

impl RainMapParams {
    /// No map, and no weather setting the surfaces.
    pub fn unweathered() -> Self {
        Self {
            fog: Vec4::new(1.0, 1.0, 1.0, 0.0),
            weather: Vec4::new(1.0, 1.0, 0.0, 0.0),
            ..Self::default()
        }
    }
}

impl RainMap {
    fn height(&self, x: i64, z: i64) -> f32 {
        if x < 0 || z < 0 || x >= self.width as i64 || z >= self.depth as i64 {
            return OPEN_SKY;
        }
        self.heights[z as usize * self.width + x as usize]
    }

    /// The share of four cells around `cell` that leave a point at `y` open,
    /// weighted as a bilinear sample weighs them.
    fn open_bilinear(&self, cell: Vec2, y: f32) -> f32 {
        let g = cell - 0.5;
        let i = g.floor();
        let f = g - i;
        let (x, z) = (i.x as i64, i.y as i64);
        let open = |dx: i64, dz: i64| f32::from(self.height(x + dx, z + dz) <= y);
        let top = open(0, 0) * (1.0 - f.x) + open(1, 0) * f.x;
        let bottom = open(0, 1) * (1.0 - f.x) + open(1, 1) * f.x;
        top * (1.0 - f.y) + bottom * f.y
    }

    /// As `rain_exposure` in `odyssey_weather.wesl` answers it.
    pub fn exposure(&self, world: Vec3) -> f32 {
        let cell = (Vec2::new(world.x, world.z) - self.min) / self.cell;
        let y = world.y + COVER_BIAS_M;
        let r = SOFT_EDGE_M / self.cell;
        let mut open = 0.0;
        for dz in -1..=1 {
            for dx in -1..=1 {
                open += self.open_bilinear(cell + Vec2::new(dx as f32, dz as f32) * r, y);
            }
        }
        let e = open / 9.0;
        e * e * (3.0 - 2.0 * e)
    }

    fn params(&self) -> RainMapParams {
        RainMapParams {
            bounds: Vec4::new(self.min.x, self.min.y, 1.0 / self.cell, self.cell),
            info: Vec4::new(
                self.width as f32,
                self.depth as f32,
                1.0,
                f32::from(u8::from(self.puddles.is_some())),
            ),
            extra: Vec4::new(COVER_BIAS_M, SOFT_EDGE_M, 0.0, 0.0),
            ..RainMapParams::unweathered()
        }
    }

    fn image(&self) -> Image {
        let mut image = Image::new_uninit(
            Extent3d {
                width: self.width as u32,
                height: self.depth as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            TextureFormat::R32Float,
            RenderAssetUsages::default(),
        );
        image.data = Some(self.heights.iter().flat_map(|h| h.to_le_bytes()).collect());
        image.sampler = ImageSampler::nearest();
        image
    }

    /// The puddles' field as a picture the size of the map, filtered
    /// between cells; the empty picture without puddles.
    fn puddle_image(&self) -> Image {
        let Some(puddles) = &self.puddles else {
            return empty_puddle_image();
        };
        let mut image = Image::new_uninit(
            Extent3d {
                width: self.width as u32,
                height: self.depth as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            TextureFormat::Rg8Unorm,
            RenderAssetUsages::default(),
        );
        image.data = Some(puddles.0.clone());
        image.sampler = ImageSampler::linear();
        image
    }
}

/// The rain map's params as last uploaded to `RAIN_MAP_PARAMS`, so the
/// weather (`weather_air.rs`) can change its own fields and keep the map's.
#[derive(Resource, Default, Clone, Copy)]
pub struct MapParams(pub RainMapParams);

/// What the CPU asks before it places rain, a splash or a drip.
#[derive(Resource, Default)]
pub struct RainExposure {
    map: Option<Arc<RainMap>>,
    origin_bevy: Vec3,
}

impl RainExposure {
    /// The exposure under `map`, open sky everywhere without one.
    pub fn of(map: Option<Arc<RainMap>>) -> RainExposure {
        RainExposure {
            map,
            origin_bevy: Vec3::ZERO,
        }
    }

    /// Updates the current `RenderOrigin` (Bevy Y-up metres) so CPU queries at
    /// shifted Bevy positions map back into the unshifted `RainMap`.
    pub fn set_origin(&mut self, origin_bevy: Vec3) {
        self.origin_bevy = origin_bevy;
    }

    /// The share of the rain that reaches `world`, a point in Bevy space.
    pub fn at(&self, world: Vec3) -> f32 {
        self.map
            .as_ref()
            .map_or(1.0, |map| map.exposure(world + self.origin_bevy))
    }

    /// The exposure over the rain zones, made with the map.
    pub fn cover(&self) -> Option<&RainCover> {
        self.map.as_ref()?.cover.as_ref()
    }
}

/// How much rain falls in the loaded area (`look_file::rain_amount`):
/// 1 in heavy rain, 2.5 in a downpour, 0 where it does not rain.
#[derive(Resource, ExtractResource, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct RainIntensity(pub f32);

/// Whether the loaded area has a rain map, so rain can fall in it at some
/// point. The reflections (`ssr.rs`) bend the puddles' mirror only then.
#[derive(Resource, ExtractResource, Clone, Copy, Default, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct RainArea(pub bool);

/// The animation clock in seconds (`scene::animation_seconds`), in an area
/// with a rain map only. The reflections' rain rings (`ssr.rs`) move with
/// it, so `anim` holds them still with the rest of the rain.
#[derive(Resource, ExtractResource, Clone, Copy, Default, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct RainClock(pub Option<f32>);

fn tick_clock(
    area: Res<RainArea>,
    time: Res<Time>,
    held: Res<console::AnimationTime>,
    mut clock: ResMut<RainClock>,
) {
    let now = area
        .0
        .then(|| kjk_game::scene::animation_seconds(&time, &held));
    clock.set_if_neq(RainClock(now));
}

/// A placeholder `PUDDLE_MAP`: one cell. The surfaces then work the field
/// out themselves (`RainMapParams::info`'s w is 0).
pub fn empty_puddle_image() -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rg8Unorm,
        RenderAssetUsages::default(),
    );
    image.data = Some(vec![0, 128]);
    image.sampler = ImageSampler::linear();
    image
}

/// A placeholder `RAIN_MAP`: one open cell.
pub fn empty_image() -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::R32Float,
        RenderAssetUsages::default(),
    );
    image.data = Some(OPEN_SKY.to_le_bytes().to_vec());
    image.sampler = ImageSampler::nearest();
    image
}

/// The rain map's builder, run while an area loads (`area_builds`).
pub const AREA_BUILDER: kjk_game::area_builds::AreaBuilder = kjk_game::area_builds::AreaBuilder {
    name: "rain map",
    after: &[],
    build: |scene, _| Some(build(scene)?),
};

/// Draws the area's rain occlusion map from its rooms', doors' and
/// placeables' solid meshes. `None` for a scene with no walkable room.
pub fn build(scene: &LoadedScene) -> Option<Arc<RainMap>> {
    if !wanted(scene) {
        return None;
    }
    let started = std::time::Instant::now();
    let to_bevy = kjk_game::scene::game_to_bevy();
    let walkable: Vec<usize> = scene
        .rooms
        .iter()
        .filter(|room| !kjk_game::fight_rooms::seen_only(room))
        .filter_map(|room| room.model)
        .collect();
    let mut solid = vec![false; scene.models.len()];
    for idx in scene.rooms.iter().filter_map(|room| room.model) {
        solid[idx] = true;
    }
    for &idx in scene.instance_models.values() {
        if let Some(s) = solid.get_mut(idx) {
            *s = true;
        }
    }

    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for &idx in &walkable {
        let placed = &scene.models[idx];
        let frame = kjk_game::scene::placement(placed);
        for mesh in &placed.ir.meshes {
            let node = frame * kjk_game::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            for p in &mesh.positions {
                let v = to_bevy * node.transform_point3(Vec3::from_array(*p));
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    if lo.x > hi.x {
        return None;
    }
    let sky_y = hi.y + SKY_ABOVE_FLOOR_M;
    let min = Vec2::new(lo.x, lo.z) - MARGIN_M;
    let span = Vec2::new(hi.x, hi.z) + MARGIN_M - min;
    let cell = CELL_M.max(span.max_element() / MAX_CELLS as f32);
    let width = ((span.x / cell).ceil() as usize).clamp(1, MAX_CELLS);
    let depth = ((span.y / cell).ceil() as usize).clamp(1, MAX_CELLS);
    let mut heights = vec![OPEN_SKY; width * depth];
    let mut raise = |x: f32, z: f32, y: f32| {
        let gx = ((x - min.x) / cell).floor();
        let gz = ((z - min.y) / cell).floor();
        if gx >= 0.0 && gz >= 0.0 && (gx as usize) < width && (gz as usize) < depth {
            let h = &mut heights[gz as usize * width + gx as usize];
            *h = h.max(y);
        }
    };

    let mut triangles = 0usize;
    for (idx, placed) in scene.models.iter().enumerate() {
        if !solid[idx] {
            continue;
        }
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
            // Glass, light beams, decals and grates let the rain through.
            if facts.is_some_and(|f| f.decal || f.blending != Blending::Default) {
                continue;
            }
            let node = frame * kjk_game::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            let corners: Vec<Vec3> = mesh
                .positions
                .iter()
                .map(|p| to_bevy * node.transform_point3(Vec3::from_array(*p)))
                .collect();
            for tri in mesh.indices.as_chunks::<3>().0 {
                let (Some(&a), Some(&b), Some(&c)) = (
                    corners.get(tri[0] as usize),
                    corners.get(tri[1] as usize),
                    corners.get(tri[2] as usize),
                ) else {
                    continue;
                };
                if a.y.min(b.y).min(c.y) > sky_y {
                    continue;
                }
                let (t_lo, t_hi) = (a.min(b).min(c), a.max(b).max(c));
                if t_hi.x < min.x
                    || t_hi.z < min.y
                    || t_lo.x > min.x + span.x
                    || t_lo.z > min.y + span.y
                {
                    continue;
                }
                triangles += 1;
                // Every cell whose centre the triangle covers.
                let d = (b.z - c.z) * (a.x - c.x) + (c.x - b.x) * (a.z - c.z);
                if d.abs() > 1e-8 {
                    let gx0 = ((t_lo.x - min.x) / cell).floor().max(0.0) as usize;
                    let gz0 = ((t_lo.z - min.y) / cell).floor().max(0.0) as usize;
                    let gx1 = (((t_hi.x - min.x) / cell).floor().max(0.0) as usize).min(width - 1);
                    let gz1 = (((t_hi.z - min.y) / cell).floor().max(0.0) as usize).min(depth - 1);
                    for gz in gz0..=gz1 {
                        let z = min.y + (gz as f32 + 0.5) * cell;
                        for gx in gx0..=gx1 {
                            let x = min.x + (gx as f32 + 0.5) * cell;
                            let w0 = ((b.z - c.z) * (x - c.x) + (c.x - b.x) * (z - c.z)) / d;
                            let w1 = ((c.z - a.z) * (x - c.x) + (a.x - c.x) * (z - c.z)) / d;
                            let w2 = 1.0 - w0 - w1;
                            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                                raise(x, z, w0 * a.y + w1 * b.y + w2 * c.y);
                            }
                        }
                    }
                }
                // Its edges too, so a wall, a rail or a sliver no cell
                // centre falls in still stands in the map.
                for (p, q) in [(a, b), (b, c), (c, a)] {
                    let steps = ((p - q).xz().length() / (0.5 * cell)).ceil().max(1.0) as usize;
                    for s in 0..=steps {
                        let v = p.lerp(q, s as f32 / steps as f32);
                        raise(v.x, v.z, v.y);
                    }
                }
            }
        }
    }
    info!(
        "rain map: {width}x{depth} cells of {cell:.2} m from ({:.1}, {:.1}), {triangles} triangles, sky above {sky_y:.1} m, made in {:.1} ms",
        min.x,
        min.y,
        started.elapsed().as_secs_f64() * 1000.0
    );
    let mut map = RainMap {
        min,
        cell,
        width,
        depth,
        heights,
        cover: None,
        puddles: None,
    };
    let zones = kjk_game::look_file::Look::area(scene.look.as_deref())
        .and_then(|look| look.rain.as_ref())
        .map(|rain| {
            let mut zones = rain.zones_in_bevy();
            zones.truncate(crate::rain_fall::MAX_ZONES);
            zones
        })
        .unwrap_or(Vec::new());
    let has_puddles = kjk_game::look_file::Look::area(scene.look.as_deref())
        .is_some_and(|look| look.water_amount > 0.0);
    if has_puddles {
        let started = std::time::Instant::now();
        map.puddles = Some(PuddleField::of(&map));
        info!(
            "rain map: puddles' field made in {:.1} ms",
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    let started = std::time::Instant::now();
    map.cover = map.cover(&zones);
    if let Some(cover) = &map.cover {
        info!(
            "rain cover: {} cells, made in {:.1} ms",
            cover.data.len(),
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    Some(Arc::new(map))
}

/// Whether `scene` has a rain map: its look file has rain, with drops.
pub fn wanted(scene: &LoadedScene) -> bool {
    kjk_game::look_file::Look::area(scene.look.as_deref()).is_some_and(|look| look.rain.is_some())
}

/// Uploads the loaded area's rain map and hands it to `RainExposure`.
pub(crate) fn update_rain_map(
    primary: kjk_game::scene::PrimaryScene,
    (origin, frames): (
        Option<Res<kjk_game::scene::RenderOrigin>>,
        Option<Res<kjk_game::scene::ActiveFrameResolver>>,
    ),
    mut exposure: ResMut<RainExposure>,
    (mut intensity, mut area): (ResMut<RainIntensity>, ResMut<RainArea>),
    mut map_params: ResMut<MapParams>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let look = primary.get().and_then(|scene| {
        kjk_game::look_file::Look::area(scene.look.as_deref()).filter(|look| look.rain.is_some())
    });
    // The loader made the map off the main thread (`viewer::module_scene_with`).
    let map = look.and_then(|_| primary.get()?.builds.shared::<RainMap>());
    let default_origin = kjk_game::scene::RenderOrigin::default();
    let origin_ref = origin.as_deref().unwrap_or(&default_origin);
    let default_frames = kjk_game::scene::ActiveFrameResolver::default();
    let frames_ref = frames.as_deref().unwrap_or(&default_frames);
    let root_xf = primary
        .entry()
        .and_then(|entry| {
            kjk_game::scene::cell_root_xform(entry.frame, entry.origin_mm, origin_ref, frames_ref)
        })
        .unwrap_or(kjk_game::scene::CellRootXform::IDENTITY);
    debug_assert_eq!(
        root_xf.frame_rotation,
        Quat::IDENTITY,
        "update_rain_map axis-aligned bounds require identity frame_rotation"
    );
    let cell_offset_bevy = root_xf.translation;
    let (image, puddles, mut params) = match &map {
        Some(map) => (map.image(), map.puddle_image(), map.params()),
        None => (
            empty_image(),
            empty_puddle_image(),
            RainMapParams::unweathered(),
        ),
    };
    if map.is_some() && cell_offset_bevy != Vec3::ZERO {
        params.bounds.x += cell_offset_bevy.x;
        params.bounds.y += cell_offset_bevy.z;
        params.extra.x -= cell_offset_bevy.y;
    }
    let _ = images.insert(&RAIN_MAP, image);
    let _ = images.insert(&PUDDLE_MAP, puddles);
    if let Some(mut buffer) = buffers.get_mut(&RAIN_MAP_PARAMS) {
        kjk_game::shader_data::set(&mut buffer, &params);
    }
    map_params.0 = params;
    area.set_if_neq(RainArea(map.is_some()));
    exposure.map = map;
    exposure.origin_bevy = -cell_offset_bevy;
    intensity.0 = look.map_or(0.0, |look| look.rain_amount());
}

/// Loads the rain map's and the ripples' shaders, which `odyssey.wesl`
/// imports under `MATERIAL_WEATHER`, and `ssr.wesl` under `RAIN_RINGS`.
pub(crate) fn load_shaders(app: &mut App) {
    crate::shaders::RAIN_MAP.load(app);
    crate::shaders::RAIN_RIPPLES.load(app);
}

/// The rain map and the rain's intensity, added by
/// `atmosphere::WeatherAndFogPlugin`.
pub struct RainPlugin;

impl Plugin for RainPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<RainExposure>()
            .init_resource::<RainIntensity>()
            .init_resource::<RainArea>()
            .init_resource::<RainClock>()
            .add_plugins((
                ExtractResourcePlugin::<RainArea>::default(),
                ExtractResourcePlugin::<RainClock>::default(),
            ))
            .add_systems(PostUpdate, tick_clock.run_if(crate::atmosphere::weather_on))
            .init_resource::<MapParams>()
            .add_plugins(ExtractResourcePlugin::<RainIntensity>::default())
            .add_systems(
                Update,
                update_rain_map.run_if(kjk_game::scene::primary_scene_changed),
            );
    }
}
