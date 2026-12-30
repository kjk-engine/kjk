//! World-space shoreline & cliff signed-distance field (`WATER_SDF`) plus a
//! startup-generated tileable 2D Worley/Voronoi cellular seafoam texture
//! (`WATER_FOAM`).
//!
//! When a module scene loads (`game_render::spawn::update_water_sdf`), `build_area_water_sdf`
//! rasterizes the area's non-water room & obstacle geometry at the dominant
//! opaque sea elevation into a `256×256` world-space `Rgba8Unorm` texture:
//! - `R`: signed shoreline distance in `[-LAND_RANGE_M .. +MAX_SHORE_M]`
//!   (negative on dry/wet beach terrain, `0` at calm waterline, positive in sea)
//! - `G`: distance to steep cliffs, boulders, starship hulls, and seawalls (`[0 .. +MAX_CLIFF_M]`)
//! - `B`, `A`: smoothed unit vector `(dir_x, dir_z)` pointing shoreward (`[-1 .. +1]` -> `[0 .. 1]`)

use std::f32::consts::TAU;

use asset_odyssey::texture::{Blending, TextureFacts};
use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, ShaderType, TextureDimension, TextureFormat};
use bevy::render::storage::ShaderBuffer;

use crate::viewer::LoadedScene;

pub const WATER_FOAM: Handle<Image> = uuid_handle!("8d5f1a32-4e9b-4c21-b7d3-6f9a2e1c4b05");
pub const WATER_SDF: Handle<Image> = uuid_handle!("9e6a2b43-5f0c-4d32-c8e4-7a0b3f2d5c06");
pub const WATER_SDF_PARAMS: Handle<ShaderBuffer> =
    uuid_handle!("af7b3c54-601d-4e43-d9f5-8b1c403e6d07");

const FOAM_N: usize = 256;
const SDF_N: usize = 256;
pub const MAX_SHORE_M: f32 = 24.0;
pub const LAND_RANGE_M: f32 = 4.0;
pub const MAX_CLIFF_M: f32 = 12.0;
const BOUNDS_MARGIN_M: f32 = 28.0;

/// Shader parameters describing the active area's baked `WATER_SDF` bounds and height.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct WaterSdfParams {
    /// `(min_x, min_z, inv_span_x, inv_span_z)` in Bevy world XZ metres.
    pub bounds: Vec4,
    /// `(water_y, active, max_shore_m, land_range_m)` where `active = 1.0` if valid.
    pub info: Vec4,
    /// `(max_cliff_m, texel_size_m, 0.0, 0.0)`.
    pub extra: Vec4,
}

fn hash2(ix: i32, iy: i32, cells: i32, seed: u32) -> (f32, f32) {
    let wx = ix.rem_euclid(cells) as u32;
    let wy = iy.rem_euclid(cells) as u32;
    let mut h = wx.wrapping_mul(0x9E37_79B1) ^ wy.wrapping_mul(0x85EB_CA77) ^ seed;
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    let h1 = h ^ (h >> 16);
    let h2 = h1.wrapping_mul(0x7FEB_352D) ^ 0xA24B_33A5;
    let rx = ((h1 & 0xFFFF) as f32 + 0.5) / 65536.0;
    let ry = (((h2 >> 16) & 0xFFFF) as f32 + 0.5) / 65536.0;
    (rx, ry)
}

/// Evaluates periodic Worley/Voronoi `(f1, f2 - f1)` over `cells × cells` grid on `[0, 1)^2`.
fn worley_2d(u: f32, v: f32, cells: i32, seed: u32) -> (f32, f32) {
    let px = u * cells as f32;
    let py = v * cells as f32;
    let ix = px.floor() as i32;
    let iy = py.floor() as i32;
    let mut f1 = 1e9f32;
    let mut f2 = 1e9f32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let cx = ix + dx;
            let cy = iy + dy;
            let (jx, jy) = hash2(cx, cy, cells, seed);
            let rx = (cx as f32 + jx) - px;
            let ry = (cy as f32 + jy) - py;
            let d2 = rx * rx + ry * ry;
            if d2 < f1 {
                f2 = f1;
                f1 = d2;
            } else if d2 < f2 {
                f2 = d2;
            }
        }
    }
    let d1 = f1.sqrt();
    let d2 = f2.sqrt();
    (d1, (d2 - d1).max(0.0))
}

