//! The depth pyramid that the reflections march through (`hiz.wesl`,
//! `ssr_march.wesl`). Each texel holds the nearest depth of the part of the
//! frame it covers, so a ray skips at once every part of the frame that
//! lies wholly behind it.
//!
//! The pyramid is one image of a fixed size (`HIZ`), whose first level
//! covers the main pass's viewport whatever its resolution. Every material
//! binds it, as it binds the water field, and see-through water reads it in
//! the transparent pass. It is made again each frame after the opaque pass,
//! for each view that draws screen-space reflections (`SsrEnabled`), from
//! the depth prepass.

use std::collections::HashMap;
use std::num::NonZero;

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::core_3d::main_opaque_pass_3d;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    texture_2d, texture_depth_2d, texture_storage_2d, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferUsages, CachedComputePipelineId, ComputePassDescriptor,
    ComputePipelineDescriptor, Extent3d, PipelineCache, ShaderStages, StorageTextureAccess,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureView,
    TextureViewDescriptor, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, RetainedViewEntity};
use bevy::render::{RenderApp, RenderStartup};
use bevy::shader::ShaderDefVal;

use kjk_game::detail_normals::MainOpaquePass;
use kjk_game::passes::{SsrEnabled, SsrPass};

const SHADER: Handle<Shader> = crate::shaders::HIZ.handle();

/// The pyramid.
pub const HIZ: Handle<Image> = uuid_handle!("7e3b1c94-5a2d-4f08-9c61-2b8d4e0f7a15");

/// The first level's size in texels. It has the shape of a 16 by 9 frame,
/// and each texel covers 1.25 pixels of a 1280 by 720 frame.
const FIRST: UVec2 = UVec2::new(1024, 576);

/// How many levels it has, down to 16 by 9 texels.
const LEVELS: u32 = 7;

/// The pyramid as the main world first holds it, with no texels yet.
pub fn image() -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: FIRST.x,
            height: FIRST.y,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        TextureFormat::R32Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = LEVELS;
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING | TextureUsages::COPY_DST;
    image
}

pub struct HizPlugin;

impl Plugin for HizPlugin {
    fn build(&self, app: &mut App) {
        crate::shaders::HIZ.load(app);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app.add_systems(RenderStartup, init).add_systems(
            Core3d,
            make.in_set(Core3dSystems::MainPass)
                .after(main_opaque_pass_3d)
                .after(MainOpaquePass)
                .before(SsrPass),
        );
    }
}

#[derive(Resource)]
struct Pipelines {
    first_layout: BindGroupLayoutDescriptor,
    down_layout: BindGroupLayoutDescriptor,
    first: CachedComputePipelineId,
    down: CachedComputePipelineId,
}

/// The size of the first level's uniform: the viewport.
const PARAMS_BYTES: u64 = 16;

fn init(mut commands: Commands, cache: Res<PipelineCache>) {
    let first_layout = BindGroupLayoutDescriptor::new(
        "hiz_first",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                texture_depth_2d(),
                texture_storage_2d(TextureFormat::R32Float, StorageTextureAccess::WriteOnly),
                uniform_buffer_sized(false, NonZero::new(PARAMS_BYTES)),
            ),
        ),
    );
    let down_layout = BindGroupLayoutDescriptor::new(
        "hiz_down",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_storage_2d(TextureFormat::R32Float, StorageTextureAccess::WriteOnly),
            ),
        ),
    );
    let first = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("hiz_first".into()),
        layout: vec![first_layout.clone()],
        shader: SHADER,
        shader_defs: vec![ShaderDefVal::from("HIZ_FIRST")],
        entry_point: Some("first".into()),
        ..default()
    });
    let down = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("hiz_down".into()),
        layout: vec![down_layout.clone()],
        shader: SHADER,
        shader_defs: Vec::new(),
        entry_point: Some("down".into()),
        ..default()
    });
    commands.insert_resource(Pipelines {
        first_layout,
        down_layout,
        first,
        down,
    });
}

