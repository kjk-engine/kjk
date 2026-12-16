//! Paced dual-frame [`WindowPresenter`] for FSR 3.1 Frame Generation.
//!
//! Coordinates:
//! - double-buffered HUD-less offscreen scene targets,
//! - the dedicated `"fsr_fg"` worker thread (optical flow + frame interpolation),
//! - synchronous render-thread UI/noise/gamma composition into immutable slot
//!   textures (`compose.rs`),
//! - AMD's 10-sample completion-paced presentation loop (`fg_pacer` +
//!   `fg_presenter` threads),
//! - optional `KJK_FG_DUMP_DIR` PNG capture for visual QA.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bevy::log::{info, warn};
use bevy::math::{UVec2, Vec2};
use bevy::render::view::window::frame_gen::{FrameGenPresentContext, WindowPresenter};
use sp_fidelity_wgpu::presentation::pacing::{FramePacing, FramePacingTuning};

use super::compose::{ComposeUiInputs, FgComposeSnapshot, FgCompositor, FgDeferredNoise};
use super::gate::FgFrameAction;
use super::worker::{
    self, CameraBasis, ContextKey, ContextReply, DispatchReply, FgDispatch, Request,
};
use super::{FgDebugFlags, FrameGenStatus, dump_dir, dump_skip, outgoing_reconstruction_enabled};

/// Timestamp pairs FG's passes can write per frame (`KJK_PASS_TIMES=1`).
const FG_TIMED_PASSES: u32 = 32;

/// Number of in-flight presentation slots and offscreen HUD-less targets.
/// Three slots allow the render thread to record frame N while frame N-1 runs
/// on the GPU and frame N-2 completes its paced dual-frame present, avoiding
/// render-thread stalls inside `retire_slot`.
const PRESENT_SLOTS: usize = 3;

/// Per-frame GPU inputs captured in `Core3d` and consumed by [`FgPresenter::present`].
pub(crate) struct PendingFgFrame {
    pub action: FgFrameAction,
    pub depth: Option<wgpu::Texture>,
    pub motion_vectors: Option<wgpu::Texture>,
    pub distortion_field: Option<wgpu::Texture>,
    pub render_size: UVec2,
    pub jitter: Vec2,
    pub motion_scale: Vec2,
    pub frame_time_ms: f32,
    pub camera_near: f32,
    pub camera_far: f32,
    pub fov_vertical: f32,
    pub camera: CameraBasis,
}

/// Shared bridge between `render.rs` (extract/Core3d) and `FgPresenter` (render_system).
#[derive(Clone, Default)]
pub(crate) struct FgBridge {
    pub desired_attached: Arc<AtomicBool>,
    pub pending: Arc<Mutex<Option<PendingFgFrame>>>,
}

struct Slot {
    interpolated: wgpu::Texture,
    composed: [wgpu::Texture; 2],
    pending: Option<Receiver<PresentOutcome>>,
}

struct PresentFrameOut {
    texture: wgpu::Texture,
    interpolated: bool,
    frame_id: u64,
    /// The main world's frame number (`latency`), for low latency mode's
    /// markers and timing.
    latency_frame: u64,
}

struct PresentJob {
    gpu_done: Receiver<Instant>,
    surface: Arc<wgpu::Surface<'static>>,
    surface_copy_dst: bool,
    vsync: bool,
    frames: Vec<PresentFrameOut>,
    reset: bool,
    generated: bool,
    tuning: FramePacingTuning,
    done: Sender<PresentOutcome>,
}

struct PresentOutcome {
    needs_reconfigure: bool,
}

struct PacedJob {
    surface: Arc<wgpu::Surface<'static>>,
    surface_copy_dst: bool,
    vsync: bool,
    frames: Vec<PresentFrameOut>,
    interval: Duration,
    reset: bool,
    generated: bool,
    tuning: FramePacingTuning,
    done: Sender<PresentOutcome>,
}

/// Handle exposed to `RenderGraphSystems::Begin` (`render.rs`) so `"fsr_fg"`
/// can record its FidelityFX compute command buffer in parallel with Bevy's
/// `RenderGraph` instead of blocking `FgPresenter::present` at frame end.
#[derive(Clone)]
pub(crate) struct FgAsyncKick(Arc<Mutex<FgPresenterInner>>);

impl FgAsyncKick {
    /// Starts recording `pending` asynchronously on `"fsr_fg"` if the context
    /// and offscreen target are ready. Returns `true` if `pending` was consumed
    /// into an in-flight dispatch, or `false` if the caller should hand
    /// `pending` to `FgBridge` for synchronous handling in `present`.
    pub(crate) fn try_start_async(&self, device: &wgpu::Device, pending: &PendingFgFrame) -> bool {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .try_start_async(device, pending)
    }
}

struct InFlightDispatch {
    action: FgFrameAction,
    slot_idx: usize,
    frame_id: u64,
    is_reset: bool,
    scene_texture: wgpu::Texture,
    timed_slot: Option<(usize, wgpu::QuerySet)>,
    retire_ms: f64,
    needs_reconfig: bool,
}

/// Implementation of `bevy_render`'s [`WindowPresenter`].
///
/// Wraps non-`Sync` `mpsc` channels in an `Arc<Mutex<_>>` so `FgPresenter: Send + Sync`
/// and `RenderGraphSystems::Begin` can kick off asynchronous command recording
/// before `RenderGraph` runs.
pub(crate) struct FgPresenter {
    status: FrameGenStatus,
    bridge: FgBridge,
    inner: Arc<Mutex<FgPresenterInner>>,
}

struct FgPresenterInner {
    status: FrameGenStatus,
    bridge: FgBridge,
    ui_snapshot: FgComposeSnapshot,
    deferred_noise: FgDeferredNoise,
    debug: FgDebugFlags,
    outgoing_reconstruction: bool,

    // Offscreen HUD-less targets (triple buffered so frame N+1 never overwrites N mid-flight)
    offscreen: Vec<wgpu::Texture>,
    offscreen_size: UVec2,
    offscreen_format: Option<wgpu::TextureFormat>,
    offscreen_index: usize,
    last_offscreen: Option<(wgpu::Texture, UVec2, wgpu::TextureFormat)>,

    // Worker thread owning FfxOpticalflowContext + FfxFrameInterpolationContext
    fg_requests: Sender<Request>,
    fg_contexts: Receiver<ContextReply>,
    fg_dispatches: Receiver<DispatchReply>,
    in_flight: Option<InFlightDispatch>,
    asked_key: Option<ContextKey>,
    ready_key: Option<ContextKey>,
    seen_attempt: u32,
    frame_id: u64,
    need_reset: bool,

