//! FSR's side of the render world: the camera's size and jitter, the
//! requests to the FSR thread (`worker`), and the pass that adds the thread's
//! command buffer to the frame.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use bevy::camera::MainPassResolutionOverride;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::render::camera::TemporalJitter;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::sync_world::RenderEntity;
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use sp_fidelity::fsr3upscaler::{
    FFX_FSR3UPSCALER_ENABLE_AUTO_EXPOSURE, FFX_FSR3UPSCALER_ENABLE_DEPTH_INFINITE,
    FFX_FSR3UPSCALER_ENABLE_DEPTH_INVERTED, FFX_FSR3UPSCALER_ENABLE_HIGH_DYNAMIC_RANGE,
    ffx_fsr3_upscaler_get_jitter_offset, ffx_fsr3_upscaler_get_jitter_phase_count,
};

use super::worker::{self, ContextKey, ContextReply, Dispatch, DispatchReply, Request};
use super::{Contexts, Fsr, FsrStarting, FsrStatus};

/// Timestamp pairs FSR's passes can write in a frame (`KJK_PASS_TIMES=1`).
const TIMED_PASSES: u32 = 24;

/// How many dispatches the mean wait for the FSR thread is taken over.
const WAIT_WINDOW: u32 = 600;

pub struct FsrPlugin;

impl Plugin for FsrPlugin {
    fn build(&self, app: &mut App) {
        let status = FsrStatus::default();
        app.insert_resource(status.clone())
            .add_systems(First, settle_resets)
            .add_systems(Last, super::tell::tell.after(crate::temporal::Applied));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .insert_resource(status)
            .add_systems(ExtractSchedule, extract)
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareViews))
            .add_systems(
                Core3d,
                upscale
                    .in_set(Core3dSystems::EarlyPostProcess)
                    .after(crate::exposure::PreNeuralSlot),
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
        let queue = (**render_app
            .world()
            .resource::<bevy::render::renderer::RenderQueue>())
        .clone();
        let pipeline_cache = render_app
            .world()
            .get_resource::<crate::pipeline_disk_cache::SharedPipelineCache>()
            .map(crate::pipeline_disk_cache::SharedPipelineCache::wgpu_cache);
        log_device(&device);
        let (requests, worker_requests) = channel();
        let (worker_contexts, contexts) = channel();
        let (worker_dispatches, dispatches) = channel();
        worker::spawn(
            device,
            queue,
            pipeline_cache,
            worker_requests,
            worker_contexts,
            worker_dispatches,
        );
        render_app.insert_resource(FsrWorker {
            requests,
            state: Mutex::new(WorkerState {
                contexts,
                dispatches,
                known: Contexts::default(),
                attempt: 0,
                said_waiting: false,
                errors: 0,
                dispatched: 0,
                waited_ms: 0.0,
            }),
        });
    }
}

/// What the port asks of the device, and what Bevy's device has
/// (`kjk-artifacts/fsr-trial/device.md`, question A).
fn log_device(device: &wgpu::Device) {
    let features = device.features();
    let required = sp_fidelity_wgpu::required_features();
    info!(
        "fsr: the device has the features the port asks for: {}. Missing: {:?}. The port would ask for {:?}. Resource set {:?}. 16-bit shaders: {}. Storage textures a shader stage: {} (FSR {} needs {:?}).",
        features.contains(required),
        required - features,
        sp_fidelity_wgpu::features_for(features),
        sp_fidelity_wgpu::resource_set(features),
        features.contains(wgpu::Features::SHADER_F16),
        device.limits().max_storage_textures_per_shader_stage,
        worker::version(),
        sp_fidelity_wgpu::storage_textures_per_stage(worker::effect()),
    );
    info!(
        "fsr: timestamp queries {}, inside encoders {}, inside passes {}",
        features.contains(wgpu::Features::TIMESTAMP_QUERY),
        features.contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
        features.contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES),
    );
}

/// The render world's end of the FSR thread.
#[derive(Resource)]
struct FsrWorker {
    requests: Sender<Request>,
    state: Mutex<WorkerState>,
}

