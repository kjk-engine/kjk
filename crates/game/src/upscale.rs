//! kjk's own temporal upscaler (`Upscaler::Taa`, the options' TAA with a
//! size). It works on every card. It draws the scene smaller and shows it
//! at the window's size.
//!
//! The scene camera draws its frame at a share of the window's side through
//! `MainPassResolutionOverride`, as it does under DLSS. Bevy's passes then
//! draw into the top left corner of the window-sized main texture. The
//! camera's projection is jittered by a different part of a pixel each
//! frame, along a Halton sequence. The sequence is longer for a smaller
//! frame, so that every pixel of the window is passed over.
//!
//! The resolve (`upscale.wesl`) runs where Bevy's TAA would run. It keeps a
//! history at the window's size. Each frame it moves the history along the
//! motion vectors, clamps it to the colours of the smaller frame around the
//! pixel, and mixes in this frame's samples. A sample that fell nearer a
//! pixel's centre counts for more. The clamp is what removes trails behind
//! moving things. A cut (`temporal::TemporalCut`) drops the history.
//!
//! The resolved frame is then sharpened (`sharpen`), as after every other
//! temporal choice. Bloom, the roll-off, the HUD and the screens all draw
//! after the resolve and the sharpening, at the window's size.

use std::collections::HashMap;

use crate::shader_checks::load_internal_asset;
use bevy::asset::uuid_handle;
use bevy::camera::MainPassResolutionOverride;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::diagnostic::FrameCount;
use bevy::image::ToExtents;
use bevy::prelude::*;
use bevy::render::camera::{ExtractedCamera, TemporalJitter};
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d, texture_depth_2d, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferUsages, CachedRenderPipelineId, ColorTargetState, ColorWrites,
    FilterMode, FragmentState, Operations, PipelineCache, RenderPassColorAttachment,
    RenderPassDescriptor, RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
    ShaderStages, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType,
    TextureUsages, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::sync_world::RenderEntity;
use bevy::render::texture::{CachedTexture, TextureCache};
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewTarget};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};

const SHADER: Handle<Shader> = uuid_handle!("d2a46f1e-8b3c-4e57-9c0a-6f1b2e7d4a93");
/// The history keeps a float colour and, in its alpha, how many frames the
/// pixel has stood still. An 8-bit alpha could not hold that count.
const HISTORY_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// On a scene camera the upscaler draws for: the share of the window's side
/// it draws, and whether it drops its history this frame.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Upscale {
    pub scale: f32,
    pub reset: bool,
}

pub struct UpscalePlugin;

impl Plugin for UpscalePlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "upscale.wesl", crate::shader_checks::wesl);
        app.add_systems(First, settle_resets);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, init)
            .add_systems(ExtractSchedule, extract)
            .add_systems(
                Render,
                (
                    drawn_size.in_set(RenderSystems::PrepareViews),
                    prepare.in_set(RenderSystems::PrepareResources),
                ),
            )
            .add_systems(Core3d, resolve.in_set(Core3dSystems::EarlyPostProcess));
    }
}

/// Copies the main world's `Upscale` to the camera's render side, and
/// clears what the upscaler left there once the camera no longer has it.
fn extract(
    mut commands: Commands,
    cameras: Extract<Query<(RenderEntity, &Camera, Option<&Upscale>)>>,
    had: Query<Has<Upscale>>,
) {
    for (entity, camera, upscale) in &cameras {
        let Ok(mut render) = commands.get_entity(entity) else {
            continue;
        };
        match upscale {
            Some(upscale) if camera.is_active => {
                render.insert(*upscale);
            }
            _ => {
                if had.get(entity) == Ok(true) {
                    render.remove::<(
                        Upscale,
                        MainPassResolutionOverride,
                        History,
                        PipelineId,
                        Sizes,
                    )>();
                }
            }
        }
    }
}

fn settle_resets(mut cameras: Query<(&Camera, &mut Upscale)>) {
    for (camera, mut upscale) in &mut cameras {
        if camera.is_active && upscale.reset {
            upscale.reset = false;
        }
    }
}

/// The sizes the history was made for: the window's and the drawn frame's.
/// The history is dropped when either changes.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct Sizes(UVec2, UVec2);

/// The frame a camera draws, its jitter for this frame, and a reset when the
/// sizes change. Runs before Bevy makes the view's uniforms, which read the
/// size and the jitter.
#[allow(clippy::type_complexity)]
fn drawn_size(
    frame: Res<FrameCount>,
    mut views: Query<(
        Entity,
        &ExtractedView,
        &mut Upscale,
        Option<&mut TemporalJitter>,
        Option<&mut MainPassResolutionOverride>,
        Option<&Sizes>,
    )>,
    mut commands: Commands,
) {
    for (entity, view, mut upscale, jitter, size, sizes) in &mut views {
        let window = view.viewport.zw();
        let drawn = drawn(window, upscale.scale);
        match size {
            Some(mut size) if size.0 != drawn => size.0 = drawn,
            Some(_) => {}
            None => {
                commands
                    .entity(entity)
                    .insert(MainPassResolutionOverride(drawn));
            }
        }
        let now = Sizes(window, drawn);
        if sizes != Some(&now) {
            upscale.reset = true;
            commands.entity(entity).insert(now);
        }
        if let Some(mut jitter) = jitter {
            jitter.offset = jitter_at(frame.0, upscale.scale);
        }
    }
}

