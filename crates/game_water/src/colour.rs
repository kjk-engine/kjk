//! A liquid's numbers for the shader (`GpuLiquid`), with its colours taken
//! from the original's textures.
//!
//! Clear water takes its deep colour from what the original draws over deep
//! water. The original blends its cube map over whatever lies behind the
//! water, at the cube map's own alpha: on Lehon over the painted sea floor
//! (`LUN_sea01`), whose turquoise shows through `CM_unwbeach`'s dark navy,
//! and where nothing lies under the water, as on Telos's lake, over the
//! area's fog. The cube map is read in the directions a surface reflects for
//! a camera a few metres above it, from 3° to 40° above the horizon, the low
//! directions weighted most, as a grazing view sees them most. The floor's
//! colour is the field's mean over the body's deep water (`deep_floor`). A
//! murky or coloured liquid takes its colour from its diffuse texture.

use bevy::math::{Vec3, Vec4};

use kjk_game::viewer::LoadedScene;
use kjk_game::water_field::{Body, GpuLiquid};
use kjk_game::water_files::{ColourFrom, Liquid, WaterFiles};

use crate::bake::lin;

/// The shader's numbers of liquid `name`.
pub fn gpu_liquid(
    scene: &LoadedScene,
    files: &WaterFiles,
    name: &str,
    bodies: &[Body],
    deep_floor: Option<Vec3>,
) -> GpuLiquid {
    // A liquid the map does not hold takes the default liquid's numbers.
    let liquid = files
        .liquids
        .get(name)
        .cloned()
        .unwrap_or_else(Liquid::default);
    // The highest body of the liquid is the surface seen from above.
    let texture = bodies
        .iter()
        .filter(|b| b.liquid.as_deref() == Some(name))
        .max_by(|a, b| a.height.total_cmp(&b.height))
        .and_then(|b| b.textures.first());
    let behind =
        deep_floor.unwrap_or_else(|| scene.fog.as_ref().map_or(Vec3::ZERO, |fog| srgb(fog.color)));
    let original = texture.and_then(|t| original_colour(scene, t, liquid.colour_from, behind));
    let deep = match (liquid.colour_from, original) {
        (ColourFrom::Given, _) | (_, None) => srgb(liquid.colour),
        (_, Some(colour)) => colour,
    };
    let grey = Vec3::splat(deep.dot(Vec3::new(0.2126, 0.7152, 0.0722)));
    let deep = deep.lerp(grey, liquid.colour_grey.clamp(0.0, 1.0)) * liquid.colour_gain.max(0.0);
    if let Some(t) = texture {
        bevy::log::info!(
            "water field: liquid {name} takes its colour {:?} from {t} ({:?})",
            deep,
            liquid.colour_from
        );
    }
    // The first of the liquid's textures with a cube map gives the sky.
    let sky = bodies
        .iter()
        .filter(|b| b.liquid.as_deref() == Some(name))
        .flat_map(|b| b.textures.iter())
        .find_map(|t| {
            let cube = ir_of(scene, ir_of(scene, t)?.facts.envmap.as_deref()?)?;
            cube_colour(cube).map(|(rgb, _)| rgb)
        });
    let cube_mean = sky;
    let mut packed = pack(&liquid, deep);
    let painted = bodies
        .iter()
        .filter(|b| b.liquid.as_deref() == Some(name))
        .flat_map(|b| b.textures.iter())
        .any(|t| files.texture(t).is_some_and(|e| e.paint_depth.is_some()));
    packed.look.z = if painted { 1.0 } else { 0.0 };
    if let Some(c) = liquid.sky_colour {
        let brightness = cube_mean.map_or(0.0, |m| m.dot(Vec3::new(0.2126, 0.7152, 0.0722)));
        packed.sky = srgb(c).extend(brightness);
        packed.look.w = 1.0;
    }
    if let Some(sky) = sky {
        packed.sky = sky.extend(1.0);
    }
    packed
}