/// One view of each level of the pyramid's texture on the card.
struct Levels {
    texture: TextureViewId,
    views: Vec<TextureView>,
}

#[derive(Default)]
struct Held {
    levels: Option<Levels>,
    params: HashMap<RetainedViewEntity, Buffer>,
}

type HizView = (
    &'static ExtractedView,
    &'static ExtractedCamera,
    &'static ViewPrepassTextures,
    Option<&'static MainPassResolutionOverride>,
);

#[allow(clippy::too_many_arguments)]
fn make(
    view: ViewQuery<HizView, With<SsrEnabled>>,
    pipelines: Option<Res<Pipelines>>,
    cache: Res<PipelineCache>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    gpu_images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut held: Local<Held>,
    mut ctx: RenderContext,
) {
    let (extracted, camera, prepass, resolution) = view.into_inner();
    let (Some(pipelines), Some(depth), Some(pyramid)) =
        (pipelines, prepass.depth.as_ref(), gpu_images.get(&HIZ))
    else {
        return;
    };
    let (Some(first), Some(down)) = (
        compiled.compute(&cache, pipelines.first),
        compiled.compute(&cache, pipelines.down),
    ) else {
        return;
    };
    if held
        .levels
        .as_ref()
        .is_none_or(|levels| levels.texture != pyramid.texture_view.id())
    {
        let views = (0..LEVELS)
            .map(|level| {
                pyramid.texture.create_view(&TextureViewDescriptor {
                    label: Some("hiz_level"),
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..default()
                })
            })
            .collect();
        held.levels = Some(Levels {
            texture: pyramid.texture_view.id(),
            views,
        });
    }
    let depth_size = depth.texture.texture.size();
    let viewport = match Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution)
    {
        Some(vp) => Vec4::new(
            vp.physical_position.x as f32,
            vp.physical_position.y as f32,
            vp.physical_size.x as f32,
            vp.physical_size.y as f32,
        ),
        None => Vec4::new(0.0, 0.0, depth_size.width as f32, depth_size.height as f32),
    };
    let params = held
        .params
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| {
            device.create_buffer(&BufferDescriptor {
                label: Some("hiz_params"),
                size: PARAMS_BYTES,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        })
        .clone();
    let mut bytes = [0u8; PARAMS_BYTES as usize];
    for (at, value) in viewport.to_array().into_iter().enumerate() {
        bytes[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    queue.write_buffer(&params, 0, &bytes);
    let Some(levels) = held.levels.as_ref() else {
        return;
    };
    let first_group = device.create_bind_group(
        "hiz_first",
        &cache.get_bind_group_layout(&pipelines.first_layout),
        &BindGroupEntries::sequential((
            &depth.texture.default_view,
            &levels.views[0],
            params.as_entire_binding(),
        )),
    );
    let down_groups: Vec<_> = (1..LEVELS as usize)
        .map(|level| {
            device.create_bind_group(
                "hiz_down",
                &cache.get_bind_group_layout(&pipelines.down_layout),
                &BindGroupEntries::sequential((&levels.views[level - 1], &levels.views[level])),
            )
        })
        .collect();
    let mut pass = ctx
        .command_encoder()
        .begin_compute_pass(&ComputePassDescriptor {
            label: Some("hiz"),
            timestamp_writes: None,
        });
    pass.set_pipeline(first);
    pass.set_bind_group(0, &first_group, &[]);
    pass.dispatch_workgroups(FIRST.x.div_ceil(8), FIRST.y.div_ceil(8), 1);
    pass.set_pipeline(down);
    for (at, group) in down_groups.iter().enumerate() {
        let size = FIRST >> (at as u32 + 1);
        pass.set_bind_group(0, group, &[]);
        pass.dispatch_workgroups(size.x.max(1).div_ceil(8), size.y.max(1).div_ceil(8), 1);
    }
}
