//! An area's surroundings, for the reflections that screen-space
//! reflections miss (`ssr.wesl`, `surroundings_reflection`). A reflection
//! that leaves the screen, such as a floor's seen from above pointing at the
//! sky, finds nothing on screen. With a picture of the area's surroundings it
//! takes its colour from the picture instead of from nothing.
//!
//! The picture is `env/<module>.png` in a mod of the profile, which the
//! area's remaster data finds (`area_data`): six square views, 90
//! degrees wide, taken from one point of the area and stacked top to bottom
//! in the order of `FACES`. They can be shot with the game's own `camera`
//! and `screenshot` commands, with the interface hidden. Each view is the
//! one `scene::camera_transform` makes for its yaw and pitch, so the shader
//! finds a direction's texel with the same forward, right and up vectors.
//! The values are the screen's sRGB ones, and the texture decodes them to
//! linear light, as the scene's colours are.
//!
//! The area's look file tunes it (`docs/TEXTURE-MAPS.md`). `env_strength`
//! scales the picture's share (1 when unset). The picture's nearby lights
//! and walls would land in the wrong place if it counted as infinitely far,
//! so with `env_origin` (where it was shot, in the game's coordinates) and
//! `env_radius`, a reflection is read where its ray leaves a sphere of that
//! radius around that point. `env_blur` sets how much the views are
//! blurred, in percent of a view's side (1.5 when unset).
//!
//! The picture is read and blurred on the loader thread (`read`). An area
//! without one, or whose look file sets `env_strength` to 0, draws plain
//! screen-space reflections, as Core does: the reflection pass is built
//! without the surroundings, and binds no picture.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::scene::SceneContent;

/// The six views, as (yaw, pitch) in degrees for the `camera` command, in
/// the picture's order: Bevy's +X, -X, +Z, -Z, +Y and -Y. Up and down stop
/// short of 90 degrees, where `looking_to` has no right vector.
pub const FACES: [(f32, f32); 6] = [
    (0.0, 0.0),
    (180.0, 0.0),
    (-90.0, 0.0),
    (90.0, 0.0),
    (0.0, 89.9),
    (0.0, -89.9),
];

/// The broad copy's blur, in percent of a view's side.
const BROAD_BLUR: f32 = 10.0;

/// The blur of the sharp copy when the look file sets none, in percent of a
/// view's side.
const SHARP_BLUR: f32 = 1.5;

/// The largest side of a view on the GPU, in texels. The picture is then
/// at most 1024 by 3072 texels, which every graphics card can hold.
const MOST_SIDE: u32 = 512;

/// An area's surroundings, read and blurred off the main thread.
#[derive(Clone)]
pub struct Surroundings {
    /// Each view twice side by side, lightly blurred on the left for glossy
    /// surfaces and broadly on the right for semi-gloss ones.
    pub image: Image,
    /// How much of the picture a missed reflection takes.
    pub strength: f32,
    /// The sphere's centre in Bevy space and its radius (0 for infinitely
    /// far).
    pub sphere: Vec4,
}

/// The surroundings of the area that is drawn, for the reflection pass.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct AreaSurroundings {
    pub image: Option<Handle<Image>>,
    pub strength: f32,
    pub sphere: Vec4,
}

pub struct SurroundingsPlugin;

impl Plugin for SurroundingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AreaSurroundings>()
            .add_plugins(ExtractResourcePlugin::<AreaSurroundings>::default())
            .add_systems(Update, show_on_scene.before(crate::pipelines::WarmupStart));
    }
}

/// Takes the loaded area's surroundings when the scene changes, and drops
/// them when no scene is loaded.
fn show_on_scene(
    scene: Option<Res<SceneContent>>,
    mut images: ResMut<Assets<Image>>,
    mut area: ResMut<AreaSurroundings>,
) {
    let Some(scene) = scene else {
        if let Some(old) = area.image.take() {
            images.remove(&old);
            *area = AreaSurroundings::default();
        }
        return;
    };
    if !scene.is_changed() {
        return;
    }
    if let Some(old) = area.image.take() {
        images.remove(&old);
    }
    *area = match &scene.0.surroundings {
        Some(surroundings) => AreaSurroundings {
            image: Some(images.add(surroundings.image.clone())),
            strength: surroundings.strength,
            sphere: surroundings.sphere,
        },
        None => AreaSurroundings::default(),
    };
}

/// The surroundings of `module`, when a mod of the profile has a picture
/// of them (`env/<module>.png`, the latest mod in the load order winning),
/// tuned by the area's look file `look`. A picture that does not read, or
/// whose height is not six times its width, is reported and left out. With
/// `env_strength` at 0 the picture is not read at all.
pub fn read(
    resolver: &vfs::resolver::Resolver,
    module: &str,
    look: Option<&toml_edit::Table>,
) -> Option<Surroundings> {
    let module = module.trim().to_ascii_lowercase();
    if module.is_empty() {
        return None;
    }
    let relative = format!("env/{module}.png");
    if strength_of(look) <= 0.0 {
        if resolver.mod_file(&relative).is_some() {
            info!("surroundings {relative}: env_strength is 0, left out");
        }
        return None;
    }
    let (name, bytes) = resolver.mod_file(&relative)?;
    decode(&format!("mod/{name}/{relative}"), bytes, look)
}

