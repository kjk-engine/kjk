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
//! The values are the frame's stored ones, as the screen holds them.
//!
//! An area with no picture keeps the old behaviour: a missed reflection adds
//! nothing. `env_strength` in the area's look file scales the picture's
//! share (1 when unset).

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

/// The loaded picture of the current area, and how much of it a missed
/// reflection takes.
#[derive(Resource, ExtractResource, Clone, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct AreaEnvMap {
    pub image: Option<Handle<Image>>,
    pub strength: f32,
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
    let image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        picture.into_raw(),
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    let strength = crate::remaster::load_look(&module)
        .and_then(|look| look.env_strength)
        .unwrap_or(1.0);
    info!(
        "KJK_REMASTER: {} lights missed reflections (strength {strength})",
        path.display()
    );
    *env = AreaEnvMap {
        image: Some(images.add(image)),
        strength,
    };
}
