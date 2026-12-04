//! The thread that owns FSR's backend, its context and the context's three
//! shared textures. None of them ever leaves this thread.
//!
//! The render world sends it two kinds of request. A context request names
//! the largest frame FSR will be given, the largest frame it will write, and
//! the context's flags. The thread makes the context and answers on the
//! context channel. A dispatch request carries the textures of one frame
//! and the numbers of the dispatch. The thread records FSR's passes into a
//! new command encoder and answers with the command buffer on the dispatch
//! channel.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use bevy::log::{info, warn};
use bevy::math::{UVec2, Vec2};
use sp_fidelity::fsr3upscaler::{
    FfxFsr3UpscalerContext, FfxFsr3UpscalerContextDescription, FfxFsr3UpscalerDispatchDescription,
    ffx_fsr3_upscaler_context_create, ffx_fsr3_upscaler_context_destroy,
    ffx_fsr3_upscaler_context_dispatch, ffx_fsr3_upscaler_context_get_gpu_memory_usage,
    ffx_fsr3_upscaler_get_shared_resource_descriptions,
};
use sp_fidelity::interface::FfxInterfaceRef;
use sp_fidelity::types::{
    FFX_RESOURCE_STATE_COMPUTE_READ, FFX_RESOURCE_STATE_UNORDERED_ACCESS,
    FfxCreateResourceDescription, FfxDimensions2D, FfxEffect, FfxFloatCoords2D, FfxMsgType, FfxResource, FfxResourceDescription,
};
use sp_fidelity_wgpu::{FfxWgpuBackend, FfxWgpuPassTimestamps, ffx_get_interface_wgpu};

type Backend = Rc<RefCell<FfxWgpuBackend>>;

/// What a context is made for. A dispatch whose sizes or flags differ needs
/// a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ContextKey {
    pub max_render: UVec2,
    pub max_upscale: UVec2,
    pub flags: u32,
}

/// One frame for FSR.
pub(super) struct Dispatch {
    pub key: ContextKey,
    pub color: wgpu::Texture,
    pub depth: wgpu::Texture,
    pub motion: wgpu::Texture,
    pub output: wgpu::Texture,
    /// The drawn frame is copied into a texture of its own size first
    /// (`KJK_FSR_COPY=1`).
    pub copy_color: bool,
    pub render_size: UVec2,
    pub upscale_size: UVec2,
    pub jitter: Vec2,
    pub motion_scale: Vec2,
    pub frame_time_ms: f32,
    pub reset: bool,
    pub camera_near: f32,
    pub camera_far: f32,
    pub fov_vertical: f32,
    /// Where FSR's passes write their timestamps (`KJK_PASS_TIMES=1`).
    pub timestamps: Option<(wgpu::QuerySet, u32, u32)>,
}

pub(super) enum Request {
    Context(ContextKey),
    Dispatch(Box<Dispatch>),
}

/// The answer to a context request: the key, and the error if the context
/// could not be made.
pub(super) type ContextReply = (ContextKey, Result<(), String>);
/// The command buffer, and how many of the timestamp pairs FSR's passes
/// wrote.
pub(super) type DispatchReply = Result<(wgpu::CommandBuffer, u32), String>;

/// The context FSR draws with, and the textures it needs from its caller.
struct Live {
    key: ContextKey,
    context: FfxFsr3UpscalerContext,
    /// The dilated depth, the dilated motion vectors and the reconstructed
    /// previous nearest depth, with the SDK's description of each.
    shared: [(wgpu::Texture, FfxResourceDescription); 3],
    /// The drawn frame's copy (`KJK_FSR_COPY=1`), made on first use.
    copy: Option<wgpu::Texture>,
}

const SHARED_NAMES: [&str; 3] = [
    "FSR3UPSCALER_DilatedDepth",
    "FSR3UPSCALER_DilatedVelocity",
    "FSR3UPSCALER_ReconstructedPrevNearestDepth",
];

/// Starts the thread. It runs until the render world drops its sender.
pub(super) fn spawn(
    device: wgpu::Device,
    requests: Receiver<Request>,
    contexts: Sender<ContextReply>,
    dispatches: Sender<DispatchReply>,
) {
    let spawned = std::thread::Builder::new()
        .name("fsr".into())
        .spawn(move || run(&device, &requests, &contexts, &dispatches));
    if let Err(error) = spawned {
        warn!("fsr: the thread could not start: {error}");
    }
}