/// The frame drawn at `scale` of the window's side.
pub fn drawn(window: UVec2, scale: f32) -> UVec2 {
    (window.as_vec2() * scale)
        .round()
        .as_uvec2()
        .max(UVec2::ONE)
}

/// How many jitter positions a frame drawn at `scale` cycles through. Bevy's
/// TAA uses 8 at the window's size. A smaller frame needs as many for each
/// of the window's pixels that one of its pixels covers.
fn phases(scale: f32) -> u32 {
    ((8.0 / (scale * scale)).ceil() as u32).clamp(8, 128)
}

/// The jitter of frame `frame`, from -0.5 to 0.5 of a drawn pixel on each
/// axis: the Halton sequence of bases 2 and 3, from its first point.
fn jitter_at(frame: u32, scale: f32) -> Vec2 {
    let index = frame % phases(scale) + 1;
    Vec2::new(halton(index, 2), halton(index, 3)) - 0.5
}

fn halton(mut index: u32, base: u32) -> f32 {
    let mut fraction = 1.0;
    let mut value = 0.0;
    while index > 0 {
        fraction /= base as f32;
        value += fraction * (index % base) as f32;
        index /= base;
    }
    value
}

/// What a sample's weight is multiplied by at `scale`, so that the weights
/// average to 1 over the jitter's positions. A sample's weight is
/// `exp(-2 d²)`, with `d` its distance from a shown pixel's centre in shown
/// pixels (`upscale.wesl`). Over a drawn pixel, which spans `1 / scale`
/// shown pixels on each side, that averages to the square of the mean of
/// `exp(-2 x²)` along one side.
fn gain(scale: f32) -> f32 {
    let side = 1.0 / scale;
    let steps = 256;
    let mean = (0..steps)
        .map(|step| {
            let x = ((step as f32 + 0.5) / steps as f32 - 0.5) * side;
            (-2.0 * x * x).exp()
        })
        .sum::<f32>()
        / steps as f32;
    1.0 / (mean * mean)
}

/// The two history textures, read and written in turn.
#[derive(Component)]
struct History {
    read: CachedTexture,
    write: CachedTexture,
}

/// The resolve's bindings and its pipelines.
#[derive(Resource)]
struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    fullscreen: FullscreenShader,
    ids: HashMap<(TextureFormat, bool, bool), CachedRenderPipelineId>,
}

/// A view's resolve pipeline.
#[derive(Component)]
struct PipelineId(CachedRenderPipelineId);

fn init(mut commands: Commands, device: Res<RenderDevice>, fullscreen: Res<FullscreenShader>) {
    let layout = BindGroupLayoutDescriptor::new(
        "taa_upscale",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                // The drawn frame.
                texture_2d(TextureSampleType::Float { filterable: true }),
                // The history.
                texture_2d(TextureSampleType::Float { filterable: true }),
                // The motion vectors.
                texture_2d(TextureSampleType::Float { filterable: true }),
                // The depth.
                texture_depth_2d(),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer_sized(false, None),
            ),
        ),
    );
    let sampler = device.create_sampler(&SamplerDescriptor {
        label: Some("taa_upscale"),
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..SamplerDescriptor::default()
    });
    commands.insert_resource(Pipeline {
        layout,
        sampler,
        fullscreen: fullscreen.clone(),
        ids: HashMap::new(),
    });
}