struct WorkerState {
    contexts: Receiver<ContextReply>,
    dispatches: Receiver<DispatchReply>,
    /// The contexts asked for and made.
    known: Contexts<ContextKey>,
    /// The attempt at FSR the requests are for (`FsrStatus::retry`).
    attempt: u32,
    said_waiting: bool,
    errors: u32,
    /// Dispatches and the time waited for them since the mean was last logged.
    dispatched: u32,
    waited_ms: f64,
}

impl WorkerState {
    /// Takes the thread's answers to context requests. A context that
    /// could not be made is a failure of FSR. Returns true when a new context
    /// finished building.
    fn take_contexts(&mut self, status: &FsrStatus) -> bool {
        let mut built = false;
        while let Ok((key, made)) = self.contexts.try_recv() {
            if !self.known.answered(key, made.is_ok()) {
                continue;
            }
            match made {
                Ok(()) => built = true,
                Err(error) => status.fail(true, error),
            }
        }
        built
    }

    /// Asks the thread for the context `key` names, unless it was asked
    /// for last.
    fn ask(&mut self, requests: &Sender<Request>, status: &FsrStatus, key: ContextKey) {
        if !self.known.ask(key) {
            return;
        }
        self.said_waiting = false;
        if requests.send(Request::Context(key)).is_err() {
            status.fail(true, STOPPED.into());
        }
    }

    /// Tells the thread to destroy its context when the player has not
    /// chosen FSR and no camera draws with FSR or waits for it.
    fn let_go(&mut self, requests: &Sender<Request>, chosen: bool, in_use: bool) {
        if self.known.let_go(chosen, in_use) {
            // A thread that has stopped keeps no context.
            let _ = requests.send(Request::Release);
        }
    }
}

/// The failure of a thread that is gone.
const STOPPED: &str = "the FSR thread has stopped";

/// Whether the player has chosen FSR. While FSR is chosen, outside a
/// headless run, it also has the window size and FSR scale, so that the FSR
/// thread can make its context during the splash or a menu, before the
/// first scene camera spawns.
#[derive(Resource, Clone, Copy, Default)]
struct FsrChoice {
    chosen: bool,
    prewarm: Option<(UVec2, crate::temporal::Scale)>,
}

#[allow(clippy::type_complexity)]
fn extract(
    mut commands: Commands,
    cameras: Extract<Query<(RenderEntity, &Camera, Option<&Fsr>, Option<&FsrStarting>)>>,
    had: Query<(Has<Fsr>, Has<FsrStarting>)>,
    display: Extract<Option<Res<crate::display::Display>>>,
    windows: Extract<Query<&Window, With<bevy::window::PrimaryWindow>>>,
    headless: Extract<Option<Res<crate::scene::Headless>>>,
) {
    let scale = display
        .as_deref()
        .and_then(|display| match crate::temporal::chosen(display) {
            crate::temporal::Antialias::Upscale(crate::temporal::Upscaler::Fsr, scale) => {
                Some(scale)
            }
            _ => None,
        });
    let prewarm = scale
        .filter(|_| !headless.as_deref().is_some_and(|h| h.0))
        .and_then(|scale| {
            let window = windows.iter().next()?;
            let size = UVec2::new(window.physical_width(), window.physical_height());
            (size.x >= 2 && size.y >= 2).then_some((size, scale))
        });
    commands.insert_resource(FsrChoice {
        chosen: scale.is_some(),
        prewarm,
    });
    for (entity, camera, fsr, starting) in &cameras {
        let Ok(mut render) = commands.get_entity(entity) else {
            continue;
        };
        let (had_fsr, had_starting) = had.get(entity).unwrap_or((false, false));
        match starting {
            Some(starting) if camera.is_active => {
                render.insert(*starting);
            }
            _ if had_starting => {
                render.remove::<FsrStarting>();
            }
            _ => {}
        }
        match fsr {
            Some(fsr) if camera.is_active => {
                render.insert(*fsr);
            }
            _ => {
                if had_fsr {
                    render.remove::<(Fsr, MainPassResolutionOverride, Sizes)>();
                }
            }
        }
    }
}

fn settle_resets(mut cameras: Query<(&Camera, &mut Fsr)>) {
    for (camera, mut fsr) in &mut cameras {
        if camera.is_active && fsr.reset {
            fsr.reset = false;
        }
    }
}

/// The sizes FSR's history was made for: the window's and the drawn frame's.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct Sizes(UVec2, UVec2);

