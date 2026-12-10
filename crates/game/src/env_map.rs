//! The area's surroundings, for reflections that screen-space reflections
//! miss (`ssr.wesl`'s `env_reflection`). A reflection that leaves the screen,
//! such as a puddle's seen from above pointing at the sky, finds nothing on
//! screen. It takes its colour from this picture instead of from nothing.
//!
//! The picture is `<KJK_REMASTER>/env/<module>.png`: six square views, 90
//! degrees wide, taken from one point of the area and stacked top to bottom
//! in the order of `FACES`, shot with the game's own `camera` and
//! `screenshot` commands with the interface hidden. Each view is the one
//! `scene::camera_transform` makes for its yaw and pitch, so the shader
//! finds a direction's texel with the same forward, right and up vectors.
//! The values are the screen's sRGB ones; the texture decodes them to
//! linear light, as the scene's colours are.
//!
//! An area with no picture keeps the old behaviour: a missed reflection adds
//! nothing. `env_strength` in the area's look file scales the picture's
//! share (1 when unset). The picture's nearby floodlights and walls would
//! land in the wrong place if it counted as infinitely far, so with
//! `env_origin` (where it was shot) and `env_radius` a reflection is read
//! where its ray leaves a sphere of that radius around the origin. The views
//! are blurred when they load (`env_blur`).

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResource;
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

/// The loaded picture of the current area, and how much of it a missed
/// reflection takes.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct AreaEnvMap {
    pub image: Option<Handle<Image>>,
    pub strength: f32,
    /// The sphere's centre in Bevy space and its radius (0 for infinitely far).
    pub sphere: Vec4,
}

/// Loads the area's picture when the scene changes.
pub(crate) fn load_on_scene(
    scene: Option<Res<SceneContent>>,
    mut images: ResMut<Assets<Image>>,
    mut env: ResMut<AreaEnvMap>,
) {
    let Some(scene) = scene else { return };
    if !scene.is_changed() {
        return;
    }
    let module = crate::warmup::module_of(&scene.0.name);
    *env = AreaEnvMap::default();
    let Some(root) = crate::remaster::root() else {
        return;
    };
    let path = root
        .join("env")
        .join(format!("{}.png", module.trim().to_ascii_lowercase()));
    if !path.exists() {
        return;
    }
    let picture = match image::open(&path) {
        Ok(picture) => picture.to_rgba8(),
        Err(error) => {
            warn!("KJK_REMASTER: {}: {error}", path.display());
            return;
        }
    };
    let (width, height) = picture.dimensions();
    if height != width * 6 {
        warn!(
            "KJK_REMASTER: {}: {width}x{height} is not six square views stacked",
            path.display()
        );
        return;
    }
    let look = crate::remaster::load_look(&module);
    let blur = look.as_ref().and_then(|look| look.env_blur).unwrap_or(1.5);
    let picture = blurred(&picture, width, blur * width as f32 / 100.0, BROAD_BLUR * width as f32 / 100.0);
    let image = Image::new(
        Extent3d {
            width: width * 2,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        picture.into_raw(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    let strength = look
        .as_ref()
        .and_then(|look| look.env_strength)
        .unwrap_or(1.0);
    let sphere = match look
        .as_ref()
        .and_then(|look| look.env_origin.zip(look.env_radius))
    {
        Some((origin, radius)) => {
            (crate::scene::game_to_bevy() * Vec3::from_array(origin)).extend(radius.max(0.0))
        }
        None => Vec4::ZERO,
    };
    info!(
        "KJK_REMASTER: {} lights missed reflections (strength {strength})",
        path.display()
    );
    *env = AreaEnvMap {
        image: Some(images.add(image)),
        strength,
        sphere,
    };
}

/// Each view blurred on its own, so no view bleeds into the next, twice:
/// lightly on the left for glossy surfaces and broadly on the right for
/// semi-gloss ones, which reflect a wide, dim cone of the surroundings.
/// Puddles and wet paint reflect the surroundings softly, and a sharp nearby
/// shape (a floodlight bank, the hull) cut by a puddle's edge reads as a
/// blotch.
fn blurred(picture: &image::RgbaImage, side: u32, sharp: f32, broad: f32) -> image::RgbaImage {
    let mut out = image::RgbaImage::new(side * 2, side * 6);
    for face in 0..6 {
        let view = image::imageops::crop_imm(picture, 0, face * side, side, side).to_image();
        for (column, sigma) in [(0, sharp), (1, broad)] {
            let soft = if sigma > 0.0 {
                image::imageops::blur(&view, sigma)
            } else {
                view.clone()
            };
            image::imageops::replace(&mut out, &soft, i64::from(column * side), i64::from(face * side));
        }
    }
    out
}