/// The history textures and the pipeline for each upscaled view.
fn prepare(
    mut commands: Commands,
    mut textures: ResMut<TextureCache>,
    device: Res<RenderDevice>,
    frame: Res<FrameCount>,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView, &ExtractedCamera, &Upscale)>,
) {
    let pipeline = &mut *pipeline;
    for (entity, view, camera, upscale) in &views {
        let Some(size) = camera.physical_target_size else {
            continue;
        };
        let mut descriptor = TextureDescriptor {
            label: Some("taa_upscale_history_1"),
            size: size.to_extents(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: HISTORY_FORMAT,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        };
        let first = textures.get(&device, descriptor.clone());
        descriptor.label = Some("taa_upscale_history_2");
        let second = textures.get(&device, descriptor);
        let history = if frame.0.is_multiple_of(2) {
            History {
                read: second,
                write: first,
            }
        } else {
            History {
                read: first,
                write: second,
            }
        };
        let format = view.target_format;
        let mut id_for = |(format, tonemap, reset): (TextureFormat, bool, bool)| {
            *pipeline
                .ids
                .entry((format, tonemap, reset))
                .or_insert_with(|| {
                    let mut defs = Vec::new();
                    if tonemap {
                        defs.push("TONEMAP".into());
                    }
                    if reset {
                        defs.push("RESET".into());
                    }
                    cache.queue_render_pipeline(RenderPipelineDescriptor {
                        label: Some("taa_upscale".into()),
                        layout: vec![pipeline.layout.clone()],
                        vertex: pipeline.fullscreen.to_vertex_state(),
                        fragment: Some(FragmentState {
                            shader: SHADER,
                            shader_defs: defs,
                            targets: vec![
                                Some(ColorTargetState {
                                    format,
                                    blend: None,
                                    write_mask: ColorWrites::ALL,
                                }),
                                Some(ColorTargetState {
                                    format: HISTORY_FORMAT,
                                    blend: None,
                                    write_mask: ColorWrites::ALL,
                                }),
                            ],
                            ..default()
                        }),
                        ..default()
                    })
                })
        };
        // Both pipelines are queued from the first frame. The one without
        // the reset is used the frame after a reset. The one with it is used
        // when the loading screen lets the scene show, so it is compiled
        // while the scene is still held.
        let [reset, kept] = [true, false].map(|reset| id_for((format, camera.hdr, reset)));
        let id = if upscale.reset { reset } else { kept };
        commands.entity(entity).insert((history, PipelineId(id)));
    }
}

struct ViewUpscaleCache {
    params_buf: Buffer,
    bind_groups: Vec<([TextureViewId; 4], BindGroup)>,
}

/// The resolve: the drawn frame into the window-sized history and frame.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn resolve(
    view: ViewQuery<(
        &ExtractedView,
        &ExtractedCamera,
        &ViewTarget,
        &History,
        &ViewPrepassTextures,
        &PipelineId,
        &MainPassResolutionOverride,
        &TemporalJitter,
        &Upscale,
    )>,
    pipeline: Option<Res<Pipeline>>,
    compiled: Res<crate::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    pass_times: Option<Res<crate::pass_times::PassTimes>>,
    live_views: Option<Res<crate::view_cache::LiveViews>>,
    mut view_cache: Local<HashMap<RetainedViewEntity, ViewUpscaleCache>>,
    mut ctx: RenderContext,
) {
    crate::view_cache::prune(&mut view_cache, live_views.as_deref());
    let (extracted, camera, target, history, prepass, id, drawn, jitter, upscale) =
        view.into_inner();
    let Some(pipeline) = pipeline else {
        return;
    };
    let (Some(render), Some(motion), Some(depth), Some(shown)) = (
        compiled.render(&cache, id.0),
        &prepass.motion_vectors,
        &prepass.depth,
        camera.physical_target_size,
    ) else {
        return;
    };
    let post = target.post_process_write();
    let params = [
        drawn.0.x as f32,
        drawn.0.y as f32,
        shown.x as f32,
        shown.y as f32,
        jitter.offset.x,
        jitter.offset.y,
        gain(upscale.scale),
        0.0,
    ];
    let mut param_bytes = [0u8; 32];
    for (idx, value) in params.into_iter().enumerate() {
        param_bytes[idx * 4..(idx + 1) * 4].copy_from_slice(&value.to_le_bytes());
    }
    let entry = view_cache
        .entry(extracted.retained_view_entity)
        .or_insert_with(|| ViewUpscaleCache {
            params_buf: device.create_buffer(&BufferDescriptor {
                label: Some("taa_upscale"),
                size: 32,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            bind_groups: Vec::with_capacity(4),
        });
    queue.write_buffer(&entry.params_buf, 0, &param_bytes);
    let key = [
        post.source.id(),
        history.read.default_view.id(),
        motion.texture.default_view.id(),
        depth.texture.default_view.id(),
    ];
    let bindings = if let Some(pos) = entry.bind_groups.iter().position(|(k, _)| *k == key) {
        let last = entry.bind_groups.len() - 1;
        if pos != last {
            entry.bind_groups.swap(pos, last);
        }
        &entry.bind_groups[last].1
    } else {
        if entry.bind_groups.len() >= 4 {
            entry.bind_groups.remove(0);
        }
        entry.bind_groups.push((
            key,
            device.create_bind_group(
                "taa_upscale",
                &cache.get_bind_group_layout(&pipeline.layout),
                &BindGroupEntries::sequential((
                    post.source,
                    &history.read.default_view,
                    &motion.texture.default_view,
                    &depth.texture.default_view,
                    &pipeline.sampler,
                    entry.params_buf.as_entire_binding(),
                )),
            ),
        ));
        &entry.bind_groups[entry.bind_groups.len() - 1].1
    };
    // The pass's time on the GPU, where a run measures it
    // (`console::gpu_times`).
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "taa_upscale");
    let pairs = pass_times
        .as_ref()
        .and_then(|times| times.pairs("taa_upscale", 1));
    if let (Some(times), Some(pairs)) = (&pass_times, &pairs) {
        times.tie(ctx.command_encoder(), post.source, pairs);
    }
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("taa_upscale"),
                color_attachments: &[
                    Some(RenderPassColorAttachment {
                        view: post.destination,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations::default(),
                    }),
                    Some(RenderPassColorAttachment {
                        view: &history.write.default_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations::default(),
                    }),
                ],
                depth_stencil_attachment: None,
                timestamp_writes: pairs.as_ref().map(|pairs| pairs.render(0)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_pipeline(render);
        pass.set_bind_group(0, bindings, &[]);
        pass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}
