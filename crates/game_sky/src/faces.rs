//! Makes the faces of the bodies that are only seen (`surface.rs`) in the
//! background, one layer of a picture for each, when the shown sky asks for
//! other faces than the ones there are.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use kjk_game::sky_file::Sky;
use kjk_game::sky_now::SkyNow;

use crate::surface::{Surface, add_smaller, face};

/// An even face, which a body has until its own is made.
pub const BLANK: Handle<Image> = uuid_handle!("0d6a3f52-7c1e-4b0b-8a45-2f9e61c7d3b8");

/// The picture that the box reads.
#[derive(Resource)]
pub struct Faces(pub Handle<Image>);

/// The faces of one sky, and how wide each is.
#[derive(Clone, Default, PartialEq)]
struct Asked {
    surfaces: Vec<Surface>,
    size: usize,
}

#[derive(Default)]
struct Work {
    made: Asked,
    making: Option<(Asked, Task<Image>)>,
}

pub fn add(app: &mut App) {
    let _ = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .insert(&BLANK, picture(vec![128, 128, 128, 0], 1, 1, 1));
    app.insert_resource(Faces(BLANK))
        .add_systems(Update, make.before(crate::follow));
}

fn picture(data: Vec<u8>, size: u32, layers: u32, levels: u32) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: layers,
        },
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
    // One layer alone would make a view that is no array.
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

fn asked(sky: &Sky) -> Asked {
    let widest = (sky.bodies.iter()).fold(0.0, |widest: f64, body| widest.max(body.size_deg));
    Asked {
        surfaces: (sky.bodies.iter())
            .map(|body| Surface {
                seed: body.seed as u32,
                plains: body.plains as f32,
                craters: body.craters as f32,
                relief: body.relief as f32,
                wear: body.wear as f32,
                cracks: body.cracks as f32,
            })
            .collect(),
        size: if widest >= 6.0 { 1024 } else { 512 },
    }
}

fn drawn(asked: &Asked) -> Image {
    let (mut data, mut levels) = (Vec::new(), 1);
    for surface in &asked.surfaces {
        data.extend(face(surface, asked.size));
        levels = add_smaller(&mut data, asked.size);
    }
    let layers = asked.surfaces.len() as u32;
    picture(data, asked.size as u32, layers, levels)
}

fn make(
    now: Res<SkyNow>,
    mut work: Local<Work>,
    mut faces: ResMut<Faces>,
    mut images: ResMut<Assets<Image>>,
) {
    if let Some((asked, task)) = &mut work.making {
        let Some(image) = block_on(poll_once(task)) else {
            return;
        };
        let asked = std::mem::take(asked);
        faces.0 = images.add(image);
        *work = Work {
            made: asked,
            making: None,
        };
    }
    let Some(sky) = now.calculated().filter(|sky| !sky.bodies.is_empty()) else {
        return;
    };
    let asked = asked(sky);
    if asked != work.made {
        let task = asked.clone();
        let task = AsyncComputeTaskPool::get().spawn(async move { drawn(&task) });
        work.making = Some((asked, task));
    }
}
