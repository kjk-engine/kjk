//! The soft reflections of satin surfaces (`ssr_soft.wesl`).
//!
//! The reflection pass (`ssr`) sends one ray for each pixel. On a satin
//! surface that ray goes in a new direction every frame, and a lamp is met
//! by few of them. In a view that blends its frames, `ssr.wesl` therefore
//! traces into a target of its own at the size of the view. A first pass
//! here averages the satin reflections over the frames, and a second one
//! blurs them over their neighbours and lays all reflections over the frame.
//! Water, puddles and sharp mirrors go through as they were traced.
//!
//! `KJK_SSR_SOFT=off` traces straight into the frame, as a view that does
//! not blend its frames always does.

use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::core_pipeline::FullscreenShader;
use bevy::core_pipeline::prepass::PreviousViewData;
use bevy::prelude::*;
use bevy::render::render_resource::binding_types::{
    texture_2d, texture_depth_2d, uniform_buffer, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
    BindingResource, Buffer, BufferId, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    CommandEncoder, Extent3d, FragmentState, LoadOp, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    ShaderStages, StoreOp, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType,
    TextureUsages, TextureView, TextureViewDescriptor, TextureViewId,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::view::ViewUniform;
use bevy::shader::ShaderDefVal;

const SHADER: Handle<Shader> = crate::shaders::SSR_SOFT.handle();

/// What the trace writes: the reflection apart from the frame, and what is
/// known of its ray and its surface.
pub(crate) const TRACED: TextureFormat = TextureFormat::Rgba16Float;
pub(crate) const FACTS: TextureFormat = TextureFormat::Rgb10a2Unorm;
const LIGHT: TextureFormat = TextureFormat::Rgba16Float;
const SURFACE: TextureFormat = TextureFormat::Rg32Uint;

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED
        .get_or_init(|| std::env::var("KJK_SSR_SOFT").map_or(true, |value| value.trim() != "off"))
}

pub(crate) struct SoftPipelines {
    accumulate_layout: BindGroupLayoutDescriptor,
    resolve_layout: BindGroupLayoutDescriptor,
    accumulate: Option<CachedRenderPipelineId>,
    resolve: HashMap<TextureFormat, CachedRenderPipelineId>,
}

impl SoftPipelines {
    /// `params` is the size of `ssr`'s parameters in their buffer.
    pub(crate) fn new(params: u64) -> Self {
        let float = || texture_2d(TextureSampleType::Float { filterable: false });
        let params = std::num::NonZero::new(params);
        let accumulate_layout = BindGroupLayoutDescriptor::new(
            "ssr_soft_accumulate",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    float(),
                    float(),
                    float(),
                    texture_2d(TextureSampleType::Uint),
                    texture_depth_2d(),
                    float(),
                    float(),
                    float(),
                    uniform_buffer::<ViewUniform>(true),
                    uniform_buffer::<PreviousViewData>(true),
                    uniform_buffer_sized(false, params),
                ),
            ),
        );
        let resolve_layout = BindGroupLayoutDescriptor::new(
            "ssr_soft_resolve",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    float(),
                    float(),
                    float(),
                    float(),
                    texture_2d(TextureSampleType::Uint),
                    uniform_buffer::<ViewUniform>(true),
                    uniform_buffer_sized(false, params),
                ),
            ),
        );
        Self {
            accumulate_layout,
            resolve_layout,
            accumulate: None,
            resolve: HashMap::new(),
        }
    }

    /// The two pipelines for a view of `format`, queued the first time.
    pub(crate) fn queue(
        &mut self,
        cache: &PipelineCache,
        fullscreen: &FullscreenShader,
        format: TextureFormat,
    ) -> (CachedRenderPipelineId, CachedRenderPipelineId) {
        let queue = |name: &'static str,
                     def: &'static str,
                     layout: &BindGroupLayoutDescriptor,
                     formats: &[TextureFormat]| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some(format!("ssr_soft_{name}").into()),
                layout: vec![layout.clone()],
                vertex: fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    constants: Vec::new(),
                    shader: SHADER,
                    shader_defs: vec![ShaderDefVal::from(def)],
                    entry_point: Some(name.into()),
                    targets: formats.iter().map(|format| target(*format)).collect(),
                }),
                ..default()
            })
        };
        let accumulate = *self.accumulate.get_or_insert_with(|| {
            queue(
                "accumulate",
                "SSR_SOFT_ACCUMULATE",
                &self.accumulate_layout,
                &[LIGHT, SURFACE],
            )
        });
        let resolve = *self.resolve.entry(format).or_insert_with(|| {
            queue(
                "resolve",
                "SSR_SOFT_RESOLVE",
                &self.resolve_layout,
                &[format],
            )
        });
        (accumulate, resolve)
    }
}

pub(crate) fn target(format: TextureFormat) -> Option<ColorTargetState> {
    Some(ColorTargetState {
        format,
        blend: None,
        write_mask: ColorWrites::ALL,
    })
}

type AccumulateKey = (usize, [TextureViewId; 4], [BufferId; 2]);
type ResolveKey = (usize, TextureViewId, BufferId);

/// A view's targets. The averages and their surfaces are kept twice, the
/// frame before's and this one's, which swap every frame.
pub(crate) struct SoftTargets {
    size: UVec2,
    traced: TextureView,
    facts: TextureView,
    light: [TextureView; 2],
    surface: [TextureView; 2],
    drawn: u32,
    accumulate_groups: Vec<(AccumulateKey, BindGroup)>,
    resolve_groups: Vec<(ResolveKey, BindGroup)>,
}