    // Synchronous UI compositor
    compositor: FgCompositor,
    debug_pacing_index: u32,

    // Presentation slots & pacing/present worker threads
    slots: Vec<Slot>,
    slot_size: UVec2,
    slot_format: Option<wgpu::TextureFormat>,
    next_slot: usize,
    last_submission: Option<wgpu::SubmissionIndex>,
    pacer_tx: Option<SyncSender<PresentJob>>,
    stop: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
    dump_seen: u64,
    dump_counter: u64,
    pass_timer: Option<FgPassTimer>,
}

impl FgPresenter {
    pub(crate) fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        pipeline_cache: Option<Arc<wgpu::PipelineCache>>,
        status: FrameGenStatus,
        bridge: FgBridge,
        ui_snapshot: FgComposeSnapshot,
        deferred_noise: FgDeferredNoise,
    ) -> Self {
        let inner = FgPresenterInner::new(
            device,
            queue,
            pipeline_cache,
            status.clone(),
            bridge.clone(),
            ui_snapshot,
            deferred_noise,
        );
        Self {
            status,
            bridge,
            inner: Arc::new(Mutex::new(inner)),
        }
    }

    pub(crate) fn async_kick(&self) -> FgAsyncKick {
        FgAsyncKick(Arc::clone(&self.inner))
    }
}

impl FgPresenterInner {
    fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        pipeline_cache: Option<Arc<wgpu::PipelineCache>>,
        status: FrameGenStatus,
        bridge: FgBridge,
        ui_snapshot: FgComposeSnapshot,
        deferred_noise: FgDeferredNoise,
    ) -> Self {
        let (fg_requests, worker_req) = mpsc::channel();
        let (worker_ctx, fg_contexts) = mpsc::channel();
        let (worker_disp, fg_dispatches) = mpsc::channel();
        worker::spawn(
            device.clone(),
            queue.clone(),
            pipeline_cache.clone(),
            worker_req,
            worker_ctx,
            worker_disp,
        );

        let compositor = FgCompositor::new(&device, pipeline_cache.clone());
        let blit_compositor = FgCompositor::new(&device, pipeline_cache);

        let stop = Arc::new(AtomicBool::new(false));
        let (pacer_tx, pacer_rx) = mpsc::sync_channel::<PresentJob>(PRESENT_SLOTS);
        let (present_tx, present_rx) = mpsc::sync_channel::<PacedJob>(PRESENT_SLOTS);

        let pass_timer = if crate::pass_times::wanted()
            && device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            Some(FgPassTimer::new(
                device.clone(),
                f64::from(queue.get_timestamp_period()),
            ))
        } else {
            None
        };

        let pacer_device = device.clone();
        let pacer_stop = Arc::clone(&stop);
        let pacer = thread::Builder::new()
            .name("fg_pacer".into())
            .spawn(move || pacer_loop(pacer_device, pacer_rx, present_tx, pacer_stop))
            .ok();

        let pres_device = device;
        let pres_queue = queue;
        let pres_stop = Arc::clone(&stop);
        let pres_status = status.clone();
        let presenter = thread::Builder::new()
            .name("fg_presenter".into())
            .spawn(move || {
                presenter_loop(
                    pres_device,
                    pres_queue,
                    blit_compositor,
                    present_rx,
                    pres_stop,
                    pres_status,
                );
            })
            .ok();

        let mut workers = Vec::new();
        if let Some(h) = pacer {
            workers.push(h);
        }
        if let Some(h) = presenter {
            workers.push(h);
        }

        Self {
            status,
            bridge,
            ui_snapshot,
            deferred_noise,
            debug: FgDebugFlags::from_env(),
            outgoing_reconstruction: outgoing_reconstruction_enabled(),
            offscreen: Vec::new(),
            offscreen_size: UVec2::ZERO,
            offscreen_format: None,
            offscreen_index: 0,
            last_offscreen: None,
            fg_requests,
            fg_contexts,
            fg_dispatches,
            in_flight: None,
            asked_key: None,
            ready_key: None,
            seen_attempt: 0,
            frame_id: 0,
            need_reset: true,
            compositor,
            debug_pacing_index: 0,
            slots: Vec::new(),
            slot_size: UVec2::ZERO,
            slot_format: None,
            next_slot: 0,
            last_submission: None,
            pacer_tx: Some(pacer_tx),
            stop,
            workers,
            dump_seen: 0,
            dump_counter: 0,
            pass_timer,
        }
    }

    fn drain_context_replies(&mut self) {
        let attempt = self.status.attempt();
        if attempt != self.seen_attempt {
            self.seen_attempt = attempt;
            self.asked_key = None;
            self.ready_key = None;
        }
        while let Ok((key, reply)) = self.fg_contexts.try_recv() {
            match reply {
                Ok(()) => {
                    self.ready_key = Some(key);
                    self.status.set_ready(true);
                }
                Err(reason) => {
                    self.status.fail(true, reason);
                }
            }
        }
    }

    fn ensure_context(&mut self, key: ContextKey) -> bool {
        self.drain_context_replies();
        if self.status.failure().is_some() {
            return false;
        }
        if self.asked_key != Some(key) {
            self.asked_key = Some(key);
            self.status.set_ready(false);
            info!("fsr_fg: requesting context {key:?}");
            if self.fg_requests.send(Request::Context(key)).is_err() {
                self.status
                    .fail(true, "FSR 3.1 frame-generation worker stopped".into());
                return false;
            }
        }
        self.ready_key == Some(key)
    }

    fn ensure_slots(&mut self, device: &wgpu::Device, size: UVec2, format: wgpu::TextureFormat) {
        if !self.slots.is_empty() && self.slot_size == size && self.slot_format == Some(format) {
            return;
        }
        self.retire_all_slots();
        let linear = format.remove_srgb_suffix();
        let extent = wgpu::Extent3d {
            width: size.x.max(1),
            height: size.y.max(1),
            depth_or_array_layers: 1,
        };
        let make_interp = |i| {
            let label = match i {
                0 => "fg_interpolated_0",
                1 => "fg_interpolated_1",
                _ => "fg_interpolated_2",
            };
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: linear,
                usage: wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let make_composed = |label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: linear,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        self.slots = (0..PRESENT_SLOTS)
            .map(|i| Slot {
                interpolated: make_interp(i),
                composed: [
                    make_composed("fg_composed_interp"),
                    make_composed("fg_composed_real"),
                ],
                pending: None,
            })
            .collect();
        self.slot_size = size;
        self.slot_format = Some(format);
        self.next_slot = 0;
    }

    fn retire_slot(&mut self, idx: usize) -> bool {
        let mut needs_reconfig = false;
        if let Some(rx) = self.slots.get_mut(idx).and_then(|s| s.pending.take())
            && let Ok(outcome) = rx.recv()
        {
            needs_reconfig |= outcome.needs_reconfigure;
        }
        needs_reconfig
    }

    fn try_retire_slot(&mut self, idx: usize) -> Option<bool> {
        let Some(slot) = self.slots.get_mut(idx) else {
            return Some(false);
        };
        let Some(rx) = slot.pending.as_ref() else {
            return Some(false);
        };
        match rx.try_recv() {
            Ok(outcome) => {
                slot.pending = None;
                Some(outcome.needs_reconfigure)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                slot.pending = None;
                Some(false)
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }

    fn retire_all_slots(&mut self) -> bool {
        let mut needs_reconfig = false;
        for idx in 0..self.slots.len() {
            needs_reconfig |= self.retire_slot(idx);
        }
        needs_reconfig
    }

    fn wait_for_presents(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        let needs_reconfig = self.retire_all_slots();
        if self.last_submission.take().is_some() {
            let marker = queue.submit([]);
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: Some(marker),
                timeout: Some(Duration::from_secs(2)),
            });
        }
        needs_reconfig
    }

    fn present_direct(
        &mut self,
        ctx: &FrameGenPresentContext<'_>,
        source: &wgpu::Texture,
        ui: Option<&ComposeUiInputs>,
        noise: Option<(f32, u32)>,
    ) -> bool {
        let mut needs_reconfig = self.wait_for_presents(ctx.device, ctx.queue);
        let surface_tex = match ctx.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                return true;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return needs_reconfig;
            }
            other => {
                warn!("fsr_fg: direct acquire failed: {other:?}");
                return needs_reconfig;
            }
        };
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("fg_direct_present"),
            });
        let pacing_idx = self.debug.pacing_lines.then(|| {
            let idx = self.debug_pacing_index;
            self.debug_pacing_index = (self.debug_pacing_index + 1) % 6;
            idx
        });
        self.compositor.encode(
            ctx.device,
            ctx.queue,
            &mut encoder,
            source,
            ui,
            noise,
            &surface_tex.texture,
            pacing_idx,
        );
        self.last_submission = Some(ctx.queue.submit([encoder.finish()]));
        let latency_frame = crate::latency::render_frame();
        crate::latency::presenter_present_start(latency_frame, false);
        ctx.queue.present(surface_tex);
        crate::latency::presenter_present_end(latency_frame, false);
        needs_reconfig |= false;
        needs_reconfig
    }
}

