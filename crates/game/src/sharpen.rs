//! The sharpening that offsets the softness of a temporal resolve (the
//! options' Sharpening, `display.sharpening`). It runs on the scene camera
//! under every temporal choice of anti-aliasing: Bevy's TAA, kjk's own
//! upscaler (`upscale`), DLAA and DLSS. It does not run under multisampling,
//! which has no temporal blur to offset. `temporal::apply` puts `Sharpen` on
//! the scene camera and takes it off again.
//!
//! The pass (`sharpen.wesl`) is contrast adaptive. A pixel is sharpened
//! against its four neighbours by less where they already differ a lot, so a
//! hard edge does not get a halo. Bevy's `ContrastAdaptiveSharpening` is not
//! used, for three reasons. Bevy's pass runs among the post-processing
//! passes with no order against kjk's grade and the screens' composite
//! (`video_effect`). It expects values from 0 to 1, where Enhanced
//! lighting's frame goes above 1. It may also run after bloom and sharpen
//! the glow.
//!
//! Under Enhanced lighting this pass runs in `PostProcess` after
//! `rolloff::RollOffPass` (bloom and filmic tonemapping to sRGB) and before
//! `video_effect` and the HUD/screens, so it always operates on `[0, 1]`
//! perceptual values without HDR ringing halos. Under Classic lighting it runs
//! in the same slot after temporal resolve.
//!
//! `KJK_SHARPEN` (0 to 1) overrides the setting for a run, for tuning.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::shader_checks::load_internal_asset;
use bevy::asset::uuid_handle;
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer_sized};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    CachedRenderPipelineId, ColorTargetState, ColorWrites, FilterMode, FragmentState, Operations,
    PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor,
    Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages, TextureFormat, TextureSampleType,
    TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};
use bevy::shader::ShaderDefVal;

use crate::display::Display;
use crate::temporal::Antialias;
use crate::ui_composite::{
    Merge, Screens, cached_bind_group, merge_allowed, merge_choice, settings_buffer, write_words,
};

const SHADER: Handle<Shader> = uuid_handle!("7b19c3e5-2f6d-4a80-b4e7-0d5a9c1f8e26");

/// The strength of the options' Medium, and the default (0 to 1). It was
/// chosen by comparing captures of kjk's upscaler at a half of the window's
/// side.
pub const MEDIUM: f32 = 0.35;

/// `KJK_SHARPEN` for the run, read once: 0 to 1, 0 turns the pass off.
static OVERRIDE: LazyLock<Option<f32>> = LazyLock::new(|| {
    std::env::var("KJK_SHARPEN")
        .ok()
        .and_then(|value| value.parse::<f32>().ok())
        .map(|value| value.clamp(0.0, 1.0))
});

/// The strength the scene camera sharpens with: `KJK_SHARPEN`'s, else the
/// setting's.
pub fn strength(display: &Display) -> f32 {
    OVERRIDE.unwrap_or(display.sharpening)
}

/// On the scene camera under a temporal choice: how strongly its resolved
/// frame is sharpened, from 0 (not at all) to 1.
#[derive(Component, ExtractComponent, Clone, Copy, Debug, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct Sharpen {
    pub strength: f32,
}

/// The sharpening the scene camera takes under `used`: none under
/// multisampling, else `display`'s strength.
pub fn wanted(used: Antialias, display: &Display) -> Option<Sharpen> {
    used.temporal().then(|| Sharpen {
        strength: strength(display),
    })
}

pub struct SharpenPlugin;

impl Plugin for SharpenPlugin {
    fn build(&self, app: &mut App) {
        crate::ui_composite::load_over_shader(app);
        load_internal_asset!(app, SHADER, "sharpen.wesl", crate::shader_checks::wesl);
        app.add_plugins(ExtractComponentPlugin::<Sharpen>::default());
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(RenderStartup, init)
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
            .add_systems(
                Core3d,
                sharpen
                    .in_set(Core3dSystems::PostProcess)
                    .after(crate::rolloff::RollOffPass)
                    .before(crate::video_effect::VideoEffectPass),
            );
    }
}

/// The pass's bindings and its pipeline for each frame format.
#[derive(Resource)]
struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    ui_layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    fullscreen: FullscreenShader,
    ids: HashMap<TextureFormat, CachedRenderPipelineId>,
    ui_ids: HashMap<TextureFormat, CachedRenderPipelineId>,
}

