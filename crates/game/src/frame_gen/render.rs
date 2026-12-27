//! Main-world gate & render-world extraction/capture systems for FSR 3.1 Frame
//! Generation (`FrameGenPlugin`).

use std::sync::atomic::Ordering;

use bevy::camera::MainPassResolutionOverride;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::log::{info, warn};
use bevy::prelude::*;
use bevy::render::camera::TemporalJitter;
use bevy::render::renderer::{RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue};
use bevy::render::view::ExtractedView;
use bevy::render::view::screenshot::Screenshot;
use bevy::render::view::window::frame_gen::PrimaryWindowPresenter;
use bevy::render::{Extract, ExtractSchedule, RenderApp};
use bevy::window::PrimaryWindow;

use super::compose::{FgComposeSnapshot, FgDeferredNoise};
use super::gate::{FgFrameAction, GateInputs, evaluate_gate};
use super::presenter::{FgAsyncKick, FgBridge, FgPresenter, PendingFgFrame};
use super::worker::CameraBasis;
use super::{ActiveFrameGen, FrameGenStatus};

pub struct FrameGenPlugin;

#[derive(Resource, Default)]
struct PrevGateState {
    was_enabled: bool,
    was_generating_or_reset: bool,
    last_window: UVec2,
    last_aa: Option<crate::temporal::Antialias>,
    last_lighting: Option<crate::rolloff::LightingMode>,
    last_vsync: Option<bool>,
    warned_conflict: bool,
}

#[derive(Resource, Clone)]
struct RenderFgBridge(FgBridge);

#[derive(Resource, Clone)]
struct RenderFgKick(FgAsyncKick);

impl Plugin for FrameGenPlugin {
    fn build(&self, app: &mut App) {
        let status = FrameGenStatus::default();
        let bridge = FgBridge::default();
        let ui_snapshot = FgComposeSnapshot::default();
        let deferred_noise = FgDeferredNoise::default();

        app.insert_resource(status.clone())
            .init_resource::<ActiveFrameGen>()
            .init_resource::<PrevGateState>()
            .add_systems(
                PostUpdate,
                declare_prepass_needs.in_set(crate::prepasses::DeclarePrepassNeeds),
            )
            .add_systems(
                PostUpdate,
                update_gate
                    .after(crate::temporal::Applied)
                    .after(crate::fade_view::FadeSet),
            )
            .add_systems(Last, super::tell::tell.after(crate::temporal::Applied));

        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .insert_resource(status)
            .insert_resource(ActiveFrameGen::default())
            .insert_resource(RenderFgBridge(bridge))
            .insert_resource(ui_snapshot)
            .insert_resource(deferred_noise)
            .add_systems(ExtractSchedule, extract)
            .add_systems(
                RenderGraph,
                capture_and_kick.in_set(RenderGraphSystems::Begin),
            );
    }

    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let device = render_app
            .world()
            .resource::<RenderDevice>()
            .wgpu_device()
            .clone();
        let queue: wgpu::Queue = (**render_app.world().resource::<RenderQueue>()).clone();
        let required = sp_fidelity_wgpu::required_features();
        let supported = device.features().contains(required);
        let status = render_app.world().resource::<FrameGenStatus>().clone();
        status.set_supported(supported);
        info!(
            "fsr_fg: device supports FSR 3.1 frame generation: {} (missing: {:?}, f16: {})",
            supported,
            required - device.features(),
            device.features().contains(wgpu::Features::SHADER_F16),
        );
        if !supported {
            return;
        }
        let pipeline_cache = render_app
            .world()
            .get_resource::<crate::pipeline_disk_cache::SharedPipelineCache>()
            .map(crate::pipeline_disk_cache::SharedPipelineCache::wgpu_cache);
        let bridge = render_app.world().resource::<RenderFgBridge>().0.clone();
        let ui_snapshot = render_app.world().resource::<FgComposeSnapshot>().clone();
        let deferred_noise = render_app.world().resource::<FgDeferredNoise>().clone();
        let presenter = FgPresenter::new(
            device,
            queue,
            pipeline_cache,
            status,
            bridge,
            ui_snapshot,
            deferred_noise,
        );
        let kick = presenter.async_kick();
        render_app.world_mut().insert_resource(RenderFgKick(kick));
        render_app
            .world_mut()
            .insert_resource(PrimaryWindowPresenter(Some(Box::new(presenter))));
    }
}