impl WindowPresenter for FgPresenter {
    fn active(&self) -> bool {
        self.bridge.desired_attached.load(Ordering::Acquire) && self.status.failure().is_none()
    }

    fn wants_fg_surface_config(&self) -> bool {
        self.active()
    }

    fn before_surface_reconfigure(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .before_surface_reconfigure(device, queue);
    }

    fn on_surface_configured(&mut self, config: &wgpu::SurfaceConfiguration) {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .on_surface_configured(config);
    }

    fn prepare_offscreen_target(
        &mut self,
        device: &wgpu::Device,
        config: &wgpu::SurfaceConfiguration,
    ) -> (wgpu::Texture, wgpu::TextureView, wgpu::TextureFormat) {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .prepare_offscreen_target(device, config)
    }

    fn present(&mut self, ctx: FrameGenPresentContext<'_>) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .present(ctx)
    }
}

impl FgPresenterInner {
    fn drain_in_flight(&mut self) {
        if self.in_flight.take().is_some() {
            let _ = self.fg_dispatches.recv();
        }
    }

    fn try_start_async(&mut self, device: &wgpu::Device, pending: &PendingFgFrame) -> bool {
        self.drain_in_flight();
        if matches!(
            pending.action,
            FgFrameAction::Disabled | FgFrameAction::Bypass(_)
        ) {
            return false;
        }
        let (Some(depth), Some(motion)) = (&pending.depth, &pending.motion_vectors) else {
            return false;
        };
        let Some((scene_tex, display_size, surface_format)) = self.last_offscreen.clone() else {
            return false;
        };
        if display_size.x < 2
            || display_size.y < 2
            || pending.render_size.x < 2
            || pending.render_size.y < 2
            || scene_tex.width() != display_size.x
            || scene_tex.height() != display_size.y
        {
            return false;
        }
        let key = ContextKey {
            max_render: display_size.max(pending.render_size),
            display_size,
            backbuffer_format: surface_format,
            outgoing_reconstruction: self.outgoing_reconstruction,
        };
        if !self.ensure_context(key) {
            return false;
        }
        self.ensure_slots(device, display_size, surface_format);
        // Never block `RenderGraphSystems::Begin` if the presenter is still
        // finishing the oldest slot; let `RenderGraph` execute immediately and
        // retire the slot at frame end in `present`.
        let Some(needs_reconfig) = self.try_retire_slot(self.next_slot) else {
            return false;
        };
        let retire_ms = 0.0;
        let slot_idx = self.next_slot;

        if let Some(timer) = self.pass_timer.as_mut() {
            timer.poll_readback();
        }
        let timed_slot = self.pass_timer.as_mut().and_then(FgPassTimer::begin);
        let timestamps = timed_slot
            .as_ref()
            .map(|(_, set)| (set.clone(), 0, FG_TIMED_PASSES));

        let is_reset = self.need_reset || matches!(pending.action, FgFrameAction::Reset(_));
        let frame_id = self.frame_id;
        self.frame_id = self.frame_id.wrapping_add(1);

        let dispatch_req = FgDispatch {
            key,
            frame_id,
            hudless_color: scene_tex.clone(),
            depth: depth.clone(),
            motion_vectors: motion.clone(),
            distortion_field: pending.distortion_field.clone(),
            output: self.slots[slot_idx].interpolated.clone(),
            render_size: pending.render_size,
            display_size,
            jitter: pending.jitter,
            motion_scale: pending.motion_scale,
            frame_time_ms: pending.frame_time_ms,
            camera_near: pending.camera_near,
            camera_far: pending.camera_far,
            fov_vertical: pending.fov_vertical,
            camera: pending.camera,
            reset: is_reset,
            debug: self.debug,
            timestamps,
        };
        if self
            .fg_requests
            .send(Request::Dispatch(Box::new(dispatch_req)))
            .is_err()
        {
            self.status
                .fail(false, "FSR 3.1 frame-generation worker stopped".into());
            return false;
        }
        self.in_flight = Some(InFlightDispatch {
            action: pending.action,
            slot_idx,
            frame_id,
            is_reset,
            scene_texture: scene_tex,
            timed_slot,
            retire_ms,
            needs_reconfig,
        });
        true
    }