/// A view's sharpening pipelines (standalone and fused with `ui_composite`).
#[derive(Component)]
struct PipelineId {
    base: CachedRenderPipelineId,
    ui: CachedRenderPipelineId,
}

fn init(mut commands: Commands, device: Res<RenderDevice>, fullscreen: Res<FullscreenShader>) {
    let layout = BindGroupLayoutDescriptor::new(
        "sharpen",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                uniform_buffer_sized(false, None),
            ),
        ),
    );
    let ui_layout = BindGroupLayoutDescriptor::new(
        "sharpen_ui",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer_sized(false, std::num::NonZeroU64::new(32)),
            ),
        ),
    );
    let sampler = device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Nearest,
        min_filter: FilterMode::Nearest,
        ..SamplerDescriptor::default()
    });
    commands.insert_resource(Pipeline {
        layout,
        ui_layout,
        sampler,
        fullscreen: fullscreen.clone(),
        ids: HashMap::new(),
        ui_ids: HashMap::new(),
    });
}

/// The pipelines for each sharpened view's frame format.
fn prepare(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipeline: ResMut<Pipeline>,
    views: Query<(Entity, &ExtractedView), With<Sharpen>>,
) {
    let pipeline = &mut *pipeline;
    // One of the shader's two pipelines: the plain sharpening, or the one
    // that also draws the screens (`FUSE_UI`).
    let queue = |label: &'static str,
                 layout: &BindGroupLayoutDescriptor,
                 fuse_ui: bool,
                 format: TextureFormat| {
        cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some(label.into()),
            layout: vec![layout.clone()],
            vertex: pipeline.fullscreen.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: SHADER,
                shader_defs: if fuse_ui {
                    vec![ShaderDefVal::from("FUSE_UI")]
                } else {
                    Vec::new()
                },
                entry_point: Some(if fuse_ui { "fragment_ui" } else { "fragment" }.into()),
                targets: vec![Some(ColorTargetState {
                    format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        })
    };
    for (entity, view) in &views {
        let format = view.target_format;
        let base = *pipeline
            .ids
            .entry(format)
            .or_insert_with(|| queue("sharpen", &pipeline.layout, false, format));
        let ui = *pipeline
            .ui_ids
            .entry(format)
            .or_insert_with(|| queue("sharpen_ui", &pipeline.ui_layout, true, format));
        commands.entity(entity).insert(PipelineId { base, ui });
    }
}

struct ViewSharpenCache {
    uniform_buf: Buffer,
    ui_uniform_buf: Buffer,
    bind_groups: Vec<(TextureViewId, BindGroup)>,
    ui_bind_groups: Vec<([TextureViewId; 3], BindGroup)>,
}

type SharpenView = (
    &'static ExtractedView,
    &'static ViewTarget,
    &'static Sharpen,
    &'static PipelineId,
    Option<&'static crate::ui_composite::UiComposite>,
    Has<crate::video_effect::VideoGrade>,
);

/// The sharpening pass over the resolved frame. When nothing runs between it
/// and the screens' composite, it draws the screens too, so the frame takes
/// one full-screen pass instead of two.
#[allow(clippy::too_many_arguments)]
fn sharpen(
    view: ViewQuery<SharpenView>,
    pipeline: Option<Res<Pipeline>>,
    mut fused: Option<ResMut<crate::rolloff::FusedPostViews>>,
    active_fg: Option<Res<crate::frame_gen::ActiveFrameGen>>,
    images: Res<RenderAssets<GpuImage>>,
    compiled: Res<crate::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    live_views: Option<Res<crate::view_cache::LiveViews>>,
    mut view_cache: Local<HashMap<RetainedViewEntity, ViewSharpenCache>>,
    mut ctx: RenderContext,
) {
    crate::view_cache::prune(&mut view_cache, live_views.as_deref());
    let (extracted, target, sharpen, id, ui, has_video_grade) = view.into_inner();
    if sharpen.strength <= 0.0 || crate::render_options::overdraw_debug() != 0 {
        return;
    }
    let Some(pipeline) = pipeline else {
        return;
    };
    let view_key = extracted.retained_view_entity;
    let fg_hudless = active_fg.as_deref().is_some_and(|fg| fg.hudless());
    let choice = merge_choice(merge_allowed(has_video_grade, fg_hudless), ui);
    let drawn = match (choice, ui) {
        (Merge::Draw, Some(ui)) => Screens::find(ui, &images),
        _ => None,
    };
    // Until the merged pipeline is compiled, the plain sharpening runs and
    // the composite's own pass draws the screens.
    let merged_render = drawn.as_ref().and_then(|_| compiled.render(&cache, id.ui));
    let drawn = drawn.filter(|_| merged_render.is_some());
    let Some(render) = merged_render.or_else(|| compiled.render(&cache, id.base)) else {
        return;
    };
    let label = if drawn.is_some() {
        "sharpen_ui"
    } else {
        "sharpen"
    };
    if (drawn.is_some() || choice == Merge::Nothing)
        && let Some(fused) = fused.as_deref_mut()
    {
        fused.composited.insert(view_key);
    }

    let entry = view_cache
        .entry(view_key)
        .or_insert_with(|| ViewSharpenCache {
            uniform_buf: settings_buffer(&device, "sharpen", 16),
            ui_uniform_buf: settings_buffer(&device, "sharpen_ui", 32),
            bind_groups: Vec::with_capacity(4),
            ui_bind_groups: Vec::with_capacity(4),
        });
    if let Some(drawn) = &drawn {
        drawn.capture(&mut ctx);
    }
    let post = target.post_process_write();
    let bindings = if let Some(drawn) = &drawn {
        // The eighth value is the sharpening's strength.
        let settings = drawn.composite.settings(sharpen.strength);
        write_words(&queue, &entry.ui_uniform_buf, &settings.map(f32::to_bits));
        cached_bind_group(
            &mut entry.ui_bind_groups,
            drawn.key(post.source.id()),
            || {
                device.create_bind_group(
                    label,
                    &cache.get_bind_group_layout(&pipeline.ui_layout),
                    &BindGroupEntries::sequential((
                        post.source,
                        &drawn.screens.texture_view,
                        &drawn.previous.texture_view,
                        &pipeline.sampler,
                        entry.ui_uniform_buf.as_entire_binding(),
                    )),
                )
            },
        )
    } else {
        write_words(
            &queue,
            &entry.uniform_buf,
            &[sharpen.strength.to_bits(), 0, 0, 0],
        );
        cached_bind_group(&mut entry.bind_groups, post.source.id(), || {
            device.create_bind_group(
                label,
                &cache.get_bind_group_layout(&pipeline.layout),
                &BindGroupEntries::sequential((post.source, entry.uniform_buf.as_entire_binding())),
            )
        })
    };
    // The pass's time on the GPU, where a run measures it
    // (`console::gpu_times`).
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), label);
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some(label),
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
        pass.set_bind_group(0, bindings, &[]);
        pass.draw(0..3, 0..1);
    }
    time_span.end(ctx.command_encoder());
}