/// The surroundings in the picture `file`, which the area's remaster data
/// found (`area_data`), tuned by the area's look file `look`, as `read`
/// gives them.
pub fn read_file(
    file: &crate::level_data::ModFileRef,
    look: Option<&toml_edit::Table>,
) -> Option<Surroundings> {
    let place = file.label();
    if strength_of(look) <= 0.0 {
        info!("surroundings {place}: env_strength is 0, left out");
        return None;
    }
    decode(&place, file.read(), look)
}

/// The strength of the surroundings that the look file `look` asks for.
fn strength_of(look: Option<&toml_edit::Table>) -> f32 {
    look.and_then(|table| crate::look_file::number(table, "env_strength"))
        .unwrap_or(1.0)
        .max(0.0)
}

/// The surroundings in the picture `bytes` read from `place`, tuned by the
/// look file `look`.
fn decode(
    place: &str,
    bytes: Result<Vec<u8>, String>,
    look: Option<&toml_edit::Table>,
) -> Option<Surroundings> {
    let number = |key: &str| look.and_then(|table| crate::look_file::number(table, key));
    let vec3 = |key: &str| look.and_then(|table| crate::look_file::vec3(table, key));
    let strength = strength_of(look);
    let picture = match bytes
        .and_then(|bytes| image::load_from_memory(&bytes).map_err(|error| error.to_string()))
    {
        Ok(picture) => picture.to_rgba8(),
        Err(error) => {
            warn!("surroundings {place}: {error}");
            return None;
        }
    };
    let (width, height) = picture.dimensions();
    if width == 0 || width.checked_mul(6) != Some(height) {
        warn!("surroundings {place}: {width}x{height} is not six square views stacked");
        return None;
    }
    let blur = number("env_blur").unwrap_or(SHARP_BLUR).max(0.0);
    // Blurred views have nothing finer than a 128-texel view can hold, so
    // they are made smaller before the blur, which is then 16 times cheaper
    // to sample and 60 times quicker to make.
    let side = if blur >= 1.0 {
        width.min(128)
    } else if blur >= 0.5 {
        width.min(256)
    } else {
        width.min(MOST_SIDE)
    };
    let picture = blurred(
        &picture,
        width,
        side,
        blur * side as f32 / 100.0,
        BROAD_BLUR * side as f32 / 100.0,
    );
    let image = Image::new(
        Extent3d {
            width: side * 2,
            height: side * 6,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        picture.into_raw(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    let sphere = match (vec3("env_origin"), number("env_radius")) {
        (Some(origin), Some(radius)) => {
            (crate::scene::game_to_bevy() * Vec3::from_array(origin)).extend(radius.max(0.0))
        }
        _ => Vec4::ZERO,
    };
    info!("surroundings {place}: missed reflections take them at strength {strength}");
    Some(Surroundings {
        image,
        strength,
        sphere,
    })
}

/// Each view blurred on its own, so no view bleeds into the next, twice:
/// with `sharp` on the left and `broad` on the right (both in texels).
/// `src_side` is the side of a view of `picture`, and `dst_side` the side
/// of a view of the result. The views are shrunk and blurred in linear
/// light, so a small bright light keeps its energy as it spreads.
fn blurred(
    picture: &image::RgbaImage,
    src_side: u32,
    dst_side: u32,
    sharp: f32,
    broad: f32,
) -> image::RgbaImage {
    let picture = linear(picture);
    let mut out = image::Rgba32FImage::new(dst_side * 2, dst_side * 6);
    for face in 0..6 {
        let view =
            image::imageops::crop_imm(&picture, 0, face * src_side, src_side, src_side).to_image();
        let resized = if dst_side < src_side {
            image::imageops::resize(
                &view,
                dst_side,
                dst_side,
                image::imageops::FilterType::Triangle,
            )
        } else {
            view
        };
        for (column, sigma) in [(0, sharp), (1, broad)] {
            let soft = if sigma > 0.0 {
                image::imageops::blur(&resized, sigma)
            } else {
                resized.clone()
            };
            image::imageops::replace(
                &mut out,
                &soft,
                i64::from(column * dst_side),
                i64::from(face * dst_side),
            );
        }
    }
    srgb(&out)
}

/// `picture`'s sRGB colours in linear light. Its alpha stays as it is.
fn linear(picture: &image::RgbaImage) -> image::Rgba32FImage {
    let table: Vec<f32> = (0..=255u8)
        .map(|value| {
            let c = f32::from(value) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        })
        .collect();
    let (width, height) = picture.dimensions();
    image::Rgba32FImage::from_fn(width, height, |x, y| {
        let [r, g, b, a] = picture.get_pixel(x, y).0;
        image::Rgba([
            table[usize::from(r)],
            table[usize::from(g)],
            table[usize::from(b)],
            f32::from(a) / 255.0,
        ])
    })
}

/// `picture`'s linear colours back in sRGB.
fn srgb(picture: &image::Rgba32FImage) -> image::RgbaImage {
    let encode = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0 + 0.5) as u8
    };
    let (width, height) = picture.dimensions();
    image::RgbaImage::from_fn(width, height, |x, y| {
        let [r, g, b, a] = picture.get_pixel(x, y).0;
        image::Rgba([
            encode(r),
            encode(g),
            encode(b),
            (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        ])
    })
}