    fn before_surface_reconfigure(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.drain_in_flight();
        let _ = self.wait_for_presents(device, queue);
        self.offscreen.clear();
        self.offscreen_size = UVec2::ZERO;
        self.offscreen_format = None;
        self.last_offscreen = None;
        self.slots.clear();
        self.slot_size = UVec2::ZERO;
        self.slot_format = None;
        self.compositor.clear_caches();
        self.need_reset = true;
        if !self.bridge.desired_attached.load(Ordering::Acquire) && self.asked_key.is_some() {
            self.asked_key = None;
            self.ready_key = None;
            self.status.set_ready(false);
            self.status.set_actively_generating(false);
            self.status.clear_present_intervals();
            let _ = self.fg_requests.send(Request::Destroy);
        }
    }

    fn on_surface_configured(&mut self, config: &wgpu::SurfaceConfiguration) {
        self.need_reset = true;
        // Prewarm the optical flow + frame interpolation contexts only when FG
        // is actually attached (never when `display.frame_gen = "off"` or
        // gated off by MSAA), so frame 1 of gameplay has zero shader hitch
        // while keeping zero VRAM overhead when FG is off.
        if self.bridge.desired_attached.load(Ordering::Acquire)
            && self.status.failure().is_none()
            && config.width >= 2
            && config.height >= 2
        {
            let display_size = UVec2::new(config.width, config.height);
            let key = ContextKey {
                max_render: display_size,
                display_size,
                backbuffer_format: config.format,
                outgoing_reconstruction: self.outgoing_reconstruction,
            };
            let _ = self.ensure_context(key);
        }
    }