fn pack(liquid: &Liquid, deep: Vec3) -> GpuLiquid {
    let a = liquid.absorption;
    let scatter = liquid.scatter_colour.map_or(deep, srgb);
    let glow_rgb = liquid.glow_colour.map_or(deep, srgb);
    GpuLiquid {
        absorption: Vec4::new(a[0], a[1], a[2], liquid.roughness),
        deep: deep.extend(liquid.reflect),
        bed: srgb(liquid.bed_colour).extend(liquid.ripples),
        foam: srgb(liquid.foam_colour).extend(liquid.crest_light),
        crest: srgb(liquid.crest_colour).extend(liquid.caustics),
        look: Vec4::new(liquid.mirror, liquid.glints, 0.0, 0.0),
        sky: Vec4::ZERO,
        shallow: liquid
            .shallow_colour
            .map_or(Vec4::ZERO, |c| srgb(c).extend(liquid.shallow_m.max(0.05))),
        surface: Vec4::new(
            liquid.ripple_light,
            liquid.river_foam.clamp(0.0, 1.0),
            liquid.wake_strength.clamp(0.0, 1.5),
            liquid.bank_foam.clamp(0.0, 1.0),
        ),
        current: Vec4::new(
            liquid.current_mps.max(0.0),
            liquid.current_way[0],
            liquid.current_way[1],
            liquid.current_ripples.clamp(0.0, 1.0),
        ),
        optics: Vec4::new(
            liquid.murk.clamp(0.0, 1.0),
            liquid.refract.max(0.0),
            liquid.edge_fade_m.max(0.0),
            liquid.diffuse_keep.clamp(0.0, 1.0),
        ),
        scatter: scatter.extend(liquid.viscosity.clamp(0.0, 1.0)),
        waves_cfg: Vec4::new(
            liquid.wave_scale.max(0.0),
            liquid.wave_length_m.max(0.15),
            liquid.flow_mps.max(0.0),
            liquid.flow_jitter.clamp(0.0, 1.0),
        ),
        glow: glow_rgb.extend(liquid.glow.max(0.0)),
        glow_light: Vec4::new(
            liquid.glow_pulse.clamp(0.0, 1.0),
            liquid.light_strength.max(0.0),
            liquid.light_reach_m.max(0.5),
            liquid.rain_ripples.clamp(0.0, 1.0),
        ),
        bubbles_cfg: Vec4::new(
            liquid.bubbles.clamp(0.0, 1.0),
            liquid.bubble_size_m.max(0.03),
            liquid.bubble_speed.max(0.05),
            liquid.contact_foam.clamp(0.0, 1.0),
        ),
        film_col: srgb(liquid.film_colour).extend(liquid.film.clamp(0.0, 1.0)),
        film_cfg: Vec4::new(
            liquid.film_roughness.clamp(0.02, 1.0),
            liquid.film_scale_m.max(0.2),
            liquid.film_edge_bias.clamp(-1.0, 1.0),
            liquid.film_blocks_glow.clamp(0.0, 1.0),
        ),
        contact_iri: Vec4::new(
            liquid.contact_foam_m.max(0.05),
            liquid.iridescence.clamp(0.0, 1.0),
            liquid.iridescence_nm.max(50.0),
            liquid.solid_fizz.clamp(0.0, 1.0),
        ),
        solid_col: srgb(liquid.solid_frost_colour).extend(liquid.solid_frost.clamp(0.0, 1.0)),
        solid_cfg: Vec4::new(
            liquid.solid_crystal_m.max(0.1),
            liquid.solid_translucency.clamp(0.0, 1.0),
            f32::from(u8::from(liquid.rain_in_world)),
            0.0,
        ),
    }
}

/// Linear sRGB colour for a liquid's rising fumes.
pub(crate) fn fume_colour(liquid: &Liquid, gpu: &GpuLiquid) -> Vec3 {
    liquid.fume_colour.map_or_else(|| gpu.glow.truncate(), srgb)
}

fn srgb(c: [f32; 3]) -> Vec3 {
    let f = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    Vec3::new(f(c[0]), f(c[1]), f(c[2]))
}