/// What the two passes read besides their own targets.
pub(crate) struct SoftInputs<'a> {
    pub scene: &'a TextureView,
    pub depth: &'a TextureView,
    pub normal: &'a TextureView,
    pub detail_normal: &'a TextureView,
    pub motion: &'a TextureView,
    pub view: (BindingResource<'a>, BufferId, u32),
    pub previous: (BindingResource<'a>, BufferId, u32),
    pub params: &'a Buffer,
}

impl SoftTargets {
    pub(crate) fn new(device: &RenderDevice, size: UVec2) -> Self {
        let make = |label: &'static str, format: TextureFormat| {
            device
                .create_texture(&TextureDescriptor {
                    label: Some(label),
                    size: Extent3d {
                        width: size.x,
                        height: size.y,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format,
                    usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&TextureViewDescriptor::default())
        };
        Self {
            size,
            traced: make("ssr_soft_traced", TRACED),
            facts: make("ssr_soft_facts", FACTS),
            light: [
                make("ssr_soft_light_a", LIGHT),
                make("ssr_soft_light_b", LIGHT),
            ],
            surface: [
                make("ssr_soft_surface_a", SURFACE),
                make("ssr_soft_surface_b", SURFACE),
            ],
            drawn: 0,
            accumulate_groups: Vec::with_capacity(4),
            resolve_groups: Vec::with_capacity(4),
        }
    }

    pub(crate) fn fits(&self, size: UVec2) -> bool {
        self.size == size
    }

    /// Whether these hold the average of the frame before `frame`.
    pub(crate) fn follows(&self, frame: u32) -> bool {
        self.drawn != 0 && self.drawn == frame.wrapping_sub(1)
    }

    /// The trace's two targets.
    pub(crate) fn trace_targets(&self) -> [&TextureView; 2] {
        [&self.traced, &self.facts]
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        device: &RenderDevice,
        cache: &PipelineCache,
        pipelines: &SoftPipelines,
        (accumulate, resolve): (&RenderPipeline, &RenderPipeline),
        inputs: SoftInputs,
        frame: u32,
        destination: &TextureView,
        encoder: &mut CommandEncoder,
    ) {
        let now = (frame & 1) as usize;
        let old = now ^ 1;
        self.drawn = frame;
        let (view, view_id, view_offset) = inputs.view;
        let (previous, previous_id, previous_offset) = inputs.previous;

        let key = (
            now,
            [
                inputs.depth,
                inputs.normal,
                inputs.detail_normal,
                inputs.motion,
            ]
            .map(|view| view.id()),
            [view_id, previous_id],
        );
        let accumulate_group = cached(&mut self.accumulate_groups, key, || {
            device.create_bind_group(
                "ssr_soft_accumulate",
                &cache.get_bind_group_layout(&pipelines.accumulate_layout),
                &BindGroupEntries::sequential((
                    &self.traced,
                    &self.facts,
                    &self.light[old],
                    &self.surface[old],
                    inputs.depth,
                    inputs.normal,
                    inputs.detail_normal,
                    inputs.motion,
                    view.clone(),
                    previous,
                    inputs.params.as_entire_binding(),
                )),
            )
        });
        draw_over(
            encoder,
            "ssr_soft_accumulate",
            &[&self.light[now], &self.surface[now]],
            accumulate,
            &[(accumulate_group, &[view_offset, previous_offset])],
        );

        let key = (now, inputs.scene.id(), view_id);
        let resolve_group = cached(&mut self.resolve_groups, key, || {
            device.create_bind_group(
                "ssr_soft_resolve",
                &cache.get_bind_group_layout(&pipelines.resolve_layout),
                &BindGroupEntries::sequential((
                    inputs.scene,
                    &self.traced,
                    &self.facts,
                    &self.light[now],
                    &self.surface[now],
                    view,
                    inputs.params.as_entire_binding(),
                )),
            )
        });
        draw_over(
            encoder,
            "ssr_soft_resolve",
            &[destination],
            resolve,
            &[(resolve_group, &[view_offset])],
        );
    }
}

/// The bind group kept under `key`, made when there is none. The four used
/// last are kept.
fn cached<K: PartialEq>(
    groups: &mut Vec<(K, BindGroup)>,
    key: K,
    make: impl FnOnce() -> BindGroup,
) -> &BindGroup {
    if let Some(at) = groups.iter().position(|(kept, _)| *kept == key) {
        let last = groups.len() - 1;
        groups.swap(at, last);
    } else {
        if groups.len() >= 4 {
            groups.remove(0);
        }
        groups.push((key, make()));
    }
    &groups[groups.len() - 1].1
}

/// Draws `pipeline` over the whole of `targets`.
pub(crate) fn draw_over(
    encoder: &mut CommandEncoder,
    label: &str,
    targets: &[&TextureView],
    pipeline: &RenderPipeline,
    groups: &[(&BindGroup, &[u32])],
) {
    let attachments: Vec<_> = targets
        .iter()
        .map(|view| {
            Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(LinearRgba::NONE.into()),
                    store: StoreOp::Store,
                },
            })
        })
        .collect();
    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &attachments,
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    for (index, (group, offsets)) in groups.iter().enumerate() {
        pass.set_bind_group(index as u32, *group, offsets);
    }
    pass.draw(0..3, 0..1);
}