    fn prepare_offscreen_target(
        &mut self,
        device: &wgpu::Device,
        config: &wgpu::SurfaceConfiguration,
    ) -> (wgpu::Texture, wgpu::TextureView, wgpu::TextureFormat) {
        let size = UVec2::new(config.width.max(1), config.height.max(1));
        let srgb_format = config.format.add_srgb_suffix();
        let linear_format = config.format.remove_srgb_suffix();
        if self.offscreen.is_empty()
            || self.offscreen_size != size
            || self.offscreen_format != Some(linear_format)
        {
            // Allocate as non-sRGB (`linear_format`) with an `srgb_format` view
            // alias: Bevy's cameras render through the `srgb_format` view (single
            // hardware linear->sRGB encode), while FidelityFX's
            // `ffx_get_resource_wgpu` reads the texture's native non-sRGB format
            // as raw encoded sRGB bytes matching `slot.interpolated` (`Bgra8Unorm`),
            // avoiding double-sRGB darkening on interpolated frames.
            let view_formats = if linear_format != srgb_format {
                vec![srgb_format]
            } else {
                vec![]
            };
            self.offscreen = (0..PRESENT_SLOTS)
                .map(|i| {
                    let label = match i {
                        0 => "fg_offscreen_scene_0",
                        1 => "fg_offscreen_scene_1",
                        _ => "fg_offscreen_scene_2",
                    };
                    device.create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: size.x,
                            height: size.y,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: linear_format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &view_formats,
                    })
                })
                .collect();
            self.offscreen_size = size;
            self.offscreen_format = Some(linear_format);
            self.offscreen_index = 0;
        }
        let tex = self.offscreen[self.offscreen_index].clone();
        self.offscreen_index = (self.offscreen_index + 1) % self.offscreen.len();
        self.last_offscreen = Some((tex.clone(), size, config.format));
        let view = tex.create_view(&wgpu::TextureViewDescriptor {
            format: Some(srgb_format),
            ..Default::default()
        });
        (tex, view, srgb_format)
    }

    fn present(&mut self, ctx: FrameGenPresentContext<'_>) -> bool {
        let pending = self
            .bridge
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let ui_inputs = self.ui_snapshot.take();
        let deferred_noise = self.deferred_noise.take();

        // Fast path: `"fsr_fg"` was already kicked off in `RenderGraphSystems::Begin`
        // and recorded its FidelityFX passes in parallel with `RenderGraph`.
        if let Some(in_flight) = self.in_flight.take() {
            if in_flight.scene_texture == *ctx.scene_texture {
                return self.finish_dispatched(ctx, in_flight, ui_inputs.as_ref(), deferred_noise);
            }
            // Scene texture changed unexpectedly; drain the stale reply.
            let _ = self.fg_dispatches.recv();
        }

        let Some(pending) = pending else {
            self.status.set_actively_generating(false);
            self.need_reset = true;
            return self.present_direct(
                &ctx,
                ctx.scene_texture,
                ui_inputs.as_ref(),
                deferred_noise,
            );
        };

        // Bypass or Disabled: UI was already drawn onto `scene_texture` by normal
        // `ui_composite::composite`, so present `scene_texture` 1:1 directly.
        if matches!(
            pending.action,
            FgFrameAction::Disabled | FgFrameAction::Bypass(_)
        ) {
            self.status.record_action(pending.action);
            self.status.set_actively_generating(false);
            self.need_reset = true;
            return self.present_direct(&ctx, ctx.scene_texture, None, None);
        }

        let (Some(depth), Some(motion)) = (pending.depth, pending.motion_vectors) else {
            self.status
                .record_action(FgFrameAction::Bypass("missing_prepass"));
            self.status.set_actively_generating(false);
            self.need_reset = true;
            return self.present_direct(
                &ctx,
                ctx.scene_texture,
                ui_inputs.as_ref(),
                deferred_noise,
            );
        };

        let display_size = UVec2::new(ctx.surface_config.width, ctx.surface_config.height);
        if display_size.x < 2
            || display_size.y < 2
            || pending.render_size.x < 2
            || pending.render_size.y < 2
            || ctx.scene_texture.width() != display_size.x
            || ctx.scene_texture.height() != display_size.y
        {
            self.status
                .record_action(FgFrameAction::Bypass("size_mismatch"));
            self.status.set_actively_generating(false);
            self.need_reset = true;
            return self.present_direct(
                &ctx,
                ctx.scene_texture,
                ui_inputs.as_ref(),
                deferred_noise,
            );
        }

        let key = ContextKey {
            max_render: display_size.max(pending.render_size),
            display_size,
            backbuffer_format: ctx.surface_config.format,
            outgoing_reconstruction: self.outgoing_reconstruction,
        };
        if !self.ensure_context(key) {
            self.status
                .record_action(FgFrameAction::Bypass("context_starting"));
            self.status.set_actively_generating(false);
            self.need_reset = true;
            return self.present_direct(
                &ctx,
                ctx.scene_texture,
                ui_inputs.as_ref(),
                deferred_noise,
            );
        }

        self.ensure_slots(ctx.device, display_size, ctx.surface_config.format);
        let t0 = Instant::now();
        let needs_reconfig = self.retire_slot(self.next_slot);
        let retire_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let slot_idx = self.next_slot;

        if let Some(timer) = self.pass_timer.as_mut() {
            timer.poll_readback();
        }
        let timed_slot = self.pass_timer.as_mut().and_then(FgPassTimer::begin);
        let timestamps = timed_slot
            .as_ref()
            .map(|(_, set)| (set.clone(), 0, FG_TIMED_PASSES));

        let is_reset = self.need_reset || matches!(pending.action, FgFrameAction::Reset(_));
        let frame_id = self.frame_id;
        self.frame_id = self.frame_id.wrapping_add(1);

        let dispatch_req = FgDispatch {
            key,
            frame_id,
            hudless_color: ctx.scene_texture.clone(),
            depth,
            motion_vectors: motion,
            distortion_field: pending.distortion_field,
            output: self.slots[slot_idx].interpolated.clone(),
            render_size: pending.render_size,
            display_size,
            jitter: pending.jitter,
            motion_scale: pending.motion_scale,
            frame_time_ms: pending.frame_time_ms,
            camera_near: pending.camera_near,
            camera_far: pending.camera_far,
            fov_vertical: pending.fov_vertical,
            camera: pending.camera,
            reset: is_reset,
            debug: self.debug,
            timestamps,
        };

        if self
            .fg_requests
            .send(Request::Dispatch(Box::new(dispatch_req)))
            .is_err()
        {
            self.status
                .fail(false, "FSR 3.1 frame-generation worker stopped".into());
            self.status.set_actively_generating(false);
            self.need_reset = true;
            return needs_reconfig
                || self.present_direct(
                    &ctx,
                    ctx.scene_texture,
                    ui_inputs.as_ref(),
                    deferred_noise,
                );
        }

        let in_flight = InFlightDispatch {
            action: pending.action,
            slot_idx,
            frame_id,
            is_reset,
            scene_texture: ctx.scene_texture.clone(),
            timed_slot,
            retire_ms,
            needs_reconfig,
        };
        self.finish_dispatched(ctx, in_flight, ui_inputs.as_ref(), deferred_noise)
    }

    fn finish_dispatched(
        &mut self,
        ctx: FrameGenPresentContext<'_>,
        in_flight: InFlightDispatch,
        ui_inputs: Option<&ComposeUiInputs>,
        deferred_noise: Option<(f32, u32)>,
    ) -> bool {
        let InFlightDispatch {
            action,
            slot_idx,
            frame_id,
            is_reset,
            scene_texture: _,
            timed_slot,
            retire_ms,
            mut needs_reconfig,
        } = in_flight;

        let t1 = Instant::now();
        let mut timed_used = 0u32;
        let fg_cmd = match self.fg_dispatches.recv() {
            Ok(Ok((cmd, timed))) => {
                timed_used = timed;
                Some(cmd)
            }
            Ok(Err(error)) => {
                self.status.fail(false, error);
                None
            }
            Err(_) => {
                self.status
                    .fail(false, "FSR 3.1 frame-generation worker disconnected".into());
                None
            }
        };

        let t2 = Instant::now();
        let Some(fg_cmd) = fg_cmd else {
            self.status.set_actively_generating(false);
            self.need_reset = true;
            return needs_reconfig
                || self.present_direct(&ctx, ctx.scene_texture, ui_inputs, deferred_noise);
        };

        // On a reset frame, history was just primed; present only the real frame
        // so we never display an interpolated frame across a camera cut.
        let produce_interpolated = !is_reset;
        self.status.record_action(if produce_interpolated {
            FgFrameAction::Generate
        } else {
            action
        });
        self.need_reset = false;
        self.status.set_actively_generating(produce_interpolated);

        // Synchronous UI + deferred film noise + brightness gamma composition on
        // the render thread into immutable per-slot textures (zero race with
        // ScreensCamera redrawing `screens` on frame N+1).
        let mut compose_encoder =
            ctx.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("fg_compose_slots"),
                });
        let mut frames = Vec::with_capacity(2);

        if produce_interpolated {
            let gen_noise = deferred_noise.map(|(s, seed)| (s, seed.wrapping_mul(2)));
            let pacing_idx = self.debug.pacing_lines.then(|| {
                let idx = self.debug_pacing_index;
                self.debug_pacing_index = (self.debug_pacing_index + 1) % 6;
                idx
            });
            self.compositor.encode(
                ctx.device,
                ctx.queue,
                &mut compose_encoder,
                &self.slots[slot_idx].interpolated,
                ui_inputs,
                gen_noise,
                &self.slots[slot_idx].composed[0],
                pacing_idx,
            );
            frames.push(PresentFrameOut {
                texture: self.slots[slot_idx].composed[0].clone(),
                interpolated: true,
                frame_id,
                latency_frame: crate::latency::render_frame(),
            });
        }

        let skip_real =
            produce_interpolated && (self.debug.only_generated || self.debug.debug_view);
        if !skip_real {
            let real_noise =
                deferred_noise.map(|(s, seed)| (s, seed.wrapping_mul(2).wrapping_add(1)));
            let pacing_idx = self.debug.pacing_lines.then(|| {
                let idx = self.debug_pacing_index;
                self.debug_pacing_index = (self.debug_pacing_index + 1) % 6;
                idx
            });
            self.compositor.encode(
                ctx.device,
                ctx.queue,
                &mut compose_encoder,
                ctx.scene_texture,
                ui_inputs,
                real_noise,
                &self.slots[slot_idx].composed[1],
                pacing_idx,
            );
            frames.push(PresentFrameOut {
                texture: self.slots[slot_idx].composed[1].clone(),
                interpolated: false,
                frame_id,
                latency_frame: crate::latency::render_frame(),
            });
        }

        if let (Some(timer), Some((timer_slot, _))) = (self.pass_timer.as_mut(), timed_slot) {
            timer.resolve(&mut compose_encoder, timer_slot, timed_used);
        }

        let ready = ctx.queue.submit([fg_cmd, compose_encoder.finish()]);
        let (gpu_done_tx, gpu_done_rx) = mpsc::channel();
        ctx.queue.on_submitted_work_done(move || {
            let _ = gpu_done_tx.send(Instant::now());
        });
        let t3 = Instant::now();
        self.last_submission = Some(ready);

        // Optional visual-QA PNG dump (`KJK_FG_DUMP_DIR`, optional `KJK_FG_DUMP_SKIP`).
        if let Some(dir) = dump_dir()
            && produce_interpolated
        {
            self.dump_seen += 1;
            if self.dump_seen > dump_skip() && self.dump_counter < 24 {
                self.dump_counter += 1;
                let _ = std::fs::create_dir_all(dir);
                let idx = self.dump_counter;
                let _ = dump_texture_png(
                    ctx.device,
                    ctx.queue,
                    &self.slots[slot_idx].composed[0],
                    &dir.join(format!("frame_{idx:04}_gen.png")),
                );
                if !skip_real {
                    let _ = dump_texture_png(
                        ctx.device,
                        ctx.queue,
                        &self.slots[slot_idx].composed[1],
                        &dir.join(format!("frame_{idx:04}_real.png")),
                    );
                }
            }
        }

        let (done_tx, done_rx) = mpsc::channel();
        // With VSync (`Fifo`/`FifoRelaxed`/`AutoVsync`), aim slightly early so
        // paced presents below the refresh ceiling still make their VBlank,
        // while `presenter_loop` automatically skips software waits whenever
        // swapchain acquisition itself is already VSync-saturated at refresh.
        let vsync = matches!(
            ctx.surface_config.present_mode,
            wgpu::PresentMode::Fifo | wgpu::PresentMode::FifoRelaxed | wgpu::PresentMode::AutoVsync
        );
        let job = PresentJob {
            gpu_done: gpu_done_rx,
            surface: ctx.surface,
            surface_copy_dst: ctx
                .surface_config
                .usage
                .contains(wgpu::TextureUsages::COPY_DST),
            vsync,
            frames,
            reset: is_reset,
            generated: produce_interpolated,
            tuning: FramePacingTuning {
                safety_margin_ms: if vsync { 0.5 } else { 0.1 },
                variance_factor: 0.1,
                allow_hybrid_spin: true,
                hybrid_spin_ms: 2,
            },
            done: done_tx,
        };
        if let Some(tx) = self.pacer_tx.as_ref()
            && tx.send(job).is_ok()
        {
            self.slots[slot_idx].pending = Some(done_rx);
            self.next_slot = (slot_idx + 1) % self.slots.len();
        } else {
            self.status
                .fail(false, "FSR 3.1 presentation pacer thread stopped".into());
            needs_reconfig = true;
        }
        let t4 = Instant::now();
        if let Some(timer) = self.pass_timer.as_mut() {
            timer.record_cpu(
                retire_ms,
                t2.duration_since(t1).as_secs_f64() * 1000.0,
                t3.duration_since(t2).as_secs_f64() * 1000.0,
                t4.duration_since(t3).as_secs_f64() * 1000.0,
            );
        }
        needs_reconfig
    }
}