fn run(
    device: &wgpu::Device,
    requests: &Receiver<Request>,
    contexts: &Sender<ContextReply>,
    dispatches: &Sender<DispatchReply>,
) {
    let (backend, interface) = ffx_get_interface_wgpu(device);
    if fp16_off() {
        backend.borrow_mut().set_fp16_supported(false);
        info!("fsr: 16-bit shaders are off (KJK_FSR_FP16=off)");
    }
    let mut live: Option<Live> = None;
    while let Ok(request) = requests.recv() {
        match request {
            Request::Context(key) => {
                if live.as_ref().is_some_and(|live| live.key == key) {
                    let _ = contexts.send((key, Ok(())));
                    continue;
                }
                if let Some(mut old) = live.take() {
                    let _ = ffx_fsr3_upscaler_context_destroy(&mut old.context);
                }
                let made = create(&backend, &interface, key);
                let reply = match made {
                    Ok(made) => {
                        live = Some(made);
                        Ok(())
                    }
                    Err(error) => Err(error),
                };
                let _ = contexts.send((key, reply));
            }
            Request::Dispatch(frame) => {
                let reply = match live.as_mut() {
                    Some(live) if live.key == frame.key => {
                        dispatch(device, &backend, live, *frame)
                    }
                    _ => Err("no context for this frame's sizes".into()),
                };
                if dispatches.send(reply).is_err() {
                    break;
                }
            }
        }
    }
    if let Some(mut old) = live.take() {
        let _ = ffx_fsr3_upscaler_context_destroy(&mut old.context);
    }
}

fn fp16_off() -> bool {
    std::env::var("KJK_FSR_FP16").is_ok_and(|value| value.trim().eq_ignore_ascii_case("off"))
}

fn dimensions(size: UVec2) -> FfxDimensions2D {
    FfxDimensions2D {
        width: size.x,
        height: size.y,
    }
}

fn message(kind: FfxMsgType, text: &str) {
    warn!("fsr: {kind:?}: {text}");
}

/// Makes a context and its shared textures, and logs how long that took and
/// how much GPU memory the context uses.
fn create(
    backend: &Backend,
    interface: &FfxInterfaceRef,
    key: ContextKey,
) -> Result<Live, String> {
    let started = Instant::now();
    let mut context = FfxFsr3UpscalerContext::default();
    ffx_fsr3_upscaler_context_create(
        &mut context,
        &FfxFsr3UpscalerContextDescription {
            flags: key.flags,
            max_render_size: dimensions(key.max_render),
            max_upscale_size: dimensions(key.max_upscale),
            fp_message: Some(message),
            backend_interface: interface.clone(),
        },
    )
    .map_err(|code| format!("the context could not be made ({code:#x})"))?;
    let descriptions = ffx_fsr3_upscaler_get_shared_resource_descriptions(&context)
        .map_err(|code| format!("the shared textures were not described ({code:#x})"))?;
    let shared = {
        let backend = backend.borrow();
        let make = |description: &FfxCreateResourceDescription<'_>| {
            backend
                .ffx_create_texture_wgpu(FfxEffect::Fsr3Upscaler, description)
                .map(|texture| (texture, description.resource_description))
                .map_err(|code| format!("a shared texture could not be made ({code:#x})"))
        };
        [
            make(&descriptions.dilated_depth)?,
            make(&descriptions.dilated_motion_vectors)?,
            make(&descriptions.reconstructed_prev_nearest_depth)?,
        ]
    };
    let took = started.elapsed();
    let internal = ffx_fsr3_upscaler_context_get_gpu_memory_usage(&mut context)
        .map(|usage| usage.total_usage_in_bytes)
        .unwrap_or(0);
    // Each shared texture takes 4 bytes a pixel of the largest drawn frame.
    let shared_bytes = 12 * u64::from(key.max_render.x) * u64::from(key.max_render.y);
    info!(
        "fsr: context made in {:.1} ms for a drawn frame of at most {}x{} and a shown frame of at most {}x{}. It uses {:.1} MiB of GPU memory, and its shared textures use {:.1} MiB more.",
        took.as_secs_f64() * 1000.0,
        key.max_render.x,
        key.max_render.y,
        key.max_upscale.x,
        key.max_upscale.y,
        internal as f64 / (1024.0 * 1024.0),
        shared_bytes as f64 / (1024.0 * 1024.0),
    );
    Ok(Live {
        key,
        context,
        shared,
        copy: None,
    })
}