/// The setting reads as the strength, and only the temporal choices are
/// sharpened.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    let read = |value: Option<&str>| {
        let mut settings = crate::settings::Settings::defaults();
        if let Some(value) = value {
            settings.apply(ui::screens::options::SHARPENING, value);
        }
        settings.display().sharpening
    };
    // Unset, a step of the options, past each end, and not a number.
    let cases = [
        (None, MEDIUM),
        (Some("0.6"), 0.6),
        (Some("2"), 1.0),
        (Some("-1"), 0.0),
        (Some("sharp"), MEDIUM),
    ];
    let wrong_reads: Vec<_> = cases
        .iter()
        .map(|&(value, wanted)| (value, read(value), wanted))
        .filter(|(_, got, wanted)| got != wanted)
        .collect();
    let display = Display {
        sharpening: 0.6,
        ..Display::default()
    };
    let wrong_choices: Vec<_> = crate::temporal::choices()
        .filter(|(choice, _)| wanted(*choice, &display).is_some() != choice.temporal())
        .map(|(_, name)| name)
        .collect();
    vec![
        (
            "sharpening_setting_reads",
            check(
                wrong_reads.is_empty(),
                format!("wrong reads {wrong_reads:?}"),
            ),
        ),
        (
            "sharpening_after_temporal_choices_only",
            check(
                wrong_choices.is_empty(),
                format!("wrong choices {wrong_choices:?}"),
            ),
        ),
    ]
}