impl Drop for FgPresenterInner {
    fn drop(&mut self) {
        self.drain_in_flight();
        self.stop.store(true, Ordering::Release);
        self.pacer_tx.take();
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

/// Waits for `gpu_done` (fired by `queue.on_submitted_work_done`) using only
/// non-blocking `PollType::Poll` ticks. Never calls `PollType::Wait`, because
/// `wgpu-core`'s `Device::maintain` holds `snatchable_lock.read()` across
/// `vkWaitForFences`, which would starve any concurrent `snatchable_lock.write()`
/// (buffer/view teardown) and stall `RenderGraph`, `fsr_fg`, and `queue.submit`.
fn wait_gpu_done(
    device: &wgpu::Device,
    gpu_done: &Receiver<Instant>,
    stop: &AtomicBool,
) -> Instant {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Ok(completed) = gpu_done.try_recv() {
            return completed;
        }
        if stop.load(Ordering::Acquire) || Instant::now() >= deadline {
            return Instant::now();
        }
        let _ = device.poll(wgpu::PollType::Poll);
        if let Ok(completed) = gpu_done.try_recv() {
            return completed;
        }
        thread::sleep(Duration::from_micros(500));
    }
}

/// RAII guard requesting 1 ms Windows multimedia timer resolution so
/// `thread::sleep(500us / 1ms)` in `fg_pacer` and `fg_presenter` does not
/// oversleep to the 15.6 ms default OS tick and corrupt pacing intervals.
#[cfg(target_os = "windows")]
struct TimerResolutionGuard;

#[cfg(target_os = "windows")]
impl TimerResolutionGuard {
    fn acquire() -> Self {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn timeBeginPeriod(u_period: u32) -> u32;
        }
        // SAFETY: paired with `timeEndPeriod(1)` in `Drop`.
        unsafe {
            timeBeginPeriod(1);
        }
        Self
    }
}

#[cfg(target_os = "windows")]
impl Drop for TimerResolutionGuard {
    fn drop(&mut self) {
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn timeEndPeriod(u_period: u32) -> u32;
        }
        // SAFETY: matches `timeBeginPeriod(1)` in `acquire`.
        unsafe {
            timeEndPeriod(1);
        }
    }
}

fn pacer_loop(
    device: wgpu::Device,
    rx: Receiver<PresentJob>,
    tx: SyncSender<PacedJob>,
    stop: Arc<AtomicBool>,
) {
    #[cfg(target_os = "windows")]
    let _timer_guard = TimerResolutionGuard::acquire();
    // 1 GHz synthetic counter matches Duration nanoseconds cleanly for AMD's
    // 10-sample estimator.
    let origin = Instant::now();
    let mut pacing = FramePacing::new(1_000_000_000);
    while let Ok(job) = rx.recv() {
        if stop.load(Ordering::Acquire) {
            let _ = job.done.send(PresentOutcome {
                needs_reconfigure: false,
            });
            continue;
        }
        if !job.generated || job.reset {
            pacing = FramePacing::new(1_000_000_000);
        }
        let completed_at = wait_gpu_done(&device, &job.gpu_done, &stop);
        let completed_ns = (completed_at
            .saturating_duration_since(origin)
            .as_nanos()
            .min((i64::MAX - 1) as u128) as i64)
            + 1;
        let interval_ns = if job.generated {
            pacing.sample(completed_ns, job.reset, job.tuning).max(0) as u64
        } else {
            0
        };
        let paced = PacedJob {
            surface: job.surface,
            surface_copy_dst: job.surface_copy_dst,
            vsync: job.vsync,
            frames: job.frames,
            interval: Duration::from_nanos(interval_ns),
            reset: job.reset,
            generated: job.generated,
            tuning: job.tuning,
            done: job.done,
        };
        if tx.send(paced).is_err() {
            break;
        }
    }
}