/// Records FSR's passes for one frame into a new command encoder.
fn dispatch(
    device: &wgpu::Device,
    backend: &Backend,
    live: &mut Live,
    frame: Dispatch,
) -> DispatchReply {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("fsr_upscale"),
    });
    let color = if frame.copy_color {
        let size = live.key.max_render;
        let copy = live
            .copy
            .get_or_insert_with(|| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("fsr_color"),
                    size: wgpu::Extent3d {
                        width: size.x,
                        height: size.y,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: frame.color.format(),
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                })
            })
            .clone();
        encoder.copy_texture_to_texture(
            frame.color.as_image_copy(),
            copy.as_image_copy(),
            wgpu::Extent3d {
                width: frame.render_size.x,
                height: frame.render_size.y,
                depth_or_array_layers: 1,
            },
        );
        copy
    } else {
        frame.color
    };
    let description = {
        let mut backend = backend.borrow_mut();
        backend.set_pass_timestamps(frame.timestamps.as_ref().map(|(set, first, count)| {
            FfxWgpuPassTimestamps {
                query_set: set.clone(),
                first: *first,
                count: *count,
                used: std::cell::Cell::new(0),
            }
        }));
        let read = FFX_RESOURCE_STATE_COMPUTE_READ;
        let command_list = backend.ffx_get_command_list_wgpu(encoder);
        let [dilated_depth, dilated_motion_vectors, reconstructed_prev_nearest_depth] =
            std::array::from_fn(|index| {
                let (texture, description) = &live.shared[index];
                backend.ffx_get_described_resource_wgpu(
                    texture,
                    *description,
                    SHARED_NAMES[index],
                    FFX_RESOURCE_STATE_UNORDERED_ACCESS,
                )
            });
        FfxFsr3UpscalerDispatchDescription {
            command_list,
            color: backend.ffx_get_resource_wgpu(&color, "FSR3_InputColor", read),
            depth: backend.ffx_get_resource_wgpu(&frame.depth, "FSR3_InputDepth", read),
            motion_vectors: backend.ffx_get_resource_wgpu(
                &frame.motion,
                "FSR3_InputMotionVectors",
                read,
            ),
            exposure: FfxResource::default(),
            reactive: FfxResource::default(),
            transparency_and_composition: FfxResource::default(),
            dilated_depth,
            dilated_motion_vectors,
            reconstructed_prev_nearest_depth,
            output: backend.ffx_get_resource_wgpu(
                &frame.output,
                "FSR3_UpscaledOutput",
                FFX_RESOURCE_STATE_UNORDERED_ACCESS,
            ),
            jitter_offset: FfxFloatCoords2D {
                x: frame.jitter.x,
                y: frame.jitter.y,
            },
            motion_vector_scale: FfxFloatCoords2D {
                x: frame.motion_scale.x,
                y: frame.motion_scale.y,
            },
            render_size: dimensions(frame.render_size),
            upscale_size: dimensions(frame.upscale_size),
            enable_sharpening: false,
            sharpness: 0.0,
            frame_time_delta: frame.frame_time_ms,
            pre_exposure: 1.0,
            reset: frame.reset,
            camera_near: frame.camera_near,
            camera_far: frame.camera_far,
            camera_fov_angle_vertical: frame.fov_vertical,
            view_space_to_meters_factor: 1.0,
            flags: 0,
        }
    };
    // The dispatch borrows the backend itself, through the context.
    let dispatched = ffx_fsr3_upscaler_context_dispatch(&mut live.context, &description);
    let mut backend = backend.borrow_mut();
    let encoder = backend.ffx_take_command_list_wgpu(description.command_list);
    let job_error = backend.take_job_error();
    let timed = backend
        .set_pass_timestamps(None)
        .map_or(0, |pool| pool.used.get());
    if let Err(code) = dispatched {
        return Err(format!("the dispatch was refused ({code:#x})"));
    }
    if let Some(error) = job_error {
        return Err(format!("a job failed: {error}"));
    }
    encoder
        .map(|encoder| (encoder.finish(), timed))
        .ok_or_else(|| "the command encoder was not given back".into())
}
