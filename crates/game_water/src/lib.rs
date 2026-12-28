//! The water system's work above the game: the water field of each area
//! (`bake`), the liquids' colours from the original textures (`colour`),
//! the live wave field (`waves`, `render`) and the falls (`fall`).
//!
//! The system runs only in an area whose mods give it water files
//! (`kjk_game::water_files`), and only under Enhanced lighting. In any other
//! area the field stays empty (`kjk_game::water_field::insert_empty`), no
//! pass runs, and the main shader draws water as before.
//!
//! Two builders run while an area loads, off the main thread. `"water
//! field"` makes the area's `WaterField`, which the rendering hub and the
//! falls read from the scene's builds. `"water waves"` makes the sea's
//! starting spectrum (`waves::Spectrum`). When the scene is drawn, the
//! plugin puts the field's images and numbers in place
//! (`kjk_game::water_field`), and the wave passes run every frame.

// `SHADERS` checks the waves' shader for the look-dev build's spare slots
// while this crate compiles.
#![allow(long_running_const_eval)]

use std::any::Any;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::render::extract_resource::ExtractResourcePlugin;
use bevy::render::renderer::{RenderGraph, RenderGraphSystems};
use bevy::render::storage::ShaderBuffer;
use bevy::render::{RenderApp, RenderStartup};

use kjk_game::area_builds::AreaBuilder;
use kjk_game::scene::{PrimaryScene, primary_scene_changed};
use kjk_game::viewer::LoadedScene;
use kjk_game::water_field::{
    WATER_FIELD, WATER_FIELD_COARSE, WATER_PARAMS, WATER_WAVES, WAVE_BANDS, WAVE_SIZE, WaterField,
};
use kjk_game::water_files::Role;

pub mod bake;
mod bake_store;
pub mod colour;
pub mod fall;
mod fumes;
mod render;
mod spray;
pub mod waves;

pub const SHADERS: &[kjk_game::shader_checks::SystemShader] = &[kjk_game::system_shader!(
    "water_waves.wesl",
    clamped = ["start[", "wave_numbers[", "fields["]
)];

pub const SYSTEM: kjk_game::systems::SystemCrate = kjk_game::systems::SystemCrate {
    name: "water",
    plugin: |app| {
        app.add_plugins(WaterPlugin);
    },
    shaders: SHADERS,
    area_builders: &[
        AreaBuilder {
            name: "water field",
            after: &[],
            build: build_field,
        },
        AreaBuilder {
            name: "water waves",
            after: &[],
            build: build_waves,
        },
    ],
    vertex_attributes: &[],
    probes: PROBES,
};

#[cfg(feature = "probes")]
const PROBES: &[kjk_game::systems::ProbeGroup] = &[];
#[cfg(not(feature = "probes"))]
const PROBES: &[kjk_game::systems::ProbeGroup] = &[];

/// Whether the area's water files give the system something to draw: an
/// area file, or a body's or a fall's role for a texture of one of the
/// area's meshes. A fall alone gives the field the ground it keeps wet.
fn has_water(scene: &LoadedScene, files: &kjk_game::water_files::WaterFiles) -> bool {
    files.has_area_file
        || scene.models.iter().any(|placed| {
            placed.ir.meshes.iter().any(|mesh| {
                mesh.texture.as_deref().is_some_and(|t| {
                    files
                        .role_of(t)
                        .is_some_and(|role| role.is_body() || role == Role::Fall)
                })
            })
        })
}

fn build_field(scene: &LoadedScene, _: vfs::Game) -> Option<Arc<dyn Any + Send + Sync>> {
    let files = scene.area_data.water()?;
    if !has_water(scene, &files) {
        return None;
    }
    let started = std::time::Instant::now();
    let field = bake::bake(scene, &files)?;
    info!(
        "water field: {} baked in {} ms",
        scene.name,
        started.elapsed().as_millis()
    );
    let field: Arc<dyn Any + Send + Sync> = Arc::new(field);
    Some(field)
}