fn presenter_loop(
    device: wgpu::Device,
    queue: wgpu::Queue,
    mut blitter: FgCompositor,
    rx: Receiver<PacedJob>,
    stop: Arc<AtomicBool>,
    status: FrameGenStatus,
) {
    #[cfg(target_os = "windows")]
    let _timer_guard = TimerResolutionGuard::acquire();
    let mut last_present: Option<Instant> = None;
    let mut vsync_saturated = false;
    let mut saturated_streak: u8 = 0;
    let mut free_streak: u8 = 0;
    while let Ok(job) = rx.recv() {
        if stop.load(Ordering::Acquire) {
            let _ = job.done.send(PresentOutcome {
                needs_reconfigure: false,
            });
            continue;
        }
        if job.reset || !job.generated {
            last_present = None;
            vsync_saturated = false;
            saturated_streak = 0;
            free_streak = 0;
        }
        if !job.vsync {
            vsync_saturated = false;
            saturated_streak = 0;
            free_streak = 0;
        }
        let mut needs_reconfigure = false;
        let mut pair_swapchain_wait = Duration::ZERO;
        let mut presented_count = 0usize;
        for frame in job.frames {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let acquire_start = Instant::now();
            let surface_tex = match job.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(tex)
                | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    needs_reconfigure = true;
                    break;
                }
                wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                    continue;
                }
                other => {
                    warn!(
                        "fsr_fg: surface acquire failed on frame {} (interp={}): {other:?}",
                        frame.frame_id, frame.interpolated
                    );
                    continue;
                }
            };
            pair_swapchain_wait += acquire_start.elapsed();
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(if frame.interpolated {
                    "fg_present_interp"
                } else {
                    "fg_present_real"
                }),
            });
            let can_copy = job.surface_copy_dst
                && frame.texture.size() == surface_tex.texture.size()
                && frame.texture.format().remove_srgb_suffix()
                    == surface_tex.texture.format().remove_srgb_suffix();
            if can_copy {
                encoder.copy_texture_to_texture(
                    frame.texture.as_image_copy(),
                    surface_tex.texture.as_image_copy(),
                    frame.texture.size(),
                );
            } else {
                blitter.encode(
                    &device,
                    &queue,
                    &mut encoder,
                    &frame.texture,
                    None,
                    None,
                    &surface_tex.texture,
                    None,
                );
            }
            // Submit the swapchain copy BEFORE waiting for the pacing deadline
            // (matching AMD's presentation loop) so the copy executes in
            // parallel with the wait and both interpolated and real frames are
            // evenly spaced from `last_present`. When VSync is already
            // back-pressuring swapchain acquire/present at the monitor's
            // refresh ceiling, skip the software sleep so presents never
            // double-wait across VBlanks; below ceiling (including VRR
            // G-Sync/FreeSync + VSync), keep `hybrid_wait_until` active.
            queue.submit([encoder.finish()]);
            if !(job.vsync && vsync_saturated)
                && let Some(prev) = last_present
                && !job.interval.is_zero()
            {
                hybrid_wait_until(prev + job.interval, job.tuning, &stop);
            }
            let now = Instant::now();
            if let Some(prev) = last_present {
                status.record_present_interval_ms(now.duration_since(prev).as_secs_f64() * 1000.0);
            }
            last_present = Some(now);
            let present_start = Instant::now();
            crate::latency::presenter_present_start(frame.latency_frame, frame.interpolated);
            queue.present(surface_tex);
            crate::latency::presenter_present_end(frame.latency_frame, frame.interpolated);
            pair_swapchain_wait += present_start.elapsed();
            presented_count += 1;
        }
        if job.vsync && presented_count > 0 {
            if pair_swapchain_wait >= Duration::from_millis(2) {
                saturated_streak = saturated_streak.saturating_add(1);
                free_streak = 0;
                if saturated_streak >= 2 {
                    vsync_saturated = true;
                }
            } else {
                free_streak = free_streak.saturating_add(1);
                saturated_streak = 0;
                if free_streak >= 3 {
                    vsync_saturated = false;
                }
            }
        }
        let _ = job.done.send(PresentOutcome { needs_reconfigure });
    }
}

fn hybrid_wait_until(target: Instant, tuning: FramePacingTuning, stop: &AtomicBool) {
    let spin_window = Duration::from_millis(u64::from(tuning.hybrid_spin_ms));
    while let Some(remaining) = target.checked_duration_since(Instant::now()) {
        if stop.load(Ordering::Acquire) {
            break;
        }
        if tuning.allow_hybrid_spin && remaining > spin_window {
            thread::sleep((remaining - spin_window).min(Duration::from_millis(1)));
        } else {
            std::hint::spin_loop();
        }
    }
}

fn dump_texture_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex: &wgpu::Texture,
    path: &Path,
) -> Result<(), String> {
    let w = tex.width();
    let h = tex.height();
    let bpp = 4u32;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_row = (w * bpp).div_ceil(align) * align;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("fg_dump_readback"),
        size: u64::from(padded_row) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("fg_dump_copy"),
    });
    encoder.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(h),
            },
        },
        tex.size(),
    );
    let sub = queue.submit([encoder.finish()]);
    let slice = buf.slice(..);
    let (tx, rx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: Some(sub),
        timeout: Some(Duration::from_secs(5)),
    });
    rx.recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let mapped = slice.get_mapped_range().map_err(|e| e.to_string())?;
    let is_bgra = matches!(
        tex.format().remove_srgb_suffix(),
        wgpu::TextureFormat::Bgra8Unorm
    );
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    let mapped_bytes: &[u8] = &mapped;
    for y in 0..h {
        let row = &mapped_bytes[(y * padded_row) as usize..(y * padded_row + w * bpp) as usize];
        for px in row.as_chunks::<4>().0 {
            if is_bgra {
                rgb.extend_from_slice(&[px[2], px[1], px[0]]);
            } else {
                rgb.extend_from_slice(&[px[0], px[1], px[2]]);
            }
        }
    }
    drop(mapped);
    buf.unmap();
    let img = image::RgbImage::from_raw(w, h, rgb)
        .ok_or_else(|| "invalid dump image dimensions".to_string())?;
    img.save(path).map_err(|e| e.to_string())?;
    info!("fsr_fg: saved diagnostic capture {}", path.display());
    Ok(())
}

