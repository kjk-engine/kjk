//! Custom DLSS Super Resolution plugin wiring `PreNeuralInputs` (`exposure`
//! and `bias` reactive mask) into `dlss_wgpu`.
//!
//! Replaces `bevy::anti_alias::dlss::DlssPlugin` (while keeping `DlssInitPlugin`
//! and Bevy's `Dlss<DlssSuperResolutionFeature>` component) so setting
//! `KJK_DLSS_EXPOSURE=metered` or `KJK_DLSS_REACTIVE_MASK=1` hands the GPU
//! textures computed in [`crate::exposure::PreNeuralSlot`] directly to NGX /
//! OptiScaler.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bevy::anti_alias::dlss::{
    Dlss, DlssFeature, DlssPerfQualityMode, DlssProjectId, DlssRayReconstructionFeature,
    DlssRayReconstructionSupported, DlssSuperResolutionFeature, DlssSuperResolutionSupported,
};
use bevy::camera::{
    Camera3d, CameraMainTextureUsages, Hdr, MainPassResolutionOverride, Projection,
};
use bevy::core_pipeline::prepass::{DepthPrepass, MotionVectorPrepass};
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::camera::{MipBias, TemporalJitter};
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::render_resource::TextureUsages;
use bevy::render::renderer::raw_vulkan_init::AdditionalVulkanFeatures;
use bevy::render::renderer::{RenderAdapter, RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::sync_world::RenderEntity;
use bevy::render::view::{ExtractedView, ViewTarget, prepare_view_targets};
use bevy::render::{ExtractSchedule, MainWorld, Render, RenderApp, RenderSystems};
use dlss_wgpu::DlssFeatureFlags;
use dlss_wgpu::super_resolution::{
    DlssSuperResolution, DlssSuperResolutionExposure, DlssSuperResolutionRenderParameters,
};

use crate::exposure::{ExposureCaches, ExposureFrame, MeteredExposureEnabled, PreNeuralInputs};

type SharedDlssSdk = Arc<OnceLock<Option<Arc<Mutex<dlss_wgpu::DlssSdk>>>>>;

#[derive(Resource)]
struct DlssSdk(SharedDlssSdk);

/// Shared health state for DLSS super-resolution: if NGX context creation or
/// rendering fails at runtime (e.g. driver fault, low VRAM, or rapid window
/// state changes), `DlssStatus::fail` records the failure so `temporal::choose`
/// falls back to TAA / kjk's own upscaler instead of panicking.
#[derive(Resource, Clone, Default)]
pub(crate) struct DlssStatus(Arc<AtomicBool>);

impl DlssStatus {
    pub(crate) fn failed(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    pub(crate) fn fail(&self, reason: impl std::fmt::Display) {
        if !self.0.swap(true, Ordering::AcqRel) {
            warn!(
                target: "display",
                "DLSS super resolution failed ({reason}); falling back to TAA"
            );
        }
    }

    pub(crate) fn retry(&self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Resource)]
struct PendingDlssInit {
    slot: SharedDlssSdk,
    ray_reconstruction_supported: bool,
}

fn poll_dlss_init(mut commands: Commands, pending: Res<PendingDlssInit>) {
    let Some(result) = pending.slot.get() else {
        return;
    };
    if result.is_some() {
        commands.insert_resource(DlssSuperResolutionSupported);
        if pending.ray_reconstruction_supported {
            commands.insert_resource(DlssRayReconstructionSupported);
        }
    } else {
        info!("DLSS is not supported on this system");
    }
    commands.remove_resource::<PendingDlssInit>();
}

#[derive(Component)]
pub(crate) struct KjkDlssRenderContext {
    context: Mutex<DlssSuperResolution>,
    perf_quality_mode: DlssPerfQualityMode,
    feature_flags: DlssFeatureFlags,
}

/// Drops in for `bevy::anti_alias::dlss::DlssPlugin` with `PreNeuralInputs`
/// forwarding.
#[derive(Default)]
pub(crate) struct KjkDlssPlugin;

impl Plugin for KjkDlssPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DlssStatus>()
            .register_type::<Dlss<DlssSuperResolutionFeature>>()
            .register_type::<Dlss<DlssRayReconstructionFeature>>();
    }

    fn finish(&self, app: &mut App) {
        let (super_resolution_supported, ray_reconstruction_supported) = {
            let features = app
                .sub_app_mut(RenderApp)
                .world()
                .resource::<AdditionalVulkanFeatures>();
            (
                features.has::<DlssSuperResolutionSupported>(),
                features.has::<DlssRayReconstructionSupported>(),
            )
        };
        if !super_resolution_supported {
            return;
        }

        let wgpu_device = {
            let render_world = app.sub_app(RenderApp).world();
            render_world
                .resource::<RenderDevice>()
                .wgpu_device()
                .clone()
        };
        let project_id = app
            .world()
            .get_resource::<DlssProjectId>()
            .expect("The `dlss` feature is enabled, but DlssProjectId was not added before KjkDlssPlugin.")
            .0;
        let wants_dlss = app
            .world()
            .get_resource::<crate::temporal::Temporal>()
            .is_some_and(|t| {
                matches!(
                    t.asked,
                    crate::temporal::Antialias::Upscale(crate::temporal::Upscaler::Dlss, _)
                )
            });
        let slot: SharedDlssSdk = Arc::new(OnceLock::new());
        if wants_dlss {
            let Ok(dlss_sdk) = crate::launch_times::timed("app/dlss sdk", || {
                dlss_wgpu::DlssSdk::new(project_id, wgpu_device)
            }) else {
                info!("DLSS is not supported on this system");
                return;
            };
            let _ = slot.set(Some(dlss_sdk));
            app.insert_resource(DlssSuperResolutionSupported);
            if ray_reconstruction_supported {
                app.insert_resource(DlssRayReconstructionSupported);
            }
        } else {
            let bg_slot = Arc::clone(&slot);
            std::thread::spawn(move || {
                let sdk = dlss_wgpu::DlssSdk::new(project_id, wgpu_device).ok();
                let _ = bg_slot.set(sdk);
            });
            app.insert_resource(PendingDlssInit {
                slot: Arc::clone(&slot),
                ray_reconstruction_supported,
            })
            .add_systems(
                Update,
                poll_dlss_init.run_if(resource_exists::<PendingDlssInit>),
            );
        }

        let status = app.world().resource::<DlssStatus>().clone();
        app.sub_app_mut(RenderApp)
            .insert_resource(DlssSdk(slot))
            .insert_resource(status)
            .add_systems(ExtractSchedule, extract_dlss)
            .add_systems(
                Render,
                prepare_dlss
                    .in_set(RenderSystems::PrepareViews)
                    .before(prepare_view_targets),
            )
            .add_systems(
                Core3d,
                dlss_super_resolution
                    .in_set(Core3dSystems::EarlyPostProcess)
                    .after(crate::exposure::PreNeuralSlot),
            );
    }
}