fn ir_of<'a>(scene: &'a LoadedScene, name: &str) -> Option<&'a asset_odyssey::texture::TextureIr> {
    scene.textures.get(name).or_else(|| {
        scene
            .textures
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v)
    })
}

/// The linear colour the original gives the deep water of texture
/// `texture`, with `behind` what lies behind the water.
fn original_colour(
    scene: &LoadedScene,
    texture: &str,
    from: ColourFrom,
    behind: Vec3,
) -> Option<Vec3> {
    let ir = ir_of(scene, texture)?;
    match from {
        ColourFrom::CubeMap => {
            let cube = ir_of(scene, ir.facts.envmap.as_deref()?)?;
            let (rgb, alpha) = cube_colour(cube)?;
            bevy::log::info!(
                "water field: {texture}'s cube map shows {rgb:?} at alpha {alpha:.2} over {behind:?}"
            );
            Some(behind.lerp(rgb, alpha))
        }
        ColourFrom::Diffuse => mean_colour(ir),
        ColourFrom::Given => None,
    }
}

/// The mean linear colour of a texture's smallest level.
fn mean_colour(ir: &asset_odyssey::texture::TextureIr) -> Option<Vec3> {
    let decoded = ir.decoded();
    let data = decoded.mips.last()?;
    let pixels = data.as_chunks::<4>().0;
    if pixels.is_empty() {
        return None;
    }
    let sum = pixels.iter().fold(Vec3::ZERO, |s, p| {
        s + Vec3::new(lin(p[0]), lin(p[1]), lin(p[2]))
    });
    Some(sum / pixels.len() as f32)
}

/// The cube map's mean linear colour and mean alpha over the directions a
/// sea reflects: from 3° to 40° above the horizon, weighted toward the
/// horizon.
fn cube_colour(cube: &asset_odyssey::texture::TextureIr) -> Option<(Vec3, f32)> {
    if cube.faces.len() != 6 {
        return None;
    }
    let mut sum = Vec3::ZERO;
    let mut alpha = 0.0f32;
    let mut weight = 0.0f32;
    for (face, chain) in cube.faces.iter().enumerate() {
        let flat = asset_odyssey::texture::TextureIr {
            mips: chain.clone(),
            faces: Vec::new(),
            frame_mips: Vec::new(),
            cube: false,
            ..cube.clone()
        };
        let decoded = flat.decoded();
        let mut level = 0;
        while level + 1 < decoded.mips.len() && (decoded.width as usize >> level) > 32 {
            level += 1;
        }
        let w = (decoded.width as usize >> level).max(1);
        let h = (decoded.height as usize >> level).max(1);
        let data = &decoded.mips[level];
        if data.len() < w * h * 4 {
            continue;
        }
        for y in 0..h {
            for x in 0..w {
                let s = 2.0 * (x as f32 + 0.5) / w as f32 - 1.0;
                let t = 2.0 * (y as f32 + 0.5) / h as f32 - 1.0;
                // The faces in wgpu's order: +x, -x, +y, -y, +z, -z.
                let d = match face {
                    0 => Vec3::new(1.0, -t, -s),
                    1 => Vec3::new(-1.0, -t, s),
                    2 => Vec3::new(s, 1.0, t),
                    3 => Vec3::new(s, -1.0, -t),
                    4 => Vec3::new(s, -t, 1.0),
                    _ => Vec3::new(-s, -t, -1.0),
                };
                let len = d.length();
                // The cube's z is up, as the shader looks it up.
                let elevation = (d.z / len).asin().to_degrees();
                if !(3.0..=40.0).contains(&elevation) {
                    continue;
                }
                let solid = 1.0 / (len * len * len);
                let w_dir = solid * (1.0 - (elevation - 3.0) / 45.0);
                let p = &data[(y * w + x) * 4..(y * w + x) * 4 + 4];
                sum += Vec3::new(lin(p[0]), lin(p[1]), lin(p[2])) * w_dir;
                alpha += p[3] as f32 / 255.0 * w_dir;
                weight += w_dir;
            }
        }
    }
    (weight > 0.0).then(|| (sum / weight, alpha / weight))
}