// ---------------------------------------------------------------------------
// Self-contained GPU pass timer for `fsr_fg` (`KJK_PASS_TIMES=1`).
// Runs in the same submission right after `fg_cmd` finishes (since FG runs in
// `render_system`, after Bevy's `RenderGraph` pass_times resolve has submitted).
// ---------------------------------------------------------------------------

const TIMER_FREE: u8 = 0;
const TIMER_RECORDED: u8 = 1;
const TIMER_READING: u8 = 2;
const TIMER_SLOTS: usize = 4;
const TIMER_WINDOW: u32 = 300;

struct TimerSlot {
    set: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
    state: Arc<AtomicU8>,
    used: u32,
}

#[derive(Default)]
struct TimerTotals {
    own_sum_ms: f64,
    span_sum_ms: f64,
    frames: u32,
    cpu_retire_ms: f64,
    cpu_dispatch_ms: f64,
    cpu_submit_ms: f64,
    cpu_send_ms: f64,
    cpu_frames: u32,
}

struct FgPassTimer {
    device: wgpu::Device,
    period_ns: f64,
    slots: Vec<TimerSlot>,
    totals: Arc<Mutex<TimerTotals>>,
}

impl FgPassTimer {
    fn new(device: wgpu::Device, period_ns: f64) -> Self {
        Self {
            device,
            period_ns,
            slots: Vec::with_capacity(TIMER_SLOTS),
            totals: Arc::new(Mutex::new(TimerTotals::default())),
        }
    }

    fn record_cpu(&mut self, retire: f64, dispatch: f64, submit: f64, send: f64) {
        if let Ok(mut totals) = self.totals.lock() {
            totals.cpu_retire_ms += retire;
            totals.cpu_dispatch_ms += dispatch;
            totals.cpu_submit_ms += submit;
            totals.cpu_send_ms += send;
            totals.cpu_frames += 1;
        }
    }

    fn begin(&mut self) -> Option<(usize, wgpu::QuerySet)> {
        if let Some(idx) = self
            .slots
            .iter()
            .position(|s| s.state.load(Ordering::Acquire) == TIMER_FREE)
        {
            self.slots[idx].used = 0;
            return Some((idx, self.slots[idx].set.clone()));
        }
        if self.slots.len() >= TIMER_SLOTS {
            return None;
        }
        let bytes = u64::from(FG_TIMED_PASSES) * 2 * 8;
        let set = self.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("fsr_fg_pass_times"),
            ty: wgpu::QueryType::Timestamp,
            count: FG_TIMED_PASSES * 2,
        });
        let resolved = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fsr_fg_pass_times_resolved"),
            size: bytes,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let read = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fsr_fg_pass_times_read"),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let idx = self.slots.len();
        self.slots.push(TimerSlot {
            set: set.clone(),
            resolved,
            read,
            state: Arc::new(AtomicU8::new(TIMER_FREE)),
            used: 0,
        });
        Some((idx, set))
    }

    fn resolve(&mut self, encoder: &mut wgpu::CommandEncoder, idx: usize, used: u32) {
        let Some(slot) = self.slots.get_mut(idx) else {
            return;
        };
        let used = used.min(FG_TIMED_PASSES);
        if used == 0 {
            return;
        }
        slot.used = used;
        encoder.resolve_query_set(&slot.set, 0..used * 2, &slot.resolved, 0);
        encoder.copy_buffer_to_buffer(&slot.resolved, 0, &slot.read, 0, u64::from(used) * 2 * 8);
        slot.state.store(TIMER_RECORDED, Ordering::Release);
    }

    fn poll_readback(&mut self) {
        let period_ns = self.period_ns;
        for slot in &self.slots {
            if slot
                .state
                .compare_exchange(
                    TIMER_RECORDED,
                    TIMER_READING,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_err()
            {
                continue;
            }
            let read = slot.read.clone();
            let state = Arc::clone(&slot.state);
            let totals = Arc::clone(&self.totals);
            let used = slot.used;
            slot.read
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |res| {
                    if res.is_ok()
                        && let Ok(data) = read.slice(..).get_mapped_range()
                    {
                        let bytes: &[u8] = &data;
                        let mut own_ms = 0.0;
                        let mut start = u64::MAX;
                        let mut end = 0u64;
                        let mut valid = true;
                        for pair in 0..used as usize {
                            let b_off = pair * 16;
                            let e_off = b_off + 8;
                            let b = u64::from_le_bytes(
                                bytes[b_off..b_off + 8].try_into().unwrap_or([0; 8]),
                            );
                            let e = u64::from_le_bytes(
                                bytes[e_off..e_off + 8].try_into().unwrap_or([0; 8]),
                            );
                            let dt_ms = e.saturating_sub(b) as f64 * period_ns / 1.0e6;
                            if b == 0 || e <= b || dt_ms > 100.0 {
                                valid = false;
                                break;
                            }
                            own_ms += dt_ms;
                            start = start.min(b);
                            end = end.max(e);
                        }
                        drop(data);
                        read.unmap();
                        if valid
                            && used > 0
                            && end > start
                            && let Ok(mut totals) = totals.lock()
                        {
                            totals.own_sum_ms += own_ms;
                            totals.span_sum_ms += (end - start) as f64 * period_ns / 1.0e6;
                            totals.frames += 1;
                            if totals.frames >= TIMER_WINDOW {
                                log_fg_timer(&mut totals);
                            }
                        }
                    } else {
                        read.unmap();
                    }
                    state.store(TIMER_FREE, Ordering::Release);
                });
        }
        let _ = self.device.poll(wgpu::PollType::Poll);
    }
}

impl Drop for FgPassTimer {
    fn drop(&mut self) {
        self.poll_readback();
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        if let Ok(mut totals) = self.totals.lock()
            && totals.frames > 0
        {
            log_fg_timer(&mut totals);
        }
    }
}

fn log_fg_timer(totals: &mut TimerTotals) {
    let count = f64::from(totals.frames.max(1));
    let cpu_count = f64::from(totals.cpu_frames.max(1));
    info!(
        "pass times: fsr_fg own passes {:.3} ms, first start to last end {:.3} ms, over {} readings (cpu retire {:.3} ms, dispatch {:.3} ms, compose+submit {:.3} ms, send {:.3} ms)",
        totals.own_sum_ms / count,
        totals.span_sum_ms / count,
        totals.frames,
        totals.cpu_retire_ms / cpu_count,
        totals.cpu_dispatch_ms / cpu_count,
        totals.cpu_submit_ms / cpu_count,
        totals.cpu_send_ms / cpu_count,
    );
    *totals = TimerTotals::default();
}