/// Declares `Need::TEMPORAL` (full depth + motion prepass) whenever frame
/// generation is enabled on native `Msaa(1)` so optical flow + interpolation
/// always receive single-sample depth and motion vectors.
fn declare_prepass_needs(
    display: Option<Res<crate::display::Display>>,
    temporal: Option<Res<crate::temporal::Temporal>>,
    status: Res<FrameGenStatus>,
    headless: Option<Res<crate::scene::Headless>>,
    mut needs: ResMut<crate::prepasses::PrepassNeeds>,
) {
    let wanted = display.as_deref().is_some_and(|d| d.frame_gen.enabled())
        && !headless.as_deref().is_some_and(|h| h.0)
        && status.supported()
        && status.failure().is_none();
    if !wanted {
        return;
    }
    let single_sample = temporal
        .as_deref()
        .is_none_or(|t| t.used.msaa() == Msaa::Off);
    if single_sample {
        needs.declare("FSR Frame Generation", crate::prepasses::Need::TEMPORAL);
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct GateResources<'w> {
    display: Option<Res<'w, crate::display::Display>>,
    temporal: Option<Res<'w, crate::temporal::Temporal>>,
    lighting: Option<Res<'w, crate::rolloff::LightingMode>>,
    status: Res<'w, FrameGenStatus>,
    headless: Option<Res<'w, crate::scene::Headless>>,
    upscalers: Option<Res<'w, crate::reshade::ExternalUpscalers>>,
    loading: Option<Res<'w, crate::sim_host::Loading>>,
    movie: Option<Res<'w, crate::movie_view::Showing>>,
    splash: Option<Res<'w, crate::splash::SplashShowing>>,
    presented: Option<Res<'w, crate::sim_host::PresentedSnapshot>>,
    ui_open: Option<Res<'w, crate::ui_view::UiOpen>>,
    photo_mode: Option<Res<'w, crate::photo_mode::PhotoMode>>,
    temporal_cut: Option<Res<'w, crate::temporal::TemporalCut>>,
    gpu_load: Option<Res<'w, crate::gpu_load::GpuLoad>>,
    time: Res<'w, Time<Real>>,
}

#[allow(clippy::too_many_arguments)]
fn update_gate(
    res: GateResources<'_>,
    windows: Query<&Window, With<PrimaryWindow>>,
    scene_cameras: Query<&Camera, crate::lifecycle_view::SceneCamera>,
    ui_composites: Query<&crate::ui_composite::UiComposite>,
    screenshots: Query<(), With<Screenshot>>,
    mut active: ResMut<ActiveFrameGen>,
    mut prev: ResMut<PrevGateState>,
) {
    let enabled = res
        .display
        .as_deref()
        .is_some_and(|d| d.frame_gen.enabled());
    if enabled {
        let scene_gpu = res
            .gpu_load
            .as_deref()
            .and_then(|load| load.recent_spread(0.5))
            .map(|spread| f64::from(spread.p50));
        res.status.set_scene_gpu_ms(scene_gpu);
    }
    if enabled && !prev.was_enabled {
        res.status.retry();
    }
    prev.was_enabled = enabled;
    let conflict = res
        .upscalers
        .as_deref()
        .is_some_and(|u| u.optiscaler || u.dlss_fg);
    if enabled && conflict && !prev.warned_conflict {
        prev.warned_conflict = true;
        warn!(
            target: "display",
            "FSR 3.1 frame generation is disabled while OptiScaler or external DLSS Frame Generation is loaded"
        );
    }

    let msaa_samples = res.temporal.as_deref().map_or(1, |t| match t.used.msaa() {
        Msaa::Off => 1,
        Msaa::Sample2 => 2,
        Msaa::Sample4 => 4,
        Msaa::Sample8 => 8,
    });
    let window = windows.iter().next();
    let win_size = window.map_or(UVec2::ZERO, |w| w.resolution.physical_size());
    let focused = window.is_some_and(|w| w.focused);

    let fade_alpha = res
        .presented
        .as_deref()
        .map_or(0.0, |p| crate::fade_view::covered(&p.0));

    let (world_still_active, bare_capture) = ui_composites
        .iter()
        .next()
        .map_or((false, false), |u| (u.uses_still(), u.bare));

    let has_scene_camera = scene_cameras.iter().any(|c| c.is_active);
    let cur_aa = res.temporal.as_deref().map(|t| t.used);
    let cur_lighting = res.lighting.as_deref().copied();
    let cur_vsync = res.display.as_deref().map(|d| d.vsync);
    let config_or_size_changed = prev.last_window != win_size
        || prev.last_aa != cur_aa
        || prev.last_lighting != cur_lighting
        || prev.last_vsync != cur_vsync;

    let inputs = GateInputs {
        enabled_in_settings: enabled,
        device_supported: res.status.supported(),
        worker_failed: res.status.failure().is_some(),
        msaa_samples,
        headless: res.headless.as_deref().is_some_and(|h| h.0),
        external_fg_conflict: conflict,
        loading_active: res.loading.as_deref().is_some_and(|l| l.active),
        movie_or_splash_active: res.movie.as_deref().is_some_and(|m| m.0)
            || res.splash.as_deref().is_some_and(|s| s.0),
        fade_alpha,
        ui_open: res.ui_open.as_deref().is_some_and(|o| o.is_open),
        world_still_active,
        window_focused: focused,
        window_width: win_size.x,
        window_height: win_size.y,
        photo_mode_stopped: res.photo_mode.as_deref().is_some_and(|p| p.is_stopped()),
        bare_capture,
        screenshot_pending: !screenshots.is_empty(),
        reshade_depth_debug: crate::reshade::depth_debug_enabled(),
        has_scene_camera,
        temporal_cut: res.temporal_cut.as_deref().is_some_and(|c| c.0),
        config_or_size_changed,
        frame_dt_ms: res.time.delta_secs() * 1000.0,
        previous_was_generating_or_reset: prev.was_generating_or_reset,
    };

    let action = evaluate_gate(&inputs);
    let presenter_attached = !matches!(action, FgFrameAction::Disabled);

    prev.was_generating_or_reset =
        matches!(action, FgFrameAction::Generate | FgFrameAction::Reset(_));
    prev.last_window = win_size;
    prev.last_aa = cur_aa;
    prev.last_lighting = cur_lighting;
    prev.last_vsync = cur_vsync;

    active.action = action;
    active.presenter_attached = presenter_attached;
}

fn extract(
    main_active: Extract<Res<ActiveFrameGen>>,
    mut render_active: ResMut<ActiveFrameGen>,
    bridge: Res<RenderFgBridge>,
) {
    *render_active = **main_active;
    bridge
        .0
        .desired_attached
        .store(main_active.presenter_attached, Ordering::Release);
    if !main_active.presenter_attached {
        bridge
            .0
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    } else if !main_active.hudless() {
        // Bypass frame: hand a lightweight Bypass record so presenter presents 1x directly.
        *bridge
            .0
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(PendingFgFrame {
            action: main_active.action,
            depth: None,
            motion_vectors: None,
            distortion_field: None,
            render_size: UVec2::ZERO,
            jitter: Vec2::ZERO,
            motion_scale: Vec2::ZERO,
            frame_time_ms: 16.67,
            camera_near: f32::MAX,
            camera_far: 0.05,
            fov_vertical: 60f32.to_radians(),
            camera: CameraBasis::default(),
        });
    }
}

type CaptureViewItems<'a> = (
    &'a ExtractedView,
    Option<&'a ViewPrepassTextures>,
    Option<&'a MainPassResolutionOverride>,
    Option<&'a TemporalJitter>,
);

