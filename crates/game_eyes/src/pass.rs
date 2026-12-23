//! Measures the picture and shows it as the eyes see it (`eyes.wesl`). It
//! runs after the temporal anti-aliasing, the upscalers and the hot air, and
//! before the bloom, the tone curve and the interface.

use std::collections::HashMap;

use bevy::camera::Hdr;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_resource::binding_types::{
    sampler, storage_buffer_read_only_sized, storage_buffer_sized, texture_2d, uniform_buffer,
};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer, BufferDescriptor,
    BufferUsages, CachedComputePipelineId, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    ComputePassDescriptor, ComputePipelineDescriptor, FragmentState, Operations, PipelineCache,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, SamplerBindingType, ShaderStages,
    ShaderType, TextureFormat, TextureSampleType, UniformBuffer,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::ShaderDefVal;
use kjk_game::lifecycle_view::SceneCamera;
use kjk_game::passes::EyesPass;

use crate::EyesNow;
use crate::glare::{Glare, Row};

/// How many groups of 8 x 8 pixels are measured across and down.
const GROUPS: UVec2 = UVec2::new(20, 12);

/// A scene camera whose picture the eyes see.
#[derive(Component, ExtractComponent, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
struct EyesView;

pub(crate) fn add(app: &mut App) {
    app.add_plugins(ExtractComponentPlugin::<EyesView>::default())
        .add_systems(Last, mark.after(kjk_game::temporal::Applied));
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_resource::<OnCard>()
        .add_systems(RenderStartup, init)
        .add_systems(
            Render,
            (upload, prepare).in_set(RenderSystems::PrepareResources),
        )
        .add_systems(
            Core3d,
            pass.in_set(Core3dSystems::PostProcess).in_set(EyesPass),
        );
}

fn mark(
    now: Res<EyesNow>,
    cameras: Query<(Entity, Has<Hdr>, Has<EyesView>), SceneCamera>,
    mut commands: Commands,
) {
    for (camera, hdr, marked) in &cameras {
        let on = now.eyes.is_some() && hdr;
        if on && !marked {
            commands.entity(camera).try_insert(EyesView);
        }
        if !on && marked {
            commands.entity(camera).try_remove::<EyesView>();
        }
    }
}

/// What `eyes.wesl` reads (`Eyes`).
#[derive(Clone, Default, ShaderType)]
pub(crate) struct EyesParams {
    /// x the darkest and y the brightest, in stops, z the strength, w the
    /// seconds since the last frame.
    eye: Vec4,
    /// x 1 when the eye settles at once, y 1 for the debug view,
    /// z how much of a quick turn this frame is, from 0 to 1.
    more: Vec4,
    /// x the glare's strength, y the bleaching's.
    parts: Vec4,
}

/// What one camera's eye is used to (`Used`), and the sorted pixels.
struct Kept {
    used: Buffer,
    counts: Buffer,
    glare: Option<Row>,
    fresh: bool,
}

#[derive(Resource, Default)]
struct OnCard {
    on: bool,
    params: UniformBuffer<EyesParams>,
    /// `params` for an eye that has seen nothing yet.
    first: UniformBuffer<EyesParams>,
    kept: HashMap<RetainedViewEntity, Kept>,
}

pub(crate) const USED_BYTES: u64 = 48;
const COUNTS_BYTES: u64 = 64 * 4;

#[derive(Resource)]
struct Pipeline {
    meter: BindGroupLayoutDescriptor,
    look: BindGroupLayoutDescriptor,
    fullscreen: FullscreenShader,
    count: Option<CachedComputePipelineId>,
    settle: Option<CachedComputePipelineId>,
    glare: Glare,
    ids: HashMap<TextureFormat, CachedRenderPipelineId>,
}

#[derive(Component)]
struct PipelineId(CachedRenderPipelineId);

fn init(
    mut commands: Commands,
    device: Res<RenderDevice>,
    cache: Res<PipelineCache>,
    fullscreen: Res<FullscreenShader>,
) {
    let picture = || texture_2d(TextureSampleType::Float { filterable: false });
    let sized = std::num::NonZeroU64::new;
    commands.insert_resource(Pipeline {
        meter: BindGroupLayoutDescriptor::new(
            "eyes_meter",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::COMPUTE,
                (
                    uniform_buffer::<EyesParams>(false),
                    picture(),
                    storage_buffer_sized(false, sized(USED_BYTES)),
                    storage_buffer_sized(false, sized(COUNTS_BYTES)),
                ),
            ),
        ),
        look: BindGroupLayoutDescriptor::new(
            "eyes",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    uniform_buffer::<EyesParams>(false),
                    picture(),
                    storage_buffer_read_only_sized(false, sized(USED_BYTES)),
                    texture_2d(TextureSampleType::Float { filterable: true }),
                    sampler(SamplerBindingType::Filtering),
                ),
            ),
        ),
        fullscreen: fullscreen.clone(),
        glare: Glare::new(&device, &cache, &fullscreen),
        count: None,
        settle: None,
        ids: HashMap::new(),
    });
}