fn box_downsample(src: &[u8], width: usize, height: usize) -> (Vec<u8>, usize, usize) {
    let nw = (width / 2).max(1);
    let nh = (height / 2).max(1);
    let mut dst = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        let y0 = (y * 2).min(height - 1);
        let y1 = (y * 2 + 1).min(height - 1);
        for x in 0..nw {
            let x0 = (x * 2).min(width - 1);
            let x1 = (x * 2 + 1).min(width - 1);
            let i00 = (y0 * width + x0) * 4;
            let i10 = (y0 * width + x1) * 4;
            let i01 = (y1 * width + x0) * 4;
            let i11 = (y1 * width + x1) * 4;
            let o = (y * nw + x) * 4;
            for c in 0..4 {
                let sum = u16::from(src[i00 + c])
                    + u16::from(src[i10 + c])
                    + u16::from(src[i01 + c])
                    + u16::from(src[i11 + c]);
                dst[o + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    (dst, nw, nh)
}

/// Builds the seamless `256×256` multi-scale Voronoi cellular seafoam texture
/// (`Rgba8Unorm`, 9 mip levels).
///
/// - `R`: fine bubble filaments (`20×20` cells)
/// - `G`: medium lacy foam web (`9×9` cells)
/// - `B`: coarse frothy density clumping (`5×5` + organic FBM)
/// - `A`: combined frothy seafoam density
pub fn build_cellular_foam_image() -> Image {
    let mut mip0 = vec![0u8; FOAM_N * FOAM_N * 4];
    for y in 0..FOAM_N {
        let v = (y as f32 + 0.5) / (FOAM_N as f32);
        for x in 0..FOAM_N {
            let u = (x as f32 + 0.5) / (FOAM_N as f32);
            // Smooth domain warp using periodic harmonics so cell walls curve organically.
            let wu = 0.018 * (TAU * (2.0 * u + v)).sin() + 0.009 * (TAU * (3.0 * v - u)).cos();
            let wv = 0.018 * (TAU * (2.0 * v - u)).cos() + 0.009 * (TAU * (3.0 * u + v)).sin();
            let su = (u + wu).rem_euclid(1.0);
            let sv = (v + wv).rem_euclid(1.0);

            let (d1_f, e_f) = worley_2d(su, sv, 22, 0x1357_9BDF);
            let (_, e_m) = worley_2d(su, sv, 10, 0x2468_ACE1);
            let (d1_c, e_c) = worley_2d(su, sv, 5, 0x9E37_79B9);

            // Crisp bubble filaments along cell boundaries, leaving clear water windows in interiors.
            let fine = (-e_f * 9.5).exp() * 0.75 + (1.0 - (d1_f * 2.2).min(1.0)).powi(2) * 0.25;
            let med_web = (-e_m * 7.2).exp() * 0.85 + (-e_c * 4.5).exp() * 0.30;
            let med = med_web.clamp(0.0, 1.0);
            let clump =
                (0.55 * (1.0 - (d1_c * 1.4).min(1.0)) + 0.45 * (-e_c * 5.0).exp()).clamp(0.0, 1.0);
            let froth = (fine * 0.48 + med * 0.42 + clump * 0.28).clamp(0.0, 1.0);

            let o = (y * FOAM_N + x) * 4;
            mip0[o] = (fine.clamp(0.0, 1.0) * 255.0).round() as u8;
            mip0[o + 1] = (med.clamp(0.0, 1.0) * 255.0).round() as u8;
            mip0[o + 2] = (clump * 255.0).round() as u8;
            mip0[o + 3] = (froth * 255.0).round() as u8;
        }
    }

    let mut all_mips = Vec::with_capacity(FOAM_N * FOAM_N * 4 * 4 / 3 + 16);
    let mut cur = mip0;
    let (mut cw, mut ch) = (FOAM_N, FOAM_N);
    let mut mip_count = 0u32;
    loop {
        all_mips.extend_from_slice(&cur);
        mip_count += 1;
        if cw == 1 && ch == 1 {
            break;
        }
        let (next, nw, nh) = box_downsample(&cur, cw, ch);
        cur = next;
        cw = nw;
        ch = nh;
    }

    let mut image = Image::new_uninit(
        Extent3d {
            width: FOAM_N as u32,
            height: FOAM_N as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.data = Some(all_mips);
    image.texture_descriptor.mip_level_count = mip_count;
    image.sampler = foam_sampler();
    image
}

fn foam_sampler() -> ImageSampler {
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    })
}

/// Loads the deterministic `WATER_FOAM` mip chain from `store` when cached, or
/// builds and caches it on first run.
pub fn load_or_build_cellular_foam_image() -> Image {
    let expected_bytes: usize = (0..9).map(|m| (FOAM_N >> m) * (FOAM_N >> m) * 4).sum();
    let store = store::Store::open();
    let key = store::Key::of("water-foam-256-v1", &[]);
    if let Some(store) = &store
        && let Some(bytes) = store.get("cache/water-textures-v1", &key)
        && bytes.len() == expected_bytes
    {
        let mut image = Image::new_uninit(
            Extent3d {
                width: FOAM_N as u32,
                height: FOAM_N as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::default(),
        );
        image.data = Some(bytes);
        image.texture_descriptor.mip_level_count = 9;
        image.sampler = foam_sampler();
        return image;
    }
    let image = build_cellular_foam_image();
    if let (Some(store), Some(data)) = (&store, image.data.as_deref()) {
        let _ = store.put("cache/water-textures-v1", &key, data);
    }
    image
}

/// 1×1 neutral fallback `WATER_SDF` image used in indoor areas without ocean water.
pub fn build_fallback_sdf_image() -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.data = Some(vec![255, 255, 128, 128]);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// Felzenszwalb-Huttenlocher 1D squared Euclidean distance transform scaled by `step_m`.
fn edt_1d(f: &[f32], out: &mut [f32], n: usize, step_m: f32) {
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f32; n + 1];
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;
    let inv_step2 = 1.0 / (step_m * step_m).max(1e-8);
    let step2 = step_m * step_m;

    for q in 1..n {
        let qf = q as f32;
        let fq = f[q] * inv_step2;
        let mut s;
        loop {
            let r = v[k] as f32;
            let fr = f[v[k]] * inv_step2;
            s = ((fq + qf * qf) - (fr + r * r)) / (2.0 * qf - 2.0 * r);
            if s <= z[k] {
                if k == 0 {
                    break;
                }
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f32::INFINITY;
    }

    k = 0;
    for (q, cell) in out.iter_mut().enumerate().take(n) {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let d = q as f32 - v[k] as f32;
        *cell = d * d * step2 + f[v[k]];
    }
}

/// Exact 2D Euclidean distance (in metres) from any `true` pixel in `mask`.
pub(crate) fn euclidean_distance_transform(
    mask: &[bool],
    w: usize,
    h: usize,
    cell_x: f32,
    cell_z: f32,
) -> Vec<f32> {
    const INF: f32 = 1e12;
    let mut grid = vec![INF; w * h];
    let mut any_set = false;
    for (i, &m) in mask.iter().enumerate() {
        if m {
            grid[i] = 0.0;
            any_set = true;
        }
    }
    if !any_set {
        return vec![1e6; w * h];
    }

    let mut row_in = vec![0.0f32; w];
    let mut row_out = vec![0.0f32; w];
    for y in 0..h {
        let row = &grid[y * w..(y + 1) * w];
        row_in.copy_from_slice(row);
        edt_1d(&row_in, &mut row_out, w, cell_x);
        grid[y * w..(y + 1) * w].copy_from_slice(&row_out);
    }

    let mut col_in = vec![0.0f32; h];
    let mut col_out = vec![0.0f32; h];
    for x in 0..w {
        for y in 0..h {
            col_in[y] = grid[y * w + x];
        }
        edt_1d(&col_in, &mut col_out, h, cell_z);
        for y in 0..h {
            grid[y * w + x] = col_out[y].max(0.0).sqrt();
        }
    }
    grid
}

fn smooth_scalar_field(field: &mut [f32], w: usize, h: usize, passes: usize) {
    let mut tmp = vec![0.0f32; w * h];
    for _ in 0..passes {
        for y in 0..h {
            for x in 0..w {
                let x0 = x.saturating_sub(1);
                let x1 = (x + 1).min(w - 1);
                tmp[y * w + x] =
                    0.25 * field[y * w + x0] + 0.50 * field[y * w + x] + 0.25 * field[y * w + x1];
            }
        }
        for y in 0..h {
            let y0 = y.saturating_sub(1);
            let y1 = (y + 1).min(h - 1);
            for x in 0..w {
                field[y * w + x] =
                    0.25 * tmp[y0 * w + x] + 0.50 * tmp[y * w + x] + 0.25 * tmp[y1 * w + x];
            }
        }
    }
}

fn diffuse_facts<'a>(scene: &'a LoadedScene, texture: Option<&str>) -> Option<&'a TextureFacts> {
    let name = texture?;
    scene
        .textures
        .get(name)
        .or_else(|| scene.textures.get(&name.to_ascii_lowercase()))
        .map(|ir| &ir.facts)
}

fn is_rock_or_structure_tex(name: Option<&str>) -> bool {
    let Some(name) = name else {
        return false;
    };
    let l = name.to_ascii_lowercase();
    l.contains("rock")
        || l.contains("cliff")
        || l.contains("boulder")
        || l.contains("wall")
        || l.contains("hull")
        || l.contains("ship")
        || l.contains("hamhed")
        || l.contains("ebon")
        || l.contains("metal")
        || l.contains("stone")
        || l.contains("ruin")
        || l.contains("brick")
        || l.contains("temple")
}

/// The part of the line from `a` to `b` inside the box from `low` to `high`.
/// `None` when no part of it is, or when an end is not a number.
fn clip_to_box((low, high): (Vec3, Vec3), a: Vec3, b: Vec3) -> Option<(Vec3, Vec3)> {
    let along = b - a;
    if !a.is_finite() || !along.is_finite() {
        return None;
    }
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for axis in 0..3 {
        if along[axis] == 0.0 {
            if a[axis] < low[axis] || a[axis] > high[axis] {
                return None;
            }
            continue;
        }
        let ends = [low[axis], high[axis]].map(|side| (side - a[axis]) / along[axis]);
        from = from.max(ends[0].min(ends[1]));
        to = to.min(ends[0].max(ends[1]));
    }
    (from <= to).then(|| (a + along * from, a + along * to))
}

/// Marks each cell of `mask` that the line from `a` to `b` crosses inside the
/// box from `low` to `high`. The mask's `SDF_N` by `SDF_N` cells cover the
/// box from above. Returns how many places on the line it looked at.
///
/// The steps are half a cell long, so a line takes at most twice `SDF_N` of
/// them. A step in metres would need tens of thousands for one edge of the
/// 8 km swoop track over Manaan's sea, whose cells are 80 times as long as
/// they are wide (#1384).
fn mark_edge(mask: &mut [bool], (low, high): (Vec3, Vec3), a: Vec3, b: Vec3) -> usize {
    let Some((a, b)) = clip_to_box((low, high), a, b) else {
        return 0;
    };
    let cells = |at: Vec3| (at - low) / (high - low) * SDF_N as f32;
    let (a, b) = (cells(a), cells(b));
    let longest = (b.x - a.x).abs().max((b.z - a.z).abs());
    let steps = (longest * 2.0).ceil().max(1.0) as usize;
    for step in 0..=steps {
        let at = a.lerp(b, step as f32 / steps as f32);
        let [x, z] = [at.x, at.z].map(|cell| (cell.max(0.0) as usize).min(SDF_N - 1));
        mask[z * SDF_N + x] = true;
    }
    steps + 1
}

/// Automatically rasterizes an area's non-water coastlines, boulders, cliffs,
/// crashed ship hulls, and seawalls into a smoothed `256×256` world-space
/// signed-distance field (`WATER_SDF`) + `WaterSdfParams`.
pub fn build_area_water_sdf(scene: &LoadedScene) -> (Image, WaterSdfParams) {
    let to_bevy = crate::scene::game_to_bevy();
    let is_walkable_room: Vec<bool> = (0..scene.models.len())
        .map(|idx| {
            scene
                .rooms
                .iter()
                .any(|room| room.model == Some(idx) && !crate::fight_rooms::seen_only(room))
        })
        .collect();

    // Pass 1: find dominant opaque sea level `water_y` across ALL room/static models
    // (including `seen_only` sea-backdrop rooms like Lehon's `m41aa_01e` and `m41aa_01c`).
    let mut sea_levels: Vec<(f32, f32)> = Vec::new();
    for placed in &scene.models {
        let frame = crate::scene::placement(placed);
        for mesh in &placed.ir.meshes {
            if mesh.skin.is_some() {
                continue;
            }
            let tex = mesh.texture.as_deref();
            let diffuse = diffuse_facts(scene, tex);
            if crate::surface::water(diffuse).is_some()
                || !crate::surface::is_opaque_water(tex, diffuse)
            {
                continue;
            }
            let node = frame * crate::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            for tri in mesh.indices.as_chunks::<3>().0 {
                let (Some(a), Some(b), Some(c)) = (
                    mesh.positions.get(tri[0] as usize),
                    mesh.positions.get(tri[1] as usize),
                    mesh.positions.get(tri[2] as usize),
                ) else {
                    continue;
                };
                let va = to_bevy * node.transform_point3(Vec3::from_array(*a));
                let vb = to_bevy * node.transform_point3(Vec3::from_array(*b));
                let vc = to_bevy * node.transform_point3(Vec3::from_array(*c));
                let cross = (vb - va).cross(vc - va);
                if cross.y.abs() > 1e-4 {
                    let y_avg = (va.y + vb.y + vc.y) / 3.0;
                    let area = 0.5 * cross.y.abs();
                    if let Some(bucket) = sea_levels
                        .iter_mut()
                        .find(|(y, _)| (*y - y_avg).abs() < 0.35)
                    {
                        bucket.1 += area;
                    } else {
                        sea_levels.push((y_avg, area));
                    }
                }
            }
        }
    }

    let Some(&(water_y, _)) = sea_levels
        .iter()
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    else {
        return (build_fallback_sdf_image(), WaterSdfParams::default());
    };

    // Determine playable coastline focus XZ box from walkable rooms (+75 m margin so
    // offshore cliffs, boulders, and the crashed starship hull are included without
    // diluting SDF resolution across distant horizon skybox terrain).
    const WALKABLE_FOCUS_MARGIN_M: f32 = 75.0;
    let (mut focus_min_x, mut focus_max_x) = (f32::MAX, f32::MIN);
    let (mut focus_min_z, mut focus_max_z) = (f32::MAX, f32::MIN);
    for (idx, placed) in scene.models.iter().enumerate() {
        if !is_walkable_room[idx] {
            continue;
        }
        let frame = crate::scene::placement(placed);
        for mesh in &placed.ir.meshes {
            let node = frame * crate::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            for p in &mesh.positions {
                let v = to_bevy * node.transform_point3(Vec3::from_array(*p));
                focus_min_x = focus_min_x.min(v.x);
                focus_max_x = focus_max_x.max(v.x);
                focus_min_z = focus_min_z.min(v.z);
                focus_max_z = focus_max_z.max(v.z);
            }
        }
    }
    if focus_min_x <= focus_max_x {
        focus_min_x -= WALKABLE_FOCUS_MARGIN_M;
        focus_max_x += WALKABLE_FOCUS_MARGIN_M;
        focus_min_z -= WALKABLE_FOCUS_MARGIN_M;
        focus_max_z += WALKABLE_FOCUS_MARGIN_M;
    } else {
        focus_min_x = -220.0;
        focus_max_x = 220.0;
        focus_min_z = -220.0;
        focus_max_z = 220.0;
    }

    // Collect solid terrain & cliff triangles intersecting the waterline zone inside focus bounds.
    struct SolidTri {
        v0: Vec3,
        v1: Vec3,
        v2: Vec3,
        ny: f32,
        is_beach_candidate: bool,
    }
    let mut tris = Vec::new();
    let (mut min_x, mut max_x) = (f32::MAX, f32::MIN);
    let (mut min_z, mut max_z) = (f32::MAX, f32::MIN);

    for (idx, placed) in scene.models.iter().enumerate() {
        let frame = crate::scene::placement(placed);
        for mesh in &placed.ir.meshes {
            if mesh.skin.is_some() || mesh.alpha < 0.99 {
                continue;
            }
            let tex = mesh.texture.as_deref();
            let diffuse = diffuse_facts(scene, tex);
            if crate::surface::is_opaque_water(tex, diffuse)
                || crate::surface::is_shore_water(tex, diffuse)
                || crate::surface::water(diffuse).is_some()
            {
                continue;
            }
            if diffuse.is_some_and(|f| {
                f.decal || f.blending != Blending::Default || f.blending == Blending::PunchThrough
            }) {
                continue;
            }
            let node = frame * crate::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            let rock_or_prop =
                !is_walkable_room[idx] || !placed.is_static || is_rock_or_structure_tex(tex);

            for tri in mesh.indices.as_chunks::<3>().0 {
                let (Some(a), Some(b), Some(c)) = (
                    mesh.positions.get(tri[0] as usize),
                    mesh.positions.get(tri[1] as usize),
                    mesh.positions.get(tri[2] as usize),
                ) else {
                    continue;
                };
                let v0 = to_bevy * node.transform_point3(Vec3::from_array(*a));
                let v1 = to_bevy * node.transform_point3(Vec3::from_array(*b));
                let v2 = to_bevy * node.transform_point3(Vec3::from_array(*c));
                let t_min_x = v0.x.min(v1.x).min(v2.x);
                let t_max_x = v0.x.max(v1.x).max(v2.x);
                let t_min_z = v0.z.min(v1.z).min(v2.z);
                let t_max_z = v0.z.max(v1.z).max(v2.z);
                if t_max_x < focus_min_x
                    || t_min_x > focus_max_x
                    || t_max_z < focus_min_z
                    || t_min_z > focus_max_z
                {
                    continue;
                }
                let tri_min_y = v0.y.min(v1.y).min(v2.y);
                let tri_max_y = v0.y.max(v1.y).max(v2.y);
                if tri_max_y < water_y - 0.65 || tri_min_y > water_y + 4.5 {
                    continue;
                }
                let n = (v1 - v0).cross(v2 - v0);
                let n_len = n.length();
                if n_len < 1e-6 {
                    continue;
                }
                let ny = (n.y / n_len).abs();
                let is_beach_candidate = !rock_or_prop && ny >= 0.72 && tri_max_y > water_y + 0.08;
                let is_cliff_candidate = tri_max_y > water_y + 0.18
                    && tri_min_y < water_y + 4.0
                    && (ny < 0.72 || rock_or_prop);
                if !is_beach_candidate && !is_cliff_candidate {
                    continue;
                }
                min_x = min_x.min(t_min_x.max(focus_min_x));
                max_x = max_x.max(t_max_x.min(focus_max_x));
                min_z = min_z.min(t_min_z.max(focus_min_z));
                max_z = max_z.max(t_max_z.min(focus_max_z));
                tris.push(SolidTri {
                    v0,
                    v1,
                    v2,
                    ny,
                    is_beach_candidate,
                });
            }
        }
    }

    if tris.is_empty() || min_x > max_x {
        return (build_fallback_sdf_image(), WaterSdfParams::default());
    }

    min_x -= BOUNDS_MARGIN_M;
    max_x += BOUNDS_MARGIN_M;
    min_z -= BOUNDS_MARGIN_M;
    max_z += BOUNDS_MARGIN_M;
    let span_x = (max_x - min_x).max(32.0);
    let span_z = (max_z - min_z).max(32.0);
    let cell_x = span_x / (SDF_N as f32);
    let cell_z = span_z / (SDF_N as f32);

    let mut beach_mask = vec![false; SDF_N * SDF_N];
    let mut cliff_mask = vec![false; SDF_N * SDF_N];

    // The box of the grid, over the heights at which a wall meets the water.
    let low = Vec3::new(min_x, water_y - 0.35, min_z);
    let high = Vec3::new(min_x + span_x, water_y + 3.5, min_z + span_z);

    for t in &tris {
        let t_min_x = t.v0.x.min(t.v1.x).min(t.v2.x);
        let t_max_x = t.v0.x.max(t.v1.x).max(t.v2.x);
        let t_min_z = t.v0.z.min(t.v1.z).min(t.v2.z);
        let t_max_z = t.v0.z.max(t.v1.z).max(t.v2.z);

        let gx0 = ((t_min_x - min_x) / cell_x).floor().max(0.0) as usize;
        let gx1 = (((t_max_x - min_x) / cell_x).ceil() as usize).min(SDF_N - 1);
        let gz0 = ((t_min_z - min_z) / cell_z).floor().max(0.0) as usize;
        let gz1 = (((t_max_z - min_z) / cell_z).ceil() as usize).min(SDF_N - 1);

        let denom = (t.v1.z - t.v2.z) * (t.v0.x - t.v2.x) + (t.v2.x - t.v1.x) * (t.v0.z - t.v2.z);
        if denom.abs() > 1e-6 {
            let inv_d = 1.0 / denom;
            for gz in gz0..=gz1 {
                let cz = min_z + (gz as f32 + 0.5) * cell_z;
                for gx in gx0..=gx1 {
                    let cx = min_x + (gx as f32 + 0.5) * cell_x;
                    let w0 = ((t.v1.z - t.v2.z) * (cx - t.v2.x)
                        + (t.v2.x - t.v1.x) * (cz - t.v2.z))
                        * inv_d;
                    let w1 = ((t.v2.z - t.v0.z) * (cx - t.v2.x)
                        + (t.v0.x - t.v2.x) * (cz - t.v2.z))
                        * inv_d;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= -0.02 && w1 >= -0.02 && w2 >= -0.02 {
                        let y = w0 * t.v0.y + w1 * t.v1.y + w2 * t.v2.y;
                        if t.is_beach_candidate && y >= water_y + 0.08 {
                            beach_mask[gz * SDF_N + gx] = true;
                        } else if !t.is_beach_candidate && y >= water_y - 0.35 && y <= water_y + 3.8
                        {
                            cliff_mask[gz * SDF_N + gx] = true;
                        }
                    }
                }
            }
        }

        // Rasterize steep wall/hull triangle edges directly so vertical faces are never missed.
        if !t.is_beach_candidate && t.ny < 0.72 {
            for (ea, eb) in [(t.v0, t.v1), (t.v1, t.v2), (t.v2, t.v0)] {
                mark_edge(&mut cliff_mask, (low, high), ea, eb);
            }
        }
    }

    // Pass 3: compute signed beach distance (`+` seaward, `-` inland) & unsigned cliff distance.
    let not_beach: Vec<bool> = beach_mask.iter().map(|&b| !b).collect();
    let dist_to_land = euclidean_distance_transform(&beach_mask, SDF_N, SDF_N, cell_x, cell_z);
    let dist_to_water = euclidean_distance_transform(&not_beach, SDF_N, SDF_N, cell_x, cell_z);
    let has_beach = beach_mask.iter().any(|&b| b);
    let mut signed_shore = vec![MAX_SHORE_M; SDF_N * SDF_N];
    if has_beach {
        for i in 0..signed_shore.len() {
            signed_shore[i] =
                (dist_to_land[i] - dist_to_water[i]).clamp(-LAND_RANGE_M, MAX_SHORE_M);
        }
        smooth_scalar_field(&mut signed_shore, SDF_N, SDF_N, 2);
    }

    let mut cliff_dist = euclidean_distance_transform(&cliff_mask, SDF_N, SDF_N, cell_x, cell_z);
    smooth_scalar_field(&mut cliff_dist, SDF_N, SDF_N, 1);

    let mut rgba = vec![0u8; SDF_N * SDF_N * 4];
    for gz in 0..SDF_N {
        let z0 = gz.saturating_sub(1);
        let z1 = (gz + 1).min(SDF_N - 1);
        for gx in 0..SDF_N {
            let x0 = gx.saturating_sub(1);
            let x1 = (gx + 1).min(SDF_N - 1);
            let idx = gz * SDF_N + gx;

            // Gradient pointing toward lower `signed_shore` (toward land/beach).
            let sgx =
                (signed_shore[gz * SDF_N + x0] - signed_shore[gz * SDF_N + x1]) / (2.0 * cell_x);
            let sgz =
                (signed_shore[z0 * SDF_N + gx] - signed_shore[z1 * SDF_N + gx]) / (2.0 * cell_z);
            let s_mag2 = sgx * sgx + sgz * sgz;
            let (dir_x, dir_z) = if has_beach && s_mag2 > 1e-6 {
                let inv = 1.0 / s_mag2.sqrt();
                (sgx * inv, sgz * inv)
            } else {
                let cgx =
                    (cliff_dist[gz * SDF_N + x0] - cliff_dist[gz * SDF_N + x1]) / (2.0 * cell_x);
                let cgz =
                    (cliff_dist[z0 * SDF_N + gx] - cliff_dist[z1 * SDF_N + gx]) / (2.0 * cell_z);
                let c_mag2 = cgx * cgx + cgz * cgz;
                if c_mag2 > 1e-6 {
                    let inv = 1.0 / c_mag2.sqrt();
                    (cgx * inv, cgz * inv)
                } else {
                    (0.0, 1.0)
                }
            };

            let r =
                ((signed_shore[idx] + LAND_RANGE_M) / (MAX_SHORE_M + LAND_RANGE_M)).clamp(0.0, 1.0);
            let g = (cliff_dist[idx] / MAX_CLIFF_M).clamp(0.0, 1.0);
            let b = (dir_x * 0.5 + 0.5).clamp(0.0, 1.0);
            let a = (dir_z * 0.5 + 0.5).clamp(0.0, 1.0);

            let o = idx * 4;
            rgba[o] = (r * 255.0).round() as u8;
            rgba[o + 1] = (g * 255.0).round() as u8;
            rgba[o + 2] = (b * 255.0).round() as u8;
            rgba[o + 3] = (a * 255.0).round() as u8;
        }
    }

    let mut image = Image::new_uninit(
        Extent3d {
            width: SDF_N as u32,
            height: SDF_N as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    image.data = Some(rgba);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });

    let beach_px = beach_mask.iter().filter(|&&b| b).count();
    let cliff_px = cliff_mask.iter().filter(|&&b| b).count();
    info!(
        "water_sdf: active=true water_y={water_y:.2} bounds=({min_x:.1}..{max_x:.1}, {min_z:.1}..{max_z:.1}) cell={:.2}m beach_px={beach_px} cliff_px={cliff_px}",
        0.5 * (cell_x + cell_z)
    );

    let params = WaterSdfParams {
        bounds: Vec4::new(min_x, min_z, 1.0 / span_x, 1.0 / span_z),
        info: Vec4::new(water_y, 1.0, MAX_SHORE_M, LAND_RANGE_M),
        extra: Vec4::new(MAX_CLIFF_M, 0.5 * (cell_x + cell_z), 0.0, 0.0),
    };
    (image, params)
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    let foam_check = || -> Result<String, String> {
        let img = build_cellular_foam_image();
        let expected: usize = (0..9).map(|m| (256usize >> m) * (256usize >> m) * 4).sum();
        let data = img.data.as_deref().unwrap_or(&[]);
        let dims_ok = img.texture_descriptor.size.width == 256
            && img.texture_descriptor.size.height == 256
            && img.texture_descriptor.mip_level_count == 9
            && data.len() == expected;
        let mut spread_ok = false;
        let mut wrap_ok = false;
        let mut detail = String::new();
        if data.len() >= 256 * 256 * 4 {
            let mip0 = &data[..256 * 256 * 4];
            let (mut min_r, mut max_r) = (u8::MAX, u8::MIN);
            for px in mip0.as_chunks::<4>().0 {
                min_r = min_r.min(px[0]);
                max_r = max_r.max(px[0]);
            }
            spread_ok = min_r < 85 && max_r > 190;
            let mut wrap_diff = 0u32;
            for y in 0..256 {
                let a = mip0[(y * 256) * 4];
                let b = mip0[(y * 256 + 255) * 4];
                wrap_diff += u32::from(a.abs_diff(b));
            }
            let avg_diff = wrap_diff as f32 / 256.0;
            wrap_ok = avg_diff < 26.0;
            detail = format!("contrast={min_r}..{max_r}, wrap={avg_diff:.2}");
        }
        sim::probe::check(dims_ok && spread_ok && wrap_ok, detail)
    };

    let edt_check = || -> Result<String, String> {
        let w = 32usize;
        let h = 32usize;
        let mut mask = vec![false; w * h];
        mask[16 * w + 16] = true;
        let dist = euclidean_distance_transform(&mask, w, h, 0.5, 0.5);
        let d0 = dist[16 * w + 16];
        let dx = dist[16 * w + 22];
        let ddiag = dist[24 * w + 22];
        let diag = (6.0f32 * 0.5).hypot(8.0 * 0.5);
        let ok = d0.abs() < 1e-4 && (dx - 3.0).abs() < 1e-4 && (ddiag - diag).abs() < 1e-3;
        sim::probe::check(ok, format!("d0={d0}, dx={dx}, ddiag={ddiag}"))
    };

    // A track 8 km long and 100 m wide, whose walls run its whole length.
    let long_edge_check = || -> Result<String, String> {
        let bounds = (Vec3::new(0.0, -0.35, 0.0), Vec3::new(100.0, 3.5, 8000.0));
        let marked = |a: Vec3, b: Vec3| {
            let mut mask = vec![false; SDF_N * SDF_N];
            let looked = mark_edge(&mut mask, bounds, a, b);
            (looked, mask.iter().filter(|&&cell| cell).count())
        };
        let wall = marked(Vec3::new(50.0, 1.0, -9000.0), Vec3::new(50.0, 1.0, 17000.0));
        let post = marked(Vec3::new(50.0, -20.0, 400.0), Vec3::new(50.0, 20.0, 400.0));
        let above = marked(Vec3::new(50.0, 9.0, 0.0), Vec3::new(50.0, 9.0, 8000.0));
        let broken = [f32::NAN, f32::INFINITY].map(|x| marked(Vec3::ZERO, Vec3::splat(x)));
        let ok = wall.1 == SDF_N
            && wall.0 <= 2 * SDF_N + 2
            && post.1 == 1
            && above == (0, 0)
            && broken == [(0, 0); 2];
        sim::probe::check(
            ok,
            format!(
                "places looked at and cells marked: wall {wall:?}, post {post:?}, \
                 above the water {above:?}, broken {broken:?}"
            ),
        )
    };

    vec![
        (
            "water cellular foam image builds clean tileable mips",
            foam_check(),
        ),
        (
            "water euclidean distance transform matches exact metric",
            edt_check(),
        ),
        (
            "water shore marks a long wall in few steps",
            long_edge_check(),
        ),
    ]
}
