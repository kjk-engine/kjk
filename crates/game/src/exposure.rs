//! Canonical `PreNeuralSlot` hook, 1×1 GPU metered exposure, and optional
//! neural reactive mask (`exposure.wesl`).
//!
//! Executes after all scene/post-opaque passes (`VolumetricsPass`) and strictly
//! before temporal resolve / upscaling (`Core3dSystems::EarlyPostProcess`).
//! When built with `--features dlss`, [`PreNeuralInputs`] is consumed directly
//! by `dlss_pass` (`DlssSuperResolutionExposure::Manual` and reactive `bias`).
//! The passes run only when `KJK_DLSS_EXPOSURE=metered` or
//! `KJK_DLSS_REACTIVE_MASK=1` is set, and cost nothing otherwise.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::shader_checks::load_internal_asset;
use bevy::asset::uuid_handle;
use bevy::camera::{Hdr, MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::{Core3d, Core3dSystems, FullscreenShader};
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::binding_types::{
    storage_buffer_sized, texture_2d, texture_storage_2d, uniform_buffer_sized,
};
use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
    BufferDescriptor, BufferUsages, CachedComputePipelineId, CachedRenderPipelineId,
    ColorTargetState, ColorWrites, ComputePassDescriptor, ComputePipelineDescriptor, Extent3d,
    FragmentState, Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipelineDescriptor, ShaderStages, StorageTextureAccess, TexelCopyBufferLayout, Texture,
    TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages,
    TextureView, TextureViewDescriptor, TextureViewId,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{ExtractedView, RetainedViewEntity, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

use crate::lifecycle_view::SceneCamera;
use crate::rolloff::LightingMode;
use crate::temporal::{Antialias, Temporal, TemporalCut, Upscaler};

const SHADER: Handle<Shader> = uuid_handle!("e4f28c71-3b94-4d62-a81e-5c09b32d714a");
const PARAMS_BYTES: usize = 32;
const STATE_BYTES: u64 = 16;
const KEY_VALUE: f32 = 0.18;
const REACTIVE_THRESHOLD: f32 = 1.25;

/// Canonical pre-upscaling / pre-neural render-graph system set inside `Core3d`.
///
/// Positioned after opaque, SSR, and volumetrics (`VolumetricsPass`) and before
/// temporal resolve / upscaling (`Core3dSystems::EarlyPostProcess`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct PreNeuralSlot;

/// Render-world handles produced inside [`PreNeuralSlot`] for downstream DLSS /
/// FSR / DLSS 5 Neural Rendering consumers.
#[derive(Component, Clone)]
pub struct PreNeuralInputs {
    pub exposure_view: Option<TextureView>,
    pub reactive_mask_view: Option<TextureView>,
    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub exposure_texture: Option<Texture>,
    #[cfg_attr(not(feature = "fsr"), allow(dead_code))]
    pub reactive_mask_texture: Option<Texture>,
}

/// Marks a single-sample scene camera eligible for GPU exposure metering or
/// reactive-mask generation inside [`PreNeuralSlot`].
#[derive(Component, ExtractComponent, Clone, Copy)]
#[extract_app(bevy::render::RenderApp)]
pub struct MeteredExposureEnabled;

#[derive(Resource, ExtractResource, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
pub struct ExposureFrame {
    pub(crate) dt: f32,
    pub(crate) reset: bool,
    pub(crate) metered: bool,
    pub reactive_mask: bool,
}

/// Whether `KJK_DLSS_EXPOSURE` asks for the metered exposure texture.
/// Enabled by default so DLSS uses kjk's smooth metered exposure instead of
/// NGX `AutoExposure` reacting to unmasked additive beams (`LazerSight`).
pub(crate) fn metered_exposure_requested() -> bool {
    static METERED: OnceLock<bool> = OnceLock::new();
    *METERED.get_or_init(|| {
        !matches!(
            std::env::var("KJK_DLSS_EXPOSURE")
                .ok()
                .map(|v| v.trim().to_ascii_lowercase())
                .as_deref(),
            Some("auto" | "ngx" | "0" | "false" | "off")
        )
    })
}

pub(crate) fn reactive_mask_requested() -> bool {
    static REACTIVE: OnceLock<bool> = OnceLock::new();
    *REACTIVE.get_or_init(|| {
        !matches!(
            std::env::var("KJK_DLSS_REACTIVE_MASK")
                .ok()
                .map(|v| v.trim().to_ascii_lowercase())
                .as_deref(),
            Some("0" | "false" | "off")
        )
    })
}

pub struct ExposurePlugin;

impl Plugin for ExposurePlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "exposure.wesl", crate::shader_checks::wesl);
        app.init_resource::<ExposureFrame>()
            .add_plugins((
                ExtractComponentPlugin::<MeteredExposureEnabled>::default(),
                ExtractResourcePlugin::<ExposureFrame>::default(),
            ))
            .configure_sets(
                Core3d,
                PreNeuralSlot
                    .after(crate::passes::VolumetricsPass)
                    .before(Core3dSystems::EarlyPostProcess),
            )
            .add_systems(Last, mark.after(crate::temporal::Applied));

        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<ExposureFrame>()
            .init_resource::<ExposureCaches>()
            .configure_sets(
                Core3d,
                PreNeuralSlot
                    .after(crate::passes::VolumetricsPass)
                    .before(Core3dSystems::EarlyPostProcess),
            )
            .add_systems(RenderStartup, init)
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
            .add_systems(
                Core3d,
                pass.in_set(PreNeuralSlot)
                    .after(crate::rolloff::ClassicDlssDecodePass),
            );
    }
}