/// Whether the context is only as large as the drawn frame, and the drawn
/// frame is copied into a texture of that size (`KJK_FSR_COPY=1`).
fn copy_layout() -> bool {
    static COPY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *COPY.get_or_init(|| std::env::var("KJK_FSR_COPY").is_ok_and(|value| value.trim() == "1"))
}

/// The sign the jitter is given to FSR with. `KJK_FSR_JITTER=plus` gives it
/// as the camera applies it. Otherwise it is given negated, as to DLSS.
fn jitter_sign() -> f32 {
    static SIGN: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *SIGN.get_or_init(|| {
        if std::env::var("KJK_FSR_JITTER").is_ok_and(|value| value.trim() == "plus") {
            1.0
        } else {
            -1.0
        }
    })
}

fn flags() -> u32 {
    let mut flags = FFX_FSR3UPSCALER_ENABLE_HIGH_DYNAMIC_RANGE
        | FFX_FSR3UPSCALER_ENABLE_DEPTH_INVERTED
        | FFX_FSR3UPSCALER_ENABLE_DEPTH_INFINITE;
    if !crate::exposure::metered_exposure_requested() {
        flags |= FFX_FSR3UPSCALER_ENABLE_AUTO_EXPOSURE;
    }
    flags
}

// FSR 2 reads the same flags and the same jitter sequence as FSR 3.1.
const _: () = assert!(
    sp_fidelity::fsr2::FFX_FSR2_ENABLE_HIGH_DYNAMIC_RANGE
        == FFX_FSR3UPSCALER_ENABLE_HIGH_DYNAMIC_RANGE
        && sp_fidelity::fsr2::FFX_FSR2_ENABLE_DEPTH_INVERTED
            == FFX_FSR3UPSCALER_ENABLE_DEPTH_INVERTED
        && sp_fidelity::fsr2::FFX_FSR2_ENABLE_DEPTH_INFINITE
            == FFX_FSR3UPSCALER_ENABLE_DEPTH_INFINITE
        && sp_fidelity::fsr2::FFX_FSR2_ENABLE_AUTO_EXPOSURE
            == FFX_FSR3UPSCALER_ENABLE_AUTO_EXPOSURE
);

fn context_key(window: UVec2, drawn: UVec2) -> ContextKey {
    // FSR 3.1 reads all input textures via integer `textureLoad` within
    // `0..render_size`, so its context only needs `drawn` without copying the
    // color texture. FSR 2 samples the input color by UV in its luminance
    // pyramid, so it stays at `window` unless `KJK_FSR_COPY=1`.
    let max_render = if worker::version() == 3 || copy_layout() {
        drawn
    } else {
        window
    };
    ContextKey {
        max_render,
        max_upscale: window,
        flags: flags(),
    }
}