/// Computes NGX super-resolution feature flags for automatic vs manual metered
/// exposure.
pub(crate) fn feature_flags(manual_exposure: bool) -> DlssFeatureFlags {
    let mut flags = DlssFeatureFlags::LowResolutionMotionVectors
        | DlssFeatureFlags::InvertedDepth
        | DlssFeatureFlags::HighDynamicRange;
    if !manual_exposure {
        flags |= DlssFeatureFlags::AutoExposure;
    }
    flags
}

fn extract_dlss(
    mut commands: Commands,
    mut main_world: ResMut<MainWorld>,
    cleanup_query: Query<Has<Dlss<DlssSuperResolutionFeature>>>,
) {
    let mut cameras_3d = main_world.query_filtered::<(
        RenderEntity,
        &Camera,
        &Projection,
        Option<&mut Dlss<DlssSuperResolutionFeature>>,
    ), With<Hdr>>();

    for (entity, camera, camera_projection, dlss) in cameras_3d.iter_mut(&mut main_world) {
        let Ok(mut entity_commands) = commands.get_entity(entity) else {
            continue;
        };
        if let Some(mut dlss) = dlss
            && camera_projection.is_perspective()
        {
            // Keep `KjkDlssRenderContext` and `MainPassResolutionOverride` alive when
            // `camera.is_active` is false (e.g. opaque full-screen menu covering the
            // viewport) so reopening the 3D scene resets DLSS history via `temporal::cut`
            // instead of paying to rebuild the NGX context.
            if camera.is_active {
                entity_commands.insert(dlss.clone());
                dlss.reset = false;
            }
        } else if cleanup_query.get(entity) == Ok(true) {
            entity_commands.remove::<(
                Dlss<DlssSuperResolutionFeature>,
                KjkDlssRenderContext,
                MainPassResolutionOverride,
            )>();
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn prepare_dlss(
    mut query: Query<
        (
            Entity,
            &ExtractedView,
            &Dlss<DlssSuperResolutionFeature>,
            &mut Camera3d,
            &mut CameraMainTextureUsages,
            &mut TemporalJitter,
            &mut MipBias,
            Has<MeteredExposureEnabled>,
            Option<&mut KjkDlssRenderContext>,
        ),
        (
            With<Camera3d>,
            With<TemporalJitter>,
            With<DepthPrepass>,
            With<MotionVectorPrepass>,
        ),
    >,
    dlss_sdk: Res<DlssSdk>,
    dlss_status: Res<DlssStatus>,
    exposure_frame: Option<Res<ExposureFrame>>,
    render_device: Res<RenderDevice>,
    render_queue: Res<RenderQueue>,
    frame_count: Res<FrameCount>,
    mut commands: Commands,
) {
    if dlss_status.failed() {
        for (entity, .., dlss_context) in &query {
            if dlss_context.is_some() {
                commands.entity(entity).remove::<KjkDlssRenderContext>();
            }
        }
        return;
    }
    let Some(sdk) = dlss_sdk.0.get().and_then(Option::as_ref) else {
        return;
    };
    let metered = exposure_frame.is_some_and(|frame| frame.metered);
    for (
        entity,
        view,
        dlss,
        mut camera_3d,
        mut camera_main_texture_usages,
        mut temporal_jitter,
        mut mip_bias,
        has_metered,
        mut dlss_context,
    ) in &mut query
    {
        camera_main_texture_usages.0 |= TextureUsages::STORAGE_BINDING;

        let mut depth_texture_usages = TextureUsages::from(camera_3d.depth_texture_usages);
        depth_texture_usages |= TextureUsages::TEXTURE_BINDING;
        camera_3d.depth_texture_usages = depth_texture_usages.into();

        let upscaled_resolution = view.viewport.zw();
        let dlss_feature_flags = feature_flags(metered && has_metered);

        match dlss_context.as_deref_mut() {
            Some(dlss_context)
                if upscaled_resolution
                    == DlssSuperResolutionFeature::upscaled_resolution(
                        &dlss_context
                            .context
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                    )
                    && dlss.perf_quality_mode == dlss_context.perf_quality_mode
                    && dlss_feature_flags == dlss_context.feature_flags =>
            {
                let dlss_context = dlss_context
                    .context
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let render_resolution =
                    DlssSuperResolutionFeature::render_resolution(&dlss_context);
                temporal_jitter.offset = DlssSuperResolutionFeature::suggested_jitter(
                    &dlss_context,
                    frame_count.0,
                    render_resolution,
                );
            }
            _ => {
                let dlss_context = match DlssSuperResolutionFeature::new_context(
                    upscaled_resolution,
                    dlss.perf_quality_mode,
                    dlss_feature_flags,
                    Arc::clone(sdk),
                    &render_device,
                    &render_queue,
                ) {
                    Ok(context) => context,
                    Err(error) => {
                        dlss_status.fail(error);
                        commands.entity(entity).remove::<KjkDlssRenderContext>();
                        continue;
                    }
                };

                // The frame NVIDIA recommends for the mode. Versions of
                // `dlss_wgpu` before 6.0.1 returned the smallest frame the
                // runtime accepts. The jitter's cycle and this frame's mip
                // bias are worked out from it. `temporal::drawn_size` then
                // sets the frame the camera draws to kjk's own size for
                // the mode.
                let render_resolution =
                    DlssSuperResolutionFeature::render_resolution(&dlss_context);
                temporal_jitter.offset = DlssSuperResolutionFeature::suggested_jitter(
                    &dlss_context,
                    frame_count.0,
                    render_resolution,
                );
                mip_bias.0 = DlssSuperResolutionFeature::suggested_mip_bias(
                    &dlss_context,
                    render_resolution,
                );

                commands.entity(entity).insert((
                    KjkDlssRenderContext {
                        context: Mutex::new(dlss_context),
                        perf_quality_mode: dlss.perf_quality_mode,
                        feature_flags: dlss_feature_flags,
                    },
                    MainPassResolutionOverride(render_resolution),
                ));
            }
        }
    }
}

type DlssViewItems<'a> = (
    &'a ExtractedView,
    &'a Dlss<DlssSuperResolutionFeature>,
    &'a KjkDlssRenderContext,
    &'a MainPassResolutionOverride,
    &'a TemporalJitter,
    &'a ViewTarget,
    &'a bevy::core_pipeline::prepass::ViewPrepassTextures,
    Option<&'a PreNeuralInputs>,
);

#[allow(clippy::too_many_arguments)]
fn dlss_super_resolution(
    view: ViewQuery<DlssViewItems<'_>>,
    adapter: Res<RenderAdapter>,
    dlss_status: Res<DlssStatus>,
    exposure_frame: Option<Res<ExposureFrame>>,
    exposure_caches: Option<Res<ExposureCaches>>,
    mut ctx: RenderContext,
) {
    if dlss_status.failed() {
        for (entity, .., dlss_context) in &query {
            if dlss_context.is_some() {
                commands.entity(entity).remove::<KjkDlssRenderContext>();
            }
        }
        return;
    }
    let (
        extracted,
        dlss,
        dlss_context,
        resolution_override,
        temporal_jitter,
        view_target,
        prepass_textures,
        pre_neural,
    ) = view.into_inner();

    let (Some(prepass_depth_texture), Some(prepass_motion_vectors_texture)) =
        (&prepass_textures.depth, &prepass_textures.motion_vectors)
    else {
        return;
    };

    let exposure = if !dlss_context
        .feature_flags
        .contains(DlssFeatureFlags::AutoExposure)
        && let Some(exposure_view) = pre_neural.and_then(|inputs| inputs.exposure_view.as_ref())
    {
        DlssSuperResolutionExposure::Manual {
            exposure: exposure_view,
            exposure_scale: None,
            pre_exposure: Some(1.0),
        }
    } else {
        DlssSuperResolutionExposure::Automatic
    };

    let bias = if exposure_frame.is_some_and(|frame| frame.reactive_mask)
        && exposure_caches
            .as_ref()
            .is_some_and(|caches| caches.reactive_ready(extracted.retained_view_entity))
    {
        pre_neural.and_then(|inputs| inputs.reactive_mask_view.as_deref())
    } else {
        None
    };

    let view_target = view_target.post_process_write();
    let render_resolution = resolution_override.0;
    let render_parameters = DlssSuperResolutionRenderParameters {
        color: view_target.source,
        depth: &prepass_depth_texture.texture.default_view,
        motion_vectors: &prepass_motion_vectors_texture.texture.default_view,
        exposure,
        bias,
        dlss_output: view_target.destination,
        reset: dlss.reset,
        jitter_offset: (-temporal_jitter.offset).to_array(),
        partial_texture_size: Some(render_resolution.to_array()),
        motion_vector_scale: Some((-render_resolution.as_vec2()).to_array()),
    };

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "dlss_super_resolution");

    let mut dlss_context = dlss_context
        .context
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dlss_command_buffer =
        match dlss_context.render(render_parameters, ctx.command_encoder(), &adapter) {
            Ok(buffer) => buffer,
            Err(error) => {
                dlss_status.fail(error);
                time_span.end(ctx.command_encoder());
                return;
            }
        };

    ctx.add_command_buffer(dlss_command_buffer);
    time_span.end(ctx.command_encoder());
}
