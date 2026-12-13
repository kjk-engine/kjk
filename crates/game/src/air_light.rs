//! The light in the air, for the rain and the steam (`air_light.wesl`).
//!
//! The fog grid (`fog_grid.rs`) fills a second grid of the same 160 by 90 by
//! 64 cells. Each cell holds the light that the lamps near it shine on a drop
//! or a wisp of steam at the cell's middle. Unlike the fog's own cells, it
//! does not depend on the way to the camera or on how dense the air is.
//!
//! A drop of rain reads that grid at its own place, so a drop under a lamp
//! that is off screen lights up, and a drop in the dark between lamps stays
//! dim. The grid is drawn after the rain, so the rain reads the grid of the
//! frame before, with that frame's camera (`AirLightParams`).
//!
//! `KJK_RAIN_LIGHT` chooses where the rain takes its light from: `grid` (the
//! default) from this grid, `screen` from the frame drawn round each drop,
//! as before. Where the fog grid does not run, the rain takes the frame's
//! light in either case.

use std::sync::OnceLock;

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, ShaderType, TextureDimension, TextureFormat, TextureUsages,
};
use bevy::render::storage::ShaderBuffer;

/// The grid of light in the air (rgba16 float, 160 by 90 by 64).
pub const AIR_LIGHT: Handle<Image> = uuid_handle!("8a3f6c21-4e7b-4d95-b0a2-1c9e5f7d3b48");
/// The camera and the slicing of the grid in `AIR_LIGHT` (`AirLightParams`).
pub const AIR_LIGHT_PARAMS: Handle<ShaderBuffer> =
    uuid_handle!("9b4a7d32-5f8c-4ea6-81b3-2d0f6a8e4c59");

/// What `air_light.wesl` needs to find a place in the grid.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct AirLightParams {
    /// The view the grid was made from.
    pub view_from_world: Mat4,
    /// The projection's x scale, y scale, x offset and y offset.
    pub proj: Vec4,
    /// The grid's near and far distance, ln(far / near), and 1 when the
    /// grid holds light (0 before the fog grid's first frame and where it
    /// does not run).
    pub grid: Vec4,
}

/// The size in bytes of `AirLightParams` as the shader reads it.
pub const PARAMS_BYTES: usize = 64 + 32;

/// Where the rain takes its light from (`KJK_RAIN_LIGHT`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RainLight {
    /// The fog grid's light in the air.
    Grid,
    /// The frame drawn round each drop.
    Screen,
}

pub fn rain_light() -> RainLight {
    static MODE: OnceLock<RainLight> = OnceLock::new();
    *MODE.get_or_init(|| {
        match std::env::var("KJK_RAIN_LIGHT")
            .map(|value| value.trim().to_ascii_lowercase())
            .as_deref()
        {
            Ok("screen") => RainLight::Screen,
            _ => RainLight::Grid,
        }
    })
}

/// The empty grid, until the fog grid's first frame fills it.
fn empty_grid(size: UVec3) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: size.z,
        },
        TextureDimension::D3,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING | TextureUsages::COPY_DST;
    image.sampler = ImageSampler::linear();
    image
}

/// Puts the empty grid and its params in place, so every material that
/// binds them finds them (`fog_grid::FogGridPlugin`).
pub(crate) fn init(app: &mut App, size: UVec3) {
    let _ = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .insert(&AIR_LIGHT, empty_grid(size));
    let _ = app
        .world_mut()
        .resource_mut::<Assets<ShaderBuffer>>()
        .insert(
            &AIR_LIGHT_PARAMS,
            crate::shader_data::buffer_of(&AirLightParams::default()),
        );
}

/// The params' bytes as the shader reads them.
pub(crate) fn params_bytes(view_from_world: Mat4, proj: Vec4, grid: Vec4) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(PARAMS_BYTES);
    for f in view_from_world
        .to_cols_array()
        .into_iter()
        .chain(proj.to_array())
        .chain(grid.to_array())
    {
        bytes.extend_from_slice(&f.to_le_bytes());
    }
    bytes
}