fn upload(
    now: Res<EyesNow>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    views: Query<(&ExtractedView, &ViewTarget), With<EyesView>>,
    mut card: ResMut<OnCard>,
) {
    let Some(eyes) = now.eyes else {
        if card.on {
            *card = OnCard::default();
        }
        return;
    };
    card.on = true;
    let params = |settled: bool| EyesParams {
        eye: Vec4::new(
            eyes.darkest.log2(),
            eyes.brightest.log2(),
            eyes.adapt,
            now.step,
        ),
        more: Vec4::new(
            f32::from(u8::from(settled)),
            f32::from(u8::from(now.debug)),
            now.turning,
            0.0,
        ),
        parts: Vec4::new(eyes.glare, eyes.bleach, 0.0, 0.0),
    };
    card.params.set(params(now.settled));
    card.params.write_buffer(&device, &queue);
    card.first.set(params(true));
    card.first.write_buffer(&device, &queue);
    card.kept
        .retain(|key, _| views.iter().any(|(view, _)| view.retained_view_entity == *key));
    for (view, target) in &views {
        let kept = card
            .kept
            .entry(view.retained_view_entity)
            .or_insert_with(|| {
                let buffer = |label, size| {
                    device.create_buffer(&BufferDescriptor {
                        label: Some(label),
                        size,
                        usage: BufferUsages::STORAGE,
                        mapped_at_creation: false,
                    })
                };
                Kept {
                    used: buffer("eyes_used", USED_BYTES),
                    counts: buffer("eyes_counts", COUNTS_BYTES),
                    glare: None,
                    fresh: true,
                }
            });
        let size = target.main_texture().size();
        Row::fit(
            &mut kept.glare,
            &device,
            UVec2::new(size.width, size.height),
        );
    }
}

fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<EyesView>>,
) {
    let pipeline = &mut *pipeline;
    for (entity, view) in &views {
        let meter = &pipeline.meter;
        let compute = |label: &'static str| {
            cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some(format!("eyes_{label}").into()),
                layout: vec![meter.clone()],
                shader: crate::SHADERS[0].handle(),
                shader_defs: vec![ShaderDefVal::from("METER")],
                entry_point: Some(label.into()),
                ..default()
            })
        };
        pipeline.count.get_or_insert_with(|| compute("count"));
        pipeline.settle.get_or_insert_with(|| compute("settle"));
        let format = view.target_format;
        let id = *pipeline.ids.entry(format).or_insert_with(|| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("eyes".into()),
                layout: vec![pipeline.look.clone()],
                vertex: pipeline.fullscreen.to_vertex_state(),
                fragment: Some(FragmentState {
                    shader: crate::SHADERS[0].handle(),
                    entry_point: Some("look".into()),
                    targets: vec![Some(ColorTargetState {
                        format,
                        blend: None,
                        write_mask: ColorWrites::ALL,
                    })],
                    ..default()
                }),
                ..default()
            })
        });
        commands.entity(entity).insert(PipelineId(id));
    }
}

type EyesViewData = (
    &'static ExtractedView,
    &'static ViewTarget,
    &'static PipelineId,
);

fn pass(
    view: ViewQuery<EyesViewData, With<EyesView>>,
    pipeline: Res<Pipeline>,
    mut card: ResMut<OnCard>,
    compiled: Res<kjk_game::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (extracted, target, id) = view.into_inner();
    if kjk_game::render_options::overdraw_debug() != 0 {
        return;
    }
    let card = &mut *card;
    let Some(kept) = card.kept.get_mut(&extracted.retained_view_entity) else {
        return;
    };
    let (Some(count), Some(settle)) = (pipeline.count, pipeline.settle) else {
        return;
    };
    let params = if kept.fresh { &card.first } else { &card.params };
    let (Some(render), Some(count), Some(settle), Some(glare), Some(row), Some(params)) = (
        compiled.render(&cache, id.0),
        compiled.compute(&cache, count),
        compiled.compute(&cache, settle),
        pipeline.glare.ready(&compiled, &cache),
        &kept.glare,
        params.binding(),
    ) else {
        return;
    };
    kept.fresh = false;
    let post = target.post_process_write();
    let meter = device.create_bind_group(
        "eyes_meter",
        &cache.get_bind_group_layout(&pipeline.meter),
        &BindGroupEntries::sequential((
            params.clone(),
            post.source,
            kept.used.as_entire_binding(),
            kept.counts.as_entire_binding(),
        )),
    );
    let look = device.create_bind_group(
        "eyes",
        &cache.get_bind_group_layout(&pipeline.look),
        &BindGroupEntries::sequential((
            params.clone(),
            post.source,
            kept.used.as_entire_binding(),
            &row.levels[0],
            &pipeline.glare.smooth,
        )),
    );
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "eyes");
    {
        let mut pass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("eyes_meter"),
                timestamp_writes: None,
            });
        pass.set_bind_group(0, &meter, &[]);
        pass.set_pipeline(count);
        pass.dispatch_workgroups(GROUPS.x, GROUPS.y, 1);
        pass.set_pipeline(settle);
        pass.dispatch_workgroups(1, 1, 1);
    }
    if card.params.get().parts.x > 0.0 {
        pipeline.glare.draw(
            &glare,
            &device,
            &cache,
            ctx.command_encoder(),
            &params,
            &kept.used.as_entire_binding(),
            post.source,
            &row.levels,
        );
    }
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("eyes"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: post.destination,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations::default(),
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(render);
        pass.set_bind_group(0, &look, &[]);
        pass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}