/// Captures `SceneCamera`'s depth, motion vectors, camera pose, and timing at
/// `RenderGraphSystems::Begin` and kicks off `"fsr_fg"` command recording
/// asynchronously so all FidelityFX compute passes record in parallel with
/// Bevy's `RenderGraph` instead of blocking `FgPresenter::present`.
fn capture_and_kick(
    views: Query<CaptureViewItems<'_>>,
    active: Res<ActiveFrameGen>,
    bridge: Res<RenderFgBridge>,
    kick: Option<Res<RenderFgKick>>,
    device: Res<RenderDevice>,
    exposure: Option<Res<crate::exposure::ExposureFrame>>,
) {
    if !active.hudless() {
        return;
    }
    for (extracted, prepass, drawn_override, jitter) in &views {
        let Some(prepass) = prepass else {
            continue;
        };
        let (Some(depth), Some(motion)) = (&prepass.depth, &prepass.motion_vectors) else {
            continue;
        };
        let display_size = extracted.viewport.zw();
        if display_size.x < 2 || display_size.y < 2 {
            continue;
        }
        let render_size = drawn_override.map_or(display_size, |d| d.0);
        if render_size.x < 2 || render_size.y < 2 {
            continue;
        }
        let jitter_offset = jitter.map_or(Vec2::ZERO, |j| -j.offset);
        let frame_time_ms = exposure
            .as_deref()
            .filter(|e| e.dt > 0.0)
            .map_or(1000.0 / 60.0, |e| (e.dt * 1000.0).max(0.1));
        let clip_from_view = extracted.clip_from_view;
        let world_from_view = extracted.world_from_view;
        let camera = CameraBasis {
            position: world_from_view.translation(),
            right: world_from_view.right().as_vec3(),
            up: world_from_view.up().as_vec3(),
            forward: world_from_view.forward().as_vec3(),
        };
        let pending = PendingFgFrame {
            action: active.action,
            depth: Some(wgpu::Texture::clone(&depth.texture.texture)),
            motion_vectors: Some(wgpu::Texture::clone(&motion.texture.texture)),
            distortion_field: None,
            render_size,
            jitter: jitter_offset,
            motion_scale: -render_size.as_vec2(),
            frame_time_ms,
            camera_near: f32::MAX,
            camera_far: clip_from_view.w_axis.z,
            fov_vertical: 2.0 * (1.0 / clip_from_view.y_axis.y).atan(),
            camera,
        };
        if kick
            .as_deref()
            .is_some_and(|k| k.0.try_start_async(device.wgpu_device(), &pending))
        {
            return;
        }
        *bridge
            .0
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(pending);
        return;
    }
}
