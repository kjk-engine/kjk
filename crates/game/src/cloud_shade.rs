//! The shade of the clouds on the land (`docs/SKY.md`): a map around the
//! render space's middle that holds what the clouds let through of each sun.
//! `game_sky` makes it while an area draws clouds. The rooms, the placeables
//! and the people read it in `odyssey_bindings.wesl`, and the plants in
//! `grass.wesl`.
//!
//! Only an area whose sky file has clouds that shade the land has the code for
//! it in its shaders (`light_mode::cloud_shade_in_shaders`).

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};

/// The map. x and y are what is let through of the first and the second sun.
pub const CLOUD_SHADE: Handle<Image> = uuid_handle!("3f81d5b2-c6e4-4970-a1d3-6e0b92c7f458");

/// How wide it is in metres, and in texels of 16 m. The shaders have the
/// first number too.
pub const LAND_M: f32 = 4096.0;
pub const SIZE: u32 = 256;

/// The map as the main world first holds it, with no texels yet.
pub fn image() -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING | TextureUsages::COPY_DST;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}
