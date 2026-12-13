//! An area's surroundings, for the reflections that screen-space
//! reflections miss (`ssr.wesl`, `surroundings_reflection`). A reflection
//! that leaves the screen, such as a floor's seen from above pointing at the
//! sky, finds nothing on screen. With a picture of the area's surroundings it
//! takes its colour from the picture instead of from nothing.
//!
//! The picture is `env/<module>.png` in a mod of the profile
//! (`LevelData::surroundings_files`): six square views, 90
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
//! without one keeps upstream's reflections: the reflection pass is built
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
            .add_systems(Update, show_on_scene);
    }
}

/// Takes the loaded area's surroundings when the scene changes.
fn show_on_scene(
    scene: Option<Res<SceneContent>>,
    mut images: ResMut<Assets<Image>>,
    mut area: ResMut<AreaSurroundings>,
) {
    let Some(scene) = scene else { return };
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
/// of them, tuned by its look file. A picture that does not read, or whose
/// height is not six times its width, is reported and left out.
pub fn read(level_data: &crate::level_data::LevelData, module: &str) -> Option<Surroundings> {
    let module = module.trim().to_ascii_lowercase();
    if module.is_empty() {
        return None;
    }
    let file = level_data.surroundings_files.get(&module)?;
    let path = file.label();
    let picture = match file
        .read()
        .and_then(|bytes| image::load_from_memory(&bytes).map_err(|error| error.to_string()))
    {
        Ok(picture) => picture.to_rgba8(),
        Err(error) => {
            warn!("surroundings {path}: {error}");
            return None;
        }
    };
    let (width, height) = picture.dimensions();
    if height != width * 6 {
        warn!("surroundings {path}: {width}x{height} is not six square views stacked");
        return None;
    }
    let look = crate::look_file::load(level_data, &module);
    let table = look.as_ref().map(|look| look.as_table());
    let number = |key: &str| table.and_then(|table| crate::look_file::number(table, key));
    let vec3 = |key: &str| table.and_then(|table| crate::look_file::vec3(table, key));
    let blur = number("env_blur").unwrap_or(SHARP_BLUR).max(0.0);
    // Blurred views have nothing finer than a 128-texel view can hold, so
    // they are made smaller before the blur, which is then 16 times cheaper
    // to sample and 60 times quicker to make.
    let side = if blur >= 1.0 {
        width.min(128)
    } else if blur >= 0.5 {
        width.min(256)
    } else {
        width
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
    let strength = number("env_strength").unwrap_or(1.0).max(0.0);
    let sphere = match (vec3("env_origin"), number("env_radius")) {
        (Some(origin), Some(radius)) => {
            (crate::scene::game_to_bevy() * Vec3::from_array(origin)).extend(radius.max(0.0))
        }
        _ => Vec4::ZERO,
    };
    info!("surroundings {path}: missed reflections take them at strength {strength}");
    Some(Surroundings {
        image,
        strength,
        sphere,
    })
}

/// Each view blurred on its own, so no view bleeds into the next, twice:
/// with `sharp` on the left and `broad` on the right (both in texels).
/// `src_side` is the side of a view of `picture`, and `dst_side` the side
/// of a view of the result.
fn blurred(
    picture: &image::RgbaImage,
    src_side: u32,
    dst_side: u32,
    sharp: f32,
    broad: f32,
) -> image::RgbaImage {
    let mut out = image::RgbaImage::new(dst_side * 2, dst_side * 6);
    for face in 0..6 {
        let view =
            image::imageops::crop_imm(picture, 0, face * src_side, src_side, src_side).to_image();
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
    out
}