/// The frame a camera draws, its jitter for this frame, a reset when the
/// sizes change, and a context request when the context's sizes change.
/// A camera that FSR will draw for once its context is made only asks for
/// the context. Runs before Bevy makes the view's uniforms, which read the
/// size and the jitter.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn prepare(
    frame: Res<FrameCount>,
    worker: Option<Res<FsrWorker>>,
    status: Res<FsrStatus>,
    choice: Option<Res<FsrChoice>>,
    disk_cache: Option<Res<crate::pipeline_disk_cache::SharedPipelineCache>>,
    starting: Query<(&ExtractedView, &FsrStarting), Without<Fsr>>,
    mut views: Query<(
        Entity,
        &ExtractedView,
        &mut Fsr,
        Option<&mut TemporalJitter>,
        Option<&mut MainPassResolutionOverride>,
        Option<&Sizes>,
    )>,
    mut commands: Commands,
) {
    let Some(worker) = worker else {
        return;
    };
    let mut state = worker
        .state
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    // The player picked FSR again after it failed: every context is asked
    // for anew.
    let attempt = status.attempt();
    if state.attempt != attempt {
        state.attempt = attempt;
        state.known.forget();
    }
    if state.take_contexts(&status)
        && let Some(cache) = disk_cache.as_deref()
    {
        cache.save_async();
    }
    let choice = choice.map_or_else(FsrChoice::default, |choice| *choice);
    let in_use = !starting.is_empty() || !views.is_empty();
    if !in_use
        && state.known.asked.is_none()
        && let Some((window, scale)) = choice.prewarm
    {
        let drawn = crate::upscale::drawn(window, scale.share());
        if drawn.x >= 2 && drawn.y >= 2 {
            state.ask(&worker.requests, &status, context_key(window, drawn));
        }
    }
    for (view, starting) in &starting {
        let window = view.viewport.zw();
        let drawn = crate::upscale::drawn(window, starting.0.share());
        if window.x < 2 || window.y < 2 || drawn.x < 2 || drawn.y < 2 {
            continue;
        }
        state.ask(&worker.requests, &status, context_key(window, drawn));
    }
    for (entity, view, mut fsr, jitter, size, sizes) in &mut views {
        let window = view.viewport.zw();
        let drawn = crate::upscale::drawn(window, fsr.scale.share());
        if window.x < 2 || window.y < 2 || drawn.x < 2 || drawn.y < 2 {
            if size.is_some() {
                commands
                    .entity(entity)
                    .remove::<MainPassResolutionOverride>();
            }
            if let Some(mut jitter) = jitter {
                jitter.offset = Vec2::ZERO;
            }
            continue;
        }
        let key = context_key(window, drawn);
        state.ask(&worker.requests, &status, key);
        let ready_here = state.known.ready == Some(key);
        if ready_here {
            match size {
                Some(mut size) if size.0 != drawn => size.0 = drawn,
                Some(_) => {}
                None => {
                    commands
                        .entity(entity)
                        .insert(MainPassResolutionOverride(drawn));
                }
            }
        } else if size.is_some() {
            // Avoid a 1-frame top-left corner render when the window resizes
            // or the scale changes before the new FSR context is ready.
            commands
                .entity(entity)
                .remove::<MainPassResolutionOverride>();
        }
        let now = Sizes(window, drawn);
        if sizes != Some(&now) {
            fsr.reset = true;
            commands.entity(entity).insert(now);
        }
        if let Some(mut jitter) = jitter {
            if ready_here {
                let phases =
                    ffx_fsr3_upscaler_get_jitter_phase_count(drawn.x as i32, window.x as i32)
                        .max(1);
                let index = (frame.0 % phases as u32) as i32;
                if let Ok((x, y)) = ffx_fsr3_upscaler_get_jitter_offset(index, phases) {
                    jitter.offset = Vec2::new(x, y);
                }
            } else {
                jitter.offset = Vec2::ZERO;
            }
        }
    }
    state.let_go(&worker.requests, choice.chosen, in_use);
    status.set_ready(state.known.is_ready());
    status.set_holds_context(state.known.held);
}

type FsrViewItems<'a> = (
    &'a ExtractedView,
    &'a ViewTarget,
    &'a ViewPrepassTextures,
    &'a MainPassResolutionOverride,
    &'a TemporalJitter,
    &'a Fsr,
    Option<&'a crate::exposure::PreNeuralInputs>,
);