fn metered_exposure_forced() -> bool {
    static FORCED: OnceLock<bool> = OnceLock::new();
    *FORCED.get_or_init(|| {
        std::env::var("KJK_DLSS_EXPOSURE").ok().is_some_and(|v| {
            !matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "" | "auto" | "ngx" | "0" | "false" | "off"
            )
        })
    })
}

fn reactive_mask_forced() -> bool {
    static FORCED: OnceLock<bool> = OnceLock::new();
    *FORCED.get_or_init(|| {
        std::env::var("KJK_DLSS_REACTIVE_MASK")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on"))
    })
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn mark(
    time: Res<Time>,
    lighting: Option<Res<LightingMode>>,
    temporal: Option<Res<Temporal>>,
    cut: Option<Res<TemporalCut>>,
    cameras: Query<(Entity, Has<Hdr>, &Msaa, Has<MeteredExposureEnabled>), SceneCamera>,
    mut frame: ResMut<ExposureFrame>,
    mut commands: Commands,
) {
    let enhanced = lighting.is_some_and(|l| l.enhanced());
    let upscaler = temporal.is_some_and(|t| {
        matches!(
            t.used,
            Antialias::Upscale(Upscaler::Dlss | Upscaler::Fsr, _)
        )
    });
    let metered = metered_exposure_requested();
    let reactive = reactive_mask_requested();
    let want_upscaler = upscaler && (metered || reactive);
    let want_forced = enhanced && (metered_exposure_forced() || reactive_mask_forced());

    frame.dt = time.delta_secs().clamp(0.0, 0.25);
    frame.reset = cut.is_some_and(|c| c.0);
    frame.metered = metered && (upscaler || metered_exposure_forced());
    frame.reactive_mask = reactive && (upscaler || reactive_mask_forced());

    for (entity, hdr, msaa, had) in &cameras {
        let active = hdr && *msaa == Msaa::Off && (want_upscaler || want_forced);
        if active && !had {
            commands.entity(entity).try_insert(MeteredExposureEnabled);
        } else if !active && had {
            commands
                .entity(entity)
                .try_remove::<MeteredExposureEnabled>();
        }
    }
}

#[derive(Resource)]
struct Pipeline {
    meter_layout: BindGroupLayoutDescriptor,
    meter_pipeline: CachedComputePipelineId,
    reactive_layout: BindGroupLayoutDescriptor,
    reactive_pipeline: CachedRenderPipelineId,
}

#[derive(Resource, Default)]
pub(crate) struct ExposureCaches(HashMap<RetainedViewEntity, ViewExposureCache>);

impl ExposureCaches {
    /// Whether the view's reactive mask texture has been rendered at least once
    /// at its current allocation size.
    #[cfg_attr(not(any(dlss, feature = "fsr")), allow(dead_code))]
    pub(crate) fn reactive_ready(&self, key: RetainedViewEntity) -> bool {
        self.0
            .get(&key)
            .is_some_and(|entry| entry.reactive_written && entry.reactive_tex.is_some())
    }
}

fn init(mut commands: Commands, cache: Res<PipelineCache>, fullscreen: Res<FullscreenShader>) {
    let meter_layout = BindGroupLayoutDescriptor::new(
        "exposure_meter",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                uniform_buffer_sized(false, std::num::NonZeroU64::new(PARAMS_BYTES as u64)),
                storage_buffer_sized(false, std::num::NonZeroU64::new(STATE_BYTES)),
                texture_storage_2d(TextureFormat::R32Float, StorageTextureAccess::WriteOnly),
            ),
        ),
    );
    let meter_pipeline = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("exposure_meter".into()),
        layout: vec![meter_layout.clone()],
        shader: SHADER,
        entry_point: Some("meter_exposure".into()),
        ..default()
    });

    let reactive_layout = BindGroupLayoutDescriptor::new(
        "reactive_mask",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: false }),
                uniform_buffer_sized(false, std::num::NonZeroU64::new(PARAMS_BYTES as u64)),
            ),
        ),
    );
    let reactive_pipeline = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("reactive_mask".into()),
        layout: vec![reactive_layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: SHADER,
            entry_point: Some("reactive_mask_frag".into()),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::R8Unorm,
                blend: None,
                write_mask: ColorWrites::RED,
            })],
            ..default()
        }),
        ..default()
    });

    commands.insert_resource(Pipeline {
        meter_layout,
        meter_pipeline,
        reactive_layout,
        reactive_pipeline,
    });
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn prepare(
    mut commands: Commands,
    views: Query<
        (
            Entity,
            &ExtractedView,
            &ExtractedCamera,
            &ViewTarget,
            Option<&MainPassResolutionOverride>,
        ),
        With<MeteredExposureEnabled>,
    >,
    stale: Query<Entity, (With<PreNeuralInputs>, Without<MeteredExposureEnabled>)>,
    frame: Res<ExposureFrame>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    live_views: Option<Res<crate::view_cache::LiveViews>>,
    mut caches: ResMut<ExposureCaches>,
) {
    crate::view_cache::prune(&mut caches.0, live_views.as_deref());
    for entity in &stale {
        commands.entity(entity).remove::<PreNeuralInputs>();
    }
    for (entity, extracted, camera, target, resolution) in &views {
        if !camera.hdr || (!frame.metered && !frame.reactive_mask) {
            commands.entity(entity).remove::<PreNeuralInputs>();
            continue;
        }
        let (_, vp_size) = view_bounds(camera, target, resolution);
        let entry = caches
            .0
            .entry(extracted.retained_view_entity)
            .or_insert_with(|| {
                let params_buf = device.create_buffer(&BufferDescriptor {
                    label: Some("exposure_params"),
                    size: PARAMS_BYTES as u64,
                    usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let state_buf = device.create_buffer(&BufferDescriptor {
                    label: Some("exposure_state"),
                    size: STATE_BYTES,
                    usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let (exposure_tex, exposure_view) = create_exposure_target(&device, &queue);
                ViewExposureCache {
                    params_buf,
                    state_buf,
                    exposure_tex,
                    exposure_view,
                    meter_bind_groups: Vec::with_capacity(4),
                    reactive_tex: None,
                    reactive_bind_groups: Vec::with_capacity(4),
                    reactive_written: false,
                }
            });

        if frame.reactive_mask {
            if entry
                .reactive_tex
                .as_ref()
                .is_none_or(|(_, _, sz)| *sz != vp_size)
            {
                entry.reactive_tex = Some(create_reactive_target(&device, vp_size));
                entry.reactive_bind_groups.clear();
                entry.reactive_written = false;
            }
        } else if entry.reactive_tex.is_some() {
            entry.reactive_tex = None;
            entry.reactive_bind_groups.clear();
            entry.reactive_written = false;
        }

        commands.entity(entity).insert(PreNeuralInputs {
            exposure_view: frame.metered.then(|| entry.exposure_view.clone()),
            reactive_mask_view: entry.reactive_tex.as_ref().map(|(_, v, _)| v.clone()),
            exposure_texture: frame.metered.then(|| entry.exposure_tex.clone()),
            reactive_mask_texture: entry.reactive_tex.as_ref().map(|(t, _, _)| t.clone()),
        });
    }
}

struct ViewExposureCache {
    params_buf: Buffer,
    state_buf: Buffer,
    exposure_tex: Texture,
    exposure_view: TextureView,
    meter_bind_groups: Vec<(TextureViewId, BindGroup)>,
    reactive_tex: Option<(Texture, TextureView, UVec2)>,
    reactive_bind_groups: Vec<(TextureViewId, BindGroup)>,
    reactive_written: bool,
}

fn view_bounds(
    camera: &ExtractedCamera,
    target: &ViewTarget,
    resolution: Option<&MainPassResolutionOverride>,
) -> ([f32; 4], UVec2) {
    let tex_size = target.main_texture().size();
    match Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution) {
        Some(vp) => (
            [
                vp.physical_position.x as f32,
                vp.physical_position.y as f32,
                vp.physical_size.x.max(1) as f32,
                vp.physical_size.y.max(1) as f32,
            ],
            UVec2::new(vp.physical_size.x.max(1), vp.physical_size.y.max(1)),
        ),
        None => (
            [
                0.0,
                0.0,
                tex_size.width.max(1) as f32,
                tex_size.height.max(1) as f32,
            ],
            UVec2::new(tex_size.width.max(1), tex_size.height.max(1)),
        ),
    }
}

fn create_exposure_target(device: &RenderDevice, queue: &RenderQueue) -> (Texture, TextureView) {
    let tex = device.create_texture(&TextureDescriptor {
        label: Some("pre_neural_exposure"),
        size: Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::R32Float,
        usage: TextureUsages::STORAGE_BINDING
            | TextureUsages::TEXTURE_BINDING
            | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    // Initialize to neutral 1.0 so Frame 1 never reads 0.0 before `meter_exposure` runs.
    queue.write_texture(
        tex.as_image_copy(),
        &1.0f32.to_le_bytes(),
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&TextureViewDescriptor::default());
    (tex, view)
}

fn create_reactive_target(device: &RenderDevice, size: UVec2) -> (Texture, TextureView, UVec2) {
    let clamped = UVec2::new(size.x.max(1), size.y.max(1));
    let tex = device.create_texture(&TextureDescriptor {
        label: Some("pre_neural_reactive_mask"),
        size: Extent3d {
            width: clamped.x,
            height: clamped.y,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::R8Unorm,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&TextureViewDescriptor::default());
    (tex, view, clamped)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn pass(
    view: ViewQuery<
        (
            &ExtractedView,
            &ExtractedCamera,
            &ViewTarget,
            Option<&MainPassResolutionOverride>,
        ),
        With<MeteredExposureEnabled>,
    >,
    frame: Res<ExposureFrame>,
    pipeline: Res<Pipeline>,
    compiled: Res<crate::pipelines::Compiled>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut caches: ResMut<ExposureCaches>,
    mut ctx: RenderContext,
) {
    let (extracted, camera, target, resolution) = view.into_inner();
    if !camera.hdr || (!frame.metered && !frame.reactive_mask) {
        return;
    }
    let Some(entry) = caches.0.get_mut(&extracted.retained_view_entity) else {
        return;
    };

    let (vp_bounds, _vp_size) = view_bounds(camera, target, resolution);
    let mut param_bytes = [0u8; PARAMS_BYTES];
    let values = [
        vp_bounds[0],
        vp_bounds[1],
        vp_bounds[2],
        vp_bounds[3],
        frame.dt,
        KEY_VALUE,
        if frame.reset { 1.0 } else { 0.0 },
        REACTIVE_THRESHOLD,
    ];
    for (idx, val) in values.into_iter().enumerate() {
        param_bytes[idx * 4..(idx + 1) * 4].copy_from_slice(&val.to_le_bytes());
    }
    queue.write_buffer(&entry.params_buf, 0, &param_bytes);

    let scene_view = target.main_texture_view();
    let scene_id = scene_view.id();
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "pre_neural_exposure");

    if frame.metered
        && let Some(meter_pipe) = compiled.compute(&cache, pipeline.meter_pipeline)
    {
        let meter_bg = if let Some(pos) = entry
            .meter_bind_groups
            .iter()
            .position(|(id, _)| *id == scene_id)
        {
            let last = entry.meter_bind_groups.len() - 1;
            if pos != last {
                entry.meter_bind_groups.swap(pos, last);
            }
            &entry.meter_bind_groups[last].1
        } else {
            if entry.meter_bind_groups.len() >= 4 {
                entry.meter_bind_groups.remove(0);
            }
            let _ = &entry.exposure_tex;
            entry.meter_bind_groups.push((
                scene_id,
                device.create_bind_group(
                    "exposure_meter",
                    &cache.get_bind_group_layout(&pipeline.meter_layout),
                    &BindGroupEntries::sequential((
                        scene_view,
                        entry.params_buf.as_entire_binding(),
                        entry.state_buf.as_entire_binding(),
                        &entry.exposure_view,
                    )),
                ),
            ));
            &entry.meter_bind_groups[entry.meter_bind_groups.len() - 1].1
        };

        let mut cpass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some("exposure_meter"),
                timestamp_writes: None,
            });
        cpass.set_pipeline(meter_pipe);
        cpass.set_bind_group(0, meter_bg, &[]);
        cpass.dispatch_workgroups(1, 1, 1);
    }

    if frame.reactive_mask
        && let Some(reactive_pipe) = compiled.render(&cache, pipeline.reactive_pipeline)
    {
        let reactive_bg = if let Some(pos) = entry
            .reactive_bind_groups
            .iter()
            .position(|(id, _)| *id == scene_id)
        {
            let last = entry.reactive_bind_groups.len() - 1;
            if pos != last {
                entry.reactive_bind_groups.swap(pos, last);
            }
            &entry.reactive_bind_groups[last].1
        } else {
            if entry.reactive_bind_groups.len() >= 4 {
                entry.reactive_bind_groups.remove(0);
            }
            entry.reactive_bind_groups.push((
                scene_id,
                device.create_bind_group(
                    "reactive_mask",
                    &cache.get_bind_group_layout(&pipeline.reactive_layout),
                    &BindGroupEntries::sequential((
                        scene_view,
                        entry.params_buf.as_entire_binding(),
                    )),
                ),
            ));
            &entry.reactive_bind_groups[entry.reactive_bind_groups.len() - 1].1
        };

        if let Some((_, reactive_view, _)) = entry.reactive_tex.as_ref() {
            let mut rpass = ctx
                .command_encoder()
                .begin_render_pass(&RenderPassDescriptor {
                    label: Some("pre_neural_reactive_mask"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: reactive_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations::default(),
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            rpass.set_pipeline(reactive_pipe);
            rpass.set_bind_group(0, reactive_bg, &[]);
            rpass.draw(0..3, 0..1);
            entry.reactive_written = true;
        }
    }

    time_span.end(ctx.command_encoder());
}

/// Pure CPU reference matching `exposure.wesl`'s temporal adaptation math.
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub(crate) fn adapted_exposure(
    prev_log: f32,
    target_log: f32,
    dt: f32,
    key_value: f32,
    reset: bool,
) -> (f32, f32) {
    let tau = if target_log > prev_log { 1.4 } else { 2.6 };
    let alpha = 1.0 - (-dt.clamp(0.0, 0.25) / tau).exp();
    let adapted_log = if reset {
        target_log
    } else {
        prev_log + (target_log - prev_log) * alpha
    };
    let ev = (key_value.clamp(0.05, 0.6) / adapted_log.exp2().max(1e-4)).clamp(0.125, 8.0);
    (adapted_log, ev)
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    let neutral = KEY_VALUE.log2();
    let (_, neutral_ev) = adapted_exposure(neutral, neutral, 1.0 / 60.0, KEY_VALUE, false);
    let neutral_ok = (neutral_ev - 1.0).abs() < 1e-4;

    let (snap_log, snap_ev) = adapted_exposure(-4.0, neutral, 1.0 / 60.0, KEY_VALUE, true);
    let reset_ok = (snap_log - neutral).abs() < 1e-5 && (snap_ev - 1.0).abs() < 1e-4;

    let (bright_step, _) = adapted_exposure(-2.0, 0.0, 0.1, KEY_VALUE, false);
    let (dark_step, _) = adapted_exposure(0.0, -2.0, 0.1, KEY_VALUE, false);
    let asym_ok = (bright_step - (-2.0)) > (0.0 - dark_step);

    let (_, hi_ev) = adapted_exposure(0.0, -20.0, 0.1, KEY_VALUE, true);
    let (_, lo_ev) = adapted_exposure(0.0, 20.0, 0.1, KEY_VALUE, true);
    let clamp_ok = (hi_ev - 8.0).abs() < 1e-5 && (lo_ev - 0.125).abs() < 1e-5;

    let guard_ok = crate::rolloff::classic_dlss_guard_active(LightingMode::Classic, true, true)
        && !crate::rolloff::classic_dlss_guard_active(LightingMode::Classic, false, true)
        && !crate::rolloff::classic_dlss_guard_active(LightingMode::Classic, true, false)
        && !crate::rolloff::classic_dlss_guard_active(LightingMode::Enhanced, true, true)
        && !crate::rolloff::classic_dlss_guard_active(LightingMode::Baked, true, true);

    let parsed = crate::render_options::parse_vulkan_extra_exts(
        " VK_NV_cooperative_matrix , , bad\0ext, VK_NV_cooperative_matrix, VK_KHR_foo , notascii_é ",
    );
    let exts_ok = parsed
        == vec![
            "VK_NV_cooperative_matrix".to_string(),
            "VK_KHR_foo".to_string(),
        ];

    #[cfg(dlss)]
    let flags_ok = {
        use dlss_wgpu::DlssFeatureFlags;
        let auto = crate::dlss_pass::feature_flags(false);
        let manual = crate::dlss_pass::feature_flags(true);
        auto.contains(DlssFeatureFlags::AutoExposure)
            && !manual.contains(DlssFeatureFlags::AutoExposure)
            && manual.contains(
                DlssFeatureFlags::LowResolutionMotionVectors
                    | DlssFeatureFlags::InvertedDepth
                    | DlssFeatureFlags::HighDynamicRange,
            )
    };
    #[cfg(not(dlss))]
    let flags_ok = true;

    vec![
        (
            "metered exposure neutral and clamped range",
            check(
                neutral_ok && clamp_ok,
                format!("neutral_ev={neutral_ev}, hi_ev={hi_ev}, lo_ev={lo_ev}"),
            ),
        ),
        (
            "metered exposure reset and asymmetric adaptation",
            check(
                reset_ok && asym_ok,
                format!("reset_ok={reset_ok}, asym_ok={asym_ok}"),
            ),
        ),
        (
            "classic dlss linear guard gating",
            check(guard_ok, format!("guard_ok={guard_ok}")),
        ),
        (
            "vulkan extra extension parser",
            check(exts_ok, format!("parsed={parsed:?}")),
        ),
        (
            "dlss manual exposure feature flags",
            check(flags_ok, format!("flags_ok={flags_ok}")),
        ),
    ]
}