fn build_waves(scene: &LoadedScene, _: vfs::Game) -> Option<Arc<dyn Any + Send + Sync>> {
    let files = scene.area_data.water()?;
    if !has_water(scene, &files) {
        return None;
    }
    let spectrum: Arc<dyn Any + Send + Sync> = waves::spectrum(&files.sea);
    Some(spectrum)
}

struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        let waves = waves_image();
        let _ = app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .insert(&WATER_WAVES, waves);
        app.init_resource::<render::WavesFrame>()
            .init_resource::<kjk_game::water_field::WaterLive>()
            .init_resource::<kjk_game::gpu_particles::Emitters>()
            .add_plugins(ExtractResourcePlugin::<render::WavesFrame>::default())
            .add_plugins(ExtractResourcePlugin::<kjk_game::water_field::WaterLive>::default())
            .add_systems(
                Update,
                (
                    load.run_if(primary_scene_changed),
                    tick,
                    spray::place,
                    fumes::place,
                )
                    .chain(),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, render::init)
            .add_systems(
                RenderGraph,
                render::run
                    .in_set(RenderGraphSystems::Render)
                    .before(bevy::core_pipeline::schedule::camera_driver),
            );
    }
}

/// The waves' image: one layer per band, with every mip level, written by
/// the passes and read by the main shader.
fn waves_image() -> Image {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
    let levels = WAVE_SIZE.ilog2() + 1;
    let bytes: usize = (0..levels)
        .map(|level| ((WAVE_SIZE >> level).max(1) as usize).pow(2) * 8)
        .sum::<usize>()
        * WAVE_BANDS;
    let mut image = Image::new_uninit(
        Extent3d {
            width: WAVE_SIZE,
            height: WAVE_SIZE,
            depth_or_array_layers: WAVE_BANDS as u32,
        },
        TextureDimension::D2,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(vec![0; bytes]);
    image.texture_descriptor.mip_level_count = levels;
    image.texture_descriptor.usage |= TextureUsages::STORAGE_BINDING;
    image.sampler = kjk_game::water_field::waves_sampler();
    image
}

/// Puts the drawn area's field in place, or the empty one.
fn load(
    primary: PrimaryScene,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut frame: ResMut<render::WavesFrame>,
) {
    let Some(scene) = primary.get() else { return };
    let builds = &scene.builds;
    match builds.get::<WaterField>() {
        Some(field) => {
            let _ = images.insert(&WATER_FIELD, field.fine.clone());
            let _ = images.insert(&WATER_FIELD_COARSE, field.coarse.clone());
            let _ = buffers.insert(
                &WATER_PARAMS,
                kjk_game::shader_data::buffer_of(&field.params),
            );
        }
        None => kjk_game::water_field::insert_empty(&mut images, &mut buffers),
    }
    let spectrum = builds.shared::<waves::Spectrum>();
    if spectrum.is_some() || frame.spectrum.is_some() {
        frame.generation = frame.generation.wrapping_add(1);
    }
    frame.spectrum = spectrum;
}

/// The waves' clock, and whether they run this frame.
fn tick(
    time: Res<Time>,
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    primary: PrimaryScene,
    mut frame: ResMut<render::WavesFrame>,
    mut live: ResMut<kjk_game::water_field::WaterLive>,
) {
    frame.clock =
        kjk_game::render_options::shader_clock().unwrap_or_else(|| time.elapsed_secs_wrapped());
    let field = primary
        .get()
        .is_some_and(|scene| scene.builds.get::<WaterField>().is_some());
    let enhanced = lighting.is_some_and(|mode| mode.enhanced());
    if live.0 != (enhanced && field) {
        live.0 = enhanced && field;
    }
    if !enhanced && frame.spectrum.is_some() {
        frame.spectrum = None;
    } else if enhanced
        && frame.spectrum.is_none()
        && let Some(scene) = primary.get()
        && let Some(spectrum) = scene.builds.shared::<waves::Spectrum>()
    {
        frame.spectrum = Some(spectrum);
    }
}