/// Sends the frame to the FSR thread, waits for its command buffer, and
/// adds the buffer to the frame.
#[allow(clippy::too_many_arguments)]
fn upscale(
    view: ViewQuery<FsrViewItems<'_>>,
    worker: Option<Res<FsrWorker>>,
    status: Res<FsrStatus>,
    exposure: Option<Res<crate::exposure::ExposureFrame>>,
    exposure_caches: Option<Res<crate::exposure::ExposureCaches>>,
    legacy_masks: Option<Res<crate::passes::LegacyTransparencyMasks>>,
    pass_times: Option<Res<crate::pass_times::PassTimes>>,
    mut ctx: RenderContext,
) {
    let (extracted, target, prepass, drawn, jitter, fsr, pre_neural) = view.into_inner();
    let Some(worker) = worker else {
        return;
    };
    let (Some(depth), Some(motion)) = (&prepass.depth, &prepass.motion_vectors) else {
        return;
    };
    let mut state = worker
        .state
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    state.take_contexts(&status);
    let window = extracted.viewport.zw();
    if window.x < 2 || window.y < 2 || drawn.0.x < 2 || drawn.0.y < 2 {
        return;
    }
    let key = context_key(window, drawn.0);
    if !state.known.ready_for(key) {
        if !state.said_waiting {
            state.said_waiting = true;
            info!(
                "fsr: waiting for the context of a {}x{} frame",
                window.x, window.y
            );
        }
        return;
    }
    let clip_from_view = extracted.clip_from_view;
    let pairs = pass_times
        .as_ref()
        .and_then(|times| times.pairs("fsr_upscale", TIMED_PASSES));
    let exposure_tex = if crate::exposure::metered_exposure_requested() {
        pre_neural
            .and_then(|inputs| inputs.exposure_texture.as_ref())
            .map(|t| wgpu::Texture::clone(t))
    } else {
        None
    };
    let reactive_tex = if exposure.as_ref().is_some_and(|frame| frame.reactive_mask)
        && exposure_caches
            .as_ref()
            .is_some_and(|caches| caches.reactive_ready(extracted.retained_view_entity))
    {
        pre_neural
            .and_then(|inputs| inputs.reactive_mask_texture.as_ref())
            .map(|t| wgpu::Texture::clone(t))
    } else {
        None
    };
    let transparency_tex = if exposure.as_ref().is_some_and(|frame| frame.reactive_mask) {
        legacy_masks
            .as_ref()
            .and_then(|masks| masks.get(extracted.retained_view_entity))
    } else {
        None
    };
    let frame_time_ms = exposure
        .as_ref()
        .filter(|frame| frame.dt > 0.0)
        .map_or(1000.0 / 60.0, |frame| (frame.dt * 1000.0).max(0.1));
    let frame = Dispatch {
        key,
        color: wgpu::Texture::clone(target.main_texture()),
        depth: wgpu::Texture::clone(&depth.texture.texture),
        motion: wgpu::Texture::clone(&motion.texture.texture),
        exposure: exposure_tex,
        reactive: reactive_tex,
        transparency_and_composition: transparency_tex,
        output: wgpu::Texture::clone(target.main_texture_other()),
        copy_color: copy_layout(),
        render_size: drawn.0,
        upscale_size: window,
        jitter: jitter.offset * jitter_sign(),
        motion_scale: -drawn.0.as_vec2(),
        frame_time_ms,
        reset: fsr.reset,
        // An inverted, infinite depth: FSR takes the largest float as the
        // near plane and the camera's near plane as the far one.
        camera_near: f32::MAX,
        camera_far: clip_from_view.w_axis.z,
        fov_vertical: 2.0 * (1.0 / clip_from_view.y_axis.y).atan(),
        timestamps: pairs
            .as_ref()
            .map(|pairs| (pairs.set.clone(), pairs.first, pairs.count)),
    };
    let started = Instant::now();
    if worker
        .requests
        .send(Request::Dispatch(Box::new(frame)))
        .is_err()
    {
        status.fail(false, STOPPED.into());
        return;
    }
    let Ok(reply) = state.dispatches.recv() else {
        status.fail(false, STOPPED.into());
        return;
    };
    state.waited_ms += started.elapsed().as_secs_f64() * 1000.0;
    state.dispatched += 1;
    if state.dispatched == WAIT_WINDOW {
        info!(
            "fsr: {} dispatches, mean wait for the FSR thread {:.3} ms, {} errors so far",
            WAIT_WINDOW,
            state.waited_ms / f64::from(WAIT_WINDOW),
            state.errors,
        );
        state.dispatched = 0;
        state.waited_ms = 0.0;
    }
    let buffer = match reply {
        Ok((buffer, timed)) => {
            if let Some(times) = &pass_times {
                times.used("fsr_upscale", timed);
            }
            buffer
        }
        Err(error) => {
            if let Some(times) = &pass_times {
                times.used("fsr_upscale", 0);
            }
            state.errors += 1;
            status.fail(false, error);
            return;
        }
    };
    // The pass's time on the GPU, where a run measures it
    // (`console::gpu_times`).
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let time_span = diagnostics.time_span(ctx.command_encoder(), "fsr_upscale");
    if let (Some(times), Some(pairs)) = (&pass_times, &pairs) {
        times.tie(ctx.command_encoder(), target.main_texture_view(), pairs);
    }
    ctx.add_command_buffer(buffer);
    time_span.end(ctx.command_encoder());
    // FSR wrote the other main texture. It is the main texture from here on.
    let _ = target.post_process_write();
}
