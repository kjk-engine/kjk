//! The glare around what is brighter than white (`glare.wesl`): the bright
//! light of the picture, blurred through a row of ever smaller pictures.

use bevy::core_pipeline::FullscreenShader;
use bevy::prelude::*;
use bevy::render::render_resource::binding_types::{
    sampler, storage_buffer_read_only_sized, texture_2d, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BindingResource,
    BlendComponent, BlendFactor, BlendOperation, BlendState, CachedRenderPipelineId,
    ColorTargetState, ColorWrites, CommandEncoder, Extent3d, FilterMode, FragmentState, LoadOp,
    Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
    StoreOp, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages,
    TextureView, TextureViewDescriptor,
};
use bevy::render::renderer::RenderDevice;
use kjk_game::pipelines::Compiled;

use crate::pass::{EyesParams, USED_BYTES};

const FORMAT: TextureFormat = TextureFormat::Rg11b10Ufloat;
/// The smallest picture is about this high, in pixels.
const SMALLEST: u32 = 6;

/// One camera's row of pictures, the largest first.
pub(crate) struct Row {
    of: UVec2,
    pub(crate) levels: Vec<TextureView>,
}

impl Row {
    /// The row for a picture of `size`, made again when the size changed.
    pub(crate) fn fit(row: &mut Option<Row>, device: &RenderDevice, size: UVec2) {
        if row.as_ref().is_some_and(|row| row.of == size) {
            return;
        }
        let mut levels = Vec::new();
        let mut now = (size / 2).max(UVec2::ONE);
        loop {
            let texture = device.create_texture(&TextureDescriptor {
                label: Some("eyes_glare"),
                size: Extent3d {
                    width: now.x,
                    height: now.y,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: FORMAT,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            levels.push(texture.create_view(&TextureViewDescriptor::default()));
            if now.min_element() / 2 < SMALLEST {
                break;
            }
            now /= 2;
        }
        *row = Some(Row { of: size, levels });
    }
}

pub(crate) struct Glare {
    layout: BindGroupLayoutDescriptor,
    pub(crate) smooth: Sampler,
    gather: CachedRenderPipelineId,
    shrink: CachedRenderPipelineId,
    spread: CachedRenderPipelineId,
}

/// The three pipelines, once all are compiled.
pub(crate) struct Ready<'a> {
    gather: &'a RenderPipeline,
    shrink: &'a RenderPipeline,
    spread: &'a RenderPipeline,
}

impl Glare {
    pub(crate) fn new(
        device: &RenderDevice,
        cache: &PipelineCache,
        fullscreen: &FullscreenShader,
    ) -> Glare {
        let layout = BindGroupLayoutDescriptor::new(
            "eyes_glare",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    uniform_buffer::<EyesParams>(false),
                    texture_2d(TextureSampleType::Float { filterable: true }),
                    storage_buffer_read_only_sized(false, std::num::NonZeroU64::new(USED_BYTES)),
                    sampler(SamplerBindingType::Filtering),
                ),
            ),
        );
        let add = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let queue = |entry: &'static str, blend: Option<BlendState>| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some(format!("eyes_{entry}").into()),
                layout: vec![layout.clone()],
                vertex: fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    shader: crate::SHADERS[1].handle(),
                    entry_point: Some(entry.into()),
                    targets: vec![Some(ColorTargetState {
                        format: FORMAT,
                        blend,
                        write_mask: ColorWrites::ALL,
                    })],
                    ..default()
                }),
                ..default()
            })
        };
        Glare {
            gather: queue("gather", None),
            shrink: queue("shrink", None),
            spread: queue(
                "spread",
                Some(BlendState {
                    color: add,
                    alpha: add,
                }),
            ),
            smooth: device.create_sampler(&SamplerDescriptor {
                label: Some("eyes_glare"),
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                ..default()
            }),
            layout,
        }
    }

    pub(crate) fn ready<'a>(
        &self,
        compiled: &Compiled,
        cache: &'a PipelineCache,
    ) -> Option<Ready<'a>> {
        Some(Ready {
            gather: compiled.render(cache, self.gather)?,
            shrink: compiled.render(cache, self.shrink)?,
            spread: compiled.render(cache, self.spread)?,
        })
    }

    /// Fills the row's first picture with the glare of `picture`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &self,
        ready: &Ready,
        device: &RenderDevice,
        cache: &PipelineCache,
        encoder: &mut CommandEncoder,
        params: &BindingResource,
        used: &BindingResource,
        picture: &TextureView,
        levels: &[TextureView],
    ) {
        let mut step = |pipeline: &RenderPipeline, from: &TextureView, to: &TextureView, add| {
            let group = device.create_bind_group(
                "eyes_glare",
                &cache.get_bind_group_layout(&self.layout),
                &BindGroupEntries::sequential((params.clone(), from, used.clone(), &self.smooth)),
            );
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("eyes_glare"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: to,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: if add {
                            LoadOp::Load
                        } else {
                            LoadOp::Clear(LinearRgba::BLACK.into())
                        },
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        };
        step(ready.gather, picture, &levels[0], false);
        for pair in levels.windows(2) {
            step(ready.shrink, &pair[0], &pair[1], false);
        }
        for pair in levels.windows(2).rev() {
            step(ready.spread, &pair[1], &pair[0], true);
        }
    }
}
