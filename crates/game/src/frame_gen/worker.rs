//! Dedicated worker thread owning the non-`Send` `FfxWgpuBackend`,
//! `FfxOpticalflowContext`, `FfxFrameInterpolationContext`, and their five
//! shared textures.
//!
//! Always drives `ffx_frame_interpolation_prepare`,
//! `ffx_opticalflow_context_dispatch`, and `ffx_frame_interpolation_dispatch`
//! directly (rather than the composite `FfxFsr3Context`), so world-space
//! camera position and orthonormal basis vectors are passed every frame and
//! `sp-fidelity`'s SDK-P34 outgoing-geometry reconstruction stays active across
//! every AA/upscaling mode (FSR 3.1, DLSS, TAA, kjk upscaler, native).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

use bevy::log::{info, warn};
use bevy::math::{UVec2, Vec2, Vec3};
use sp_fidelity::frameinterpolation::{
    FFX_FRAMEINTERPOLATION_DISPATCH_DRAW_DEBUG_RESET_INDICATORS,
    FFX_FRAMEINTERPOLATION_DISPATCH_DRAW_DEBUG_TEAR_LINES,
    FFX_FRAMEINTERPOLATION_DISPATCH_DRAW_DEBUG_VIEW, FFX_FRAMEINTERPOLATION_ENABLE_DEPTH_INFINITE,
    FFX_FRAMEINTERPOLATION_ENABLE_DEPTH_INVERTED, FfxFrameInterpolationContext,
    FfxFrameInterpolationContextDescription, FfxFrameInterpolationDispatchDescription,
    FfxFrameInterpolationPrepareDescription, ffx_frame_interpolation_context_create,
    ffx_frame_interpolation_context_destroy, ffx_frame_interpolation_context_get_gpu_memory_usage,
    ffx_frame_interpolation_dispatch, ffx_frame_interpolation_get_shared_resource_descriptions,
    ffx_frame_interpolation_prepare, ffx_frame_interpolation_set_outgoing_reconstruction,
};
use sp_fidelity::interface::FfxInterfaceRef;
use sp_fidelity::opticalflow::{
    FfxOpticalflowContext, FfxOpticalflowContextDescription, FfxOpticalflowDispatchDescription,
    ffx_opticalflow_context_create, ffx_opticalflow_context_destroy,
    ffx_opticalflow_context_dispatch, ffx_opticalflow_context_get_gpu_memory_usage,
    ffx_opticalflow_get_shared_resource_descriptions,
};
use sp_fidelity::types::{
    FFX_RESOURCE_STATE_COMPUTE_READ, FFX_RESOURCE_STATE_UNORDERED_ACCESS,
    FfxBackbufferTransferFunction, FfxCreateResourceDescription, FfxDimensions2D, FfxEffect,
    FfxFloatCoords2D, FfxRect2D, FfxResource, FfxResourceDescription, FfxSurfaceFormat,
};
use sp_fidelity_wgpu::{FfxWgpuBackend, FfxWgpuPassTimestamps, ffx_get_interface_wgpu};

use super::FgDebugFlags;

type Backend = Rc<RefCell<FfxWgpuBackend>>;

/// Context creation key; any change rebuilds optical flow + interpolation contexts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContextKey {
    pub max_render: UVec2,
    pub display_size: UVec2,
    pub backbuffer_format: wgpu::TextureFormat,
    pub outgoing_reconstruction: bool,
}

/// Camera pose in world space for `ffx_frame_interpolation_prepare`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CameraBasis {
    pub position: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
}

/// One frame sent to the frame-generation worker.
pub(crate) struct FgDispatch {
    pub key: ContextKey,
    pub frame_id: u64,
    pub hudless_color: wgpu::Texture,
    pub depth: wgpu::Texture,
    pub motion_vectors: wgpu::Texture,
    pub distortion_field: Option<wgpu::Texture>,
    pub output: wgpu::Texture,
    pub render_size: UVec2,
    pub display_size: UVec2,
    pub jitter: Vec2,
    pub motion_scale: Vec2,
    pub frame_time_ms: f32,
    pub camera_near: f32,
    pub camera_far: f32,
    pub fov_vertical: f32,
    pub camera: CameraBasis,
    pub reset: bool,
    pub debug: FgDebugFlags,
    pub timestamps: Option<(wgpu::QuerySet, u32, u32)>,
}

pub(crate) enum Request {
    Context(ContextKey),
    Dispatch(Box<FgDispatch>),
    Destroy,
}

pub(crate) type ContextReply = (ContextKey, Result<(), String>);
pub(crate) type DispatchReply = Result<(wgpu::CommandBuffer, u32), String>;

struct Live {
    key: ContextKey,
    of: FfxOpticalflowContext,
    fi: FfxFrameInterpolationContext,
    of_vector: (wgpu::Texture, FfxResourceDescription),
    of_scd: (wgpu::Texture, FfxResourceDescription),
    dilated_depth: (wgpu::Texture, FfxResourceDescription),
    dilated_motion: (wgpu::Texture, FfxResourceDescription),
    reconstructed_prev_depth: (wgpu::Texture, FfxResourceDescription),
}

impl Live {
    fn destroy(&mut self) {
        let _ = ffx_frame_interpolation_context_destroy(&mut self.fi);
        let _ = ffx_opticalflow_context_destroy(&mut self.of);
    }
}

pub(crate) fn spawn(
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline_cache: Option<std::sync::Arc<wgpu::PipelineCache>>,
    requests: Receiver<Request>,
    contexts: Sender<ContextReply>,
    dispatches: Sender<DispatchReply>,
) {
    let spawned = std::thread::Builder::new()
        .name("fsr_fg".into())
        .spawn(move || {
            run(
                &device,
                queue,
                pipeline_cache,
                &requests,
                &contexts,
                &dispatches,
            )
        });
    if let Err(error) = spawned {
        warn!("fsr_fg: worker thread could not start: {error}");
    }
}

fn run(
    device: &wgpu::Device,
    queue: wgpu::Queue,
    pipeline_cache: Option<std::sync::Arc<wgpu::PipelineCache>>,
    requests: &Receiver<Request>,
    contexts: &Sender<ContextReply>,
    dispatches: &Sender<DispatchReply>,
) {
    let (backend, interface) = ffx_get_interface_wgpu(device);
    backend.borrow_mut().set_queue(queue);
    if pipeline_cache.is_some() {
        backend.borrow_mut().set_pipeline_cache(pipeline_cache);
    }
    if fp16_off() {
        backend.borrow_mut().set_fp16_supported(false);
        info!("fsr_fg: 16-bit shaders are off (KJK_FSR_FP16=off)");
    }
    let mut live: Option<Live> = None;
    while let Ok(request) = requests.recv() {
        match request {
            Request::Context(key) => {
                if live.as_ref().is_some_and(|l| l.key == key) {
                    let _ = contexts.send((key, Ok(())));
                    continue;
                }
                if let Some(mut old) = live.take() {
                    old.destroy();
                }
                let made = crate::crash::catch_panic(|| create(&backend, &interface, key))
                    .map_err(|panic| {
                        format!("FSR 3.1 frame generation panicked creating context: {panic}")
                    })
                    .and_then(|res| res);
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
                    Some(made) if made.key == frame.key => {
                        let recorded =
                            crate::crash::catch_panic(|| dispatch(device, &backend, made, *frame));
                        match recorded {
                            Ok(reply) => reply,
                            Err(panic) => {
                                if let Some(mut old) = live.take() {
                                    let _ = crate::crash::catch_panic(|| old.destroy());
                                }
                                Err(format!(
                                    "FSR 3.1 frame generation panicked recording a frame: {panic}"
                                ))
                            }
                        }
                    }
                    _ => Err("no frame-generation context for this frame's sizes".into()),
                };
                if dispatches.send(reply).is_err() {
                    break;
                }
            }
            Request::Destroy => {
                if let Some(mut old) = live.take() {
                    let _ = crate::crash::catch_panic(|| old.destroy());
                    info!("fsr_fg: released optical flow + frame interpolation contexts");
                }
            }
        }
    }
    if let Some(mut old) = live.take() {
        old.destroy();
    }
}

fn forced_failure() -> bool {
    std::env::var("KJK_FG_FAIL").is_ok_and(|value| value.trim() == "1")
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

pub(crate) fn ffx_surface_format(format: wgpu::TextureFormat) -> FfxSurfaceFormat {
    match format.remove_srgb_suffix() {
        wgpu::TextureFormat::Rgba8Unorm => FfxSurfaceFormat::R8G8B8A8Unorm,
        wgpu::TextureFormat::Bgra8Unorm => FfxSurfaceFormat::B8G8R8A8Unorm,
        wgpu::TextureFormat::Rgba16Float => FfxSurfaceFormat::R16G16B16A16Float,
        wgpu::TextureFormat::Rgb10a2Unorm => FfxSurfaceFormat::R10G10B10A2Unorm,
        _ => FfxSurfaceFormat::R8G8B8A8Unorm,
    }
}

fn create(backend: &Backend, interface: &FfxInterfaceRef, key: ContextKey) -> Result<Live, String> {
    if forced_failure() {
        panic!("KJK_FG_FAIL=1 makes every FSR frame-generation context fail");
    }
    let started = Instant::now();
    info!(
        "fsr_fg: creating optical flow + frame interpolation contexts for render<={}x{}, display={}x{}, format={:?}",
        key.max_render.x,
        key.max_render.y,
        key.display_size.x,
        key.display_size.y,
        key.backbuffer_format
    );
    let mut of = FfxOpticalflowContext::default();
    ffx_opticalflow_context_create(
        &mut of,
        &FfxOpticalflowContextDescription {
            backend_interface: interface.clone(),
            flags: 0,
            resolution: dimensions(key.display_size),
        },
    )
    .map_err(|code| format!("optical flow context creation failed ({code:#x})"))?;

    let mut fi = FfxFrameInterpolationContext::default();
    let ffx_fmt = ffx_surface_format(key.backbuffer_format);
    let fi_flags =
        FFX_FRAMEINTERPOLATION_ENABLE_DEPTH_INVERTED | FFX_FRAMEINTERPOLATION_ENABLE_DEPTH_INFINITE;
    if let Err(code) = ffx_frame_interpolation_context_create(
        &mut fi,
        &FfxFrameInterpolationContextDescription {
            flags: fi_flags,
            max_render_size: dimensions(key.max_render),
            display_size: dimensions(key.display_size),
            back_buffer_format: ffx_fmt,
            previous_interpolation_source_format: ffx_fmt,
            backend_interface: interface.clone(),
        },
    ) {
        let _ = ffx_opticalflow_context_destroy(&mut of);
        return Err(format!(
            "frame interpolation context creation failed ({code:#x})"
        ));
    }

    let _ =
        ffx_frame_interpolation_set_outgoing_reconstruction(&mut fi, key.outgoing_reconstruction);

    let of_desc = ffx_opticalflow_get_shared_resource_descriptions(&of).map_err(|code| {
        let _ = ffx_frame_interpolation_context_destroy(&mut fi);
        let _ = ffx_opticalflow_context_destroy(&mut of);
        format!("optical flow shared resource descriptions failed ({code:#x})")
    })?;
    let fi_desc =
        ffx_frame_interpolation_get_shared_resource_descriptions(&fi).map_err(|code| {
            let _ = ffx_frame_interpolation_context_destroy(&mut fi);
            let _ = ffx_opticalflow_context_destroy(&mut of);
            format!("frame interpolation shared resource descriptions failed ({code:#x})")
        })?;

    let make = |effect: FfxEffect, desc: &FfxCreateResourceDescription<'_>| {
        backend
            .borrow()
            .ffx_create_texture_wgpu(effect, desc)
            .map(|tex| (tex, desc.resource_description))
            .map_err(|code| format!("shared texture {} creation failed ({code:#x})", desc.name))
    };

    let of_vector = make(FfxEffect::OpticalFlow, &of_desc.optical_flow_vector)?;
    let of_scd = make(FfxEffect::OpticalFlow, &of_desc.optical_flow_scd)?;
    let dilated_depth = make(FfxEffect::FrameInterpolation, &fi_desc.dilated_depth)?;
    let dilated_motion = make(
        FfxEffect::FrameInterpolation,
        &fi_desc.dilated_motion_vectors,
    )?;
    let reconstructed_prev_depth = make(
        FfxEffect::FrameInterpolation,
        &fi_desc.reconstructed_prev_nearest_depth,
    )?;

    let of_mem = ffx_opticalflow_context_get_gpu_memory_usage(&of)
        .map(|u| u.total_usage_in_bytes)
        .unwrap_or(0);
    let fi_mem = ffx_frame_interpolation_context_get_gpu_memory_usage(&fi)
        .map(|u| u.total_usage_in_bytes)
        .unwrap_or(0);
    info!(
        "fsr_fg: context built in {:.1} ms for render<= {}x{}, display {}x{} ({:?}, outgoing_p34={}); GPU memory {:.1} MiB (OF {:.1} + FI {:.1})",
        started.elapsed().as_secs_f64() * 1000.0,
        key.max_render.x,
        key.max_render.y,
        key.display_size.x,
        key.display_size.y,
        key.backbuffer_format,
        key.outgoing_reconstruction,
        (of_mem + fi_mem) as f64 / (1024.0 * 1024.0),
        of_mem as f64 / (1024.0 * 1024.0),
        fi_mem as f64 / (1024.0 * 1024.0),
    );

    Ok(Live {
        key,
        of,
        fi,
        of_vector,
        of_scd,
        dilated_depth,
        dilated_motion,
        reconstructed_prev_depth,
    })
}

fn dispatch(
    device: &wgpu::Device,
    backend: &Backend,
    live: &mut Live,
    frame: FgDispatch,
) -> DispatchReply {
    let encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("fsr_fg"),
    });

    let (command_list, result) = {
        let mut backend_ref = backend.borrow_mut();
        backend_ref.set_pass_timestamps(frame.timestamps.as_ref().map(|(set, first, count)| {
            FfxWgpuPassTimestamps {
                query_set: set.clone(),
                first: *first,
                count: *count,
                used: std::cell::Cell::new(0),
            }
        }));
        let read = FFX_RESOURCE_STATE_COMPUTE_READ;
        let write = FFX_RESOURCE_STATE_UNORDERED_ACCESS;
        let command_list = backend_ref.ffx_get_command_list_wgpu(encoder);

        let color =
            backend_ref.ffx_get_resource_wgpu(&frame.hudless_color, "FG_HudlessColor", read);
        let depth = backend_ref.ffx_get_resource_wgpu(&frame.depth, "FG_InputDepth", read);
        let motion =
            backend_ref.ffx_get_resource_wgpu(&frame.motion_vectors, "FG_InputMotion", read);
        let output =
            backend_ref.ffx_get_resource_wgpu(&frame.output, "FG_InterpolatedOutput", write);
        let distortion = frame
            .distortion_field
            .as_ref()
            .map_or_else(FfxResource::default, |tex| {
                backend_ref.ffx_get_resource_wgpu(tex, "FG_DistortionField", read)
            });

        let of_vec_write = backend_ref.ffx_get_described_resource_wgpu(
            &live.of_vector.0,
            live.of_vector.1,
            "OPTICALFLOW_Result",
            write,
        );
        let of_scd_write = backend_ref.ffx_get_described_resource_wgpu(
            &live.of_scd.0,
            live.of_scd.1,
            "OPTICALFLOW_SCDOutput",
            write,
        );
        let of_vec_read = backend_ref.ffx_get_described_resource_wgpu(
            &live.of_vector.0,
            live.of_vector.1,
            "OPTICALFLOW_Result",
            read,
        );
        let of_scd_read = backend_ref.ffx_get_described_resource_wgpu(
            &live.of_scd.0,
            live.of_scd.1,
            "OPTICALFLOW_SCDOutput",
            read,
        );
        let dilated_depth_w = backend_ref.ffx_get_described_resource_wgpu(
            &live.dilated_depth.0,
            live.dilated_depth.1,
            "FISHARED_DilatedDepth",
            write,
        );
        let dilated_motion_w = backend_ref.ffx_get_described_resource_wgpu(
            &live.dilated_motion.0,
            live.dilated_motion.1,
            "FISHARED_DilatedVelocity",
            write,
        );
        let recon_depth_w = backend_ref.ffx_get_described_resource_wgpu(
            &live.reconstructed_prev_depth.0,
            live.reconstructed_prev_depth.1,
            "FISHARED_ReconstructedPrevNearestDepth",
            write,
        );
        let dilated_depth_r = backend_ref.ffx_get_described_resource_wgpu(
            &live.dilated_depth.0,
            live.dilated_depth.1,
            "FISHARED_DilatedDepth",
            read,
        );
        let dilated_motion_r = backend_ref.ffx_get_described_resource_wgpu(
            &live.dilated_motion.0,
            live.dilated_motion.1,
            "FISHARED_DilatedVelocity",
            read,
        );
        let recon_depth_r = backend_ref.ffx_get_described_resource_wgpu(
            &live.reconstructed_prev_depth.0,
            live.reconstructed_prev_depth.1,
            "FISHARED_ReconstructedPrevNearestDepth",
            read,
        );

        let of_buf_size = FfxDimensions2D {
            width: live.of_vector.1.width,
            height: live.of_vector.1.height,
        };
        drop(backend_ref);

        let mut fi_flags = 0u32;
        if frame.debug.tear_lines {
            fi_flags |= FFX_FRAMEINTERPOLATION_DISPATCH_DRAW_DEBUG_TEAR_LINES;
        }
        if frame.debug.reset_indicators {
            fi_flags |= FFX_FRAMEINTERPOLATION_DISPATCH_DRAW_DEBUG_RESET_INDICATORS;
        }
        if frame.debug.debug_view {
            fi_flags |= FFX_FRAMEINTERPOLATION_DISPATCH_DRAW_DEBUG_VIEW;
        }

        let prep_res = ffx_frame_interpolation_prepare(
            &mut live.fi,
            &FfxFrameInterpolationPrepareDescription {
                flags: 0,
                command_list,
                render_size: dimensions(frame.render_size),
                jitter_offset: FfxFloatCoords2D {
                    x: frame.jitter.x,
                    y: frame.jitter.y,
                },
                motion_vector_scale: FfxFloatCoords2D {
                    x: frame.motion_scale.x,
                    y: frame.motion_scale.y,
                },
                frame_time_delta: frame.frame_time_ms,
                camera_near: frame.camera_near,
                camera_far: frame.camera_far,
                view_space_to_meters_factor: 1.0,
                camera_fov_angle_vertical: frame.fov_vertical,
                depth,
                motion_vectors: motion,
                frame_id: frame.frame_id,
                dilated_depth: dilated_depth_w,
                dilated_motion_vectors: dilated_motion_w,
                reconstructed_prev_depth: recon_depth_w,
                camera_position: frame.camera.position.to_array(),
                camera_up: frame.camera.up.to_array(),
                camera_right: frame.camera.right.to_array(),
                camera_forward: frame.camera.forward.to_array(),
            },
        );

        let of_res = if prep_res.is_ok() {
            ffx_opticalflow_context_dispatch(
                &mut live.of,
                &FfxOpticalflowDispatchDescription {
                    command_list,
                    color: color.clone(),
                    optical_flow_vector: of_vec_write,
                    optical_flow_scd: of_scd_write,
                    reset: frame.reset,
                    backbuffer_transfer_function: FfxBackbufferTransferFunction::Srgb as i32,
                    min_max_luminance: FfxFloatCoords2D { x: 0.0, y: 1.0 },
                },
            )
        } else {
            Ok(())
        };

        let fi_res = if prep_res.is_ok() && of_res.is_ok() {
            ffx_frame_interpolation_dispatch(
                &mut live.fi,
                &FfxFrameInterpolationDispatchDescription {
                    flags: fi_flags,
                    command_list,
                    display_size: dimensions(frame.display_size),
                    render_size: dimensions(frame.render_size),
                    current_back_buffer: color.clone(),
                    current_back_buffer_hud_less: color,
                    output,
                    interpolation_rect: FfxRect2D {
                        left: 0,
                        top: 0,
                        width: frame.display_size.x as i32,
                        height: frame.display_size.y as i32,
                    },
                    optical_flow_vector: of_vec_read,
                    optical_flow_scene_change_detection: of_scd_read,
                    optical_flow_buffer_size: of_buf_size,
                    optical_flow_scale: FfxFloatCoords2D {
                        x: 1.0 / frame.display_size.x.max(1) as f32,
                        y: 1.0 / frame.display_size.y.max(1) as f32,
                    },
                    optical_flow_block_size: 8,
                    camera_near: frame.camera_near,
                    camera_far: frame.camera_far,
                    camera_fov_angle_vertical: frame.fov_vertical,
                    view_space_to_meters_factor: 1.0,
                    frame_time_delta: frame.frame_time_ms,
                    reset: frame.reset,
                    back_buffer_transfer_function: FfxBackbufferTransferFunction::Srgb,
                    min_max_luminance: [0.0, 1.0],
                    frame_id: frame.frame_id,
                    dilated_depth: dilated_depth_r,
                    dilated_motion_vectors: dilated_motion_r,
                    reconstructed_prev_depth: recon_depth_r,
                    distortion_field: distortion,
                },
            )
        } else {
            Ok(())
        };

        let combined = prep_res
            .and(of_res)
            .and(fi_res)
            .map_err(|code| format!("FSR 3.1 FG dispatch refused ({code:#x})"));
        (command_list, combined)
    };

    let mut backend_ref = backend.borrow_mut();
    let encoder = backend_ref.ffx_take_command_list_wgpu(command_list);
    let job_error = backend_ref.take_job_error();
    let timed = backend_ref
        .set_pass_timestamps(None)
        .map_or(0, |pool| pool.used.get());
    result?;
    if let Some(error) = job_error {
        return Err(format!("FSR 3.1 FG GPU job failed: {error}"));
    }
    encoder
        .map(|encoder| (encoder.finish(), timed))
        .ok_or_else(|| "FSR 3.1 FG command encoder was not returned".into())
}

/// Phase 0 GPU validation helper: compiles and executes every optical-flow,
/// frame-interpolation, and SDK-P34 outgoing-reconstruction pipeline on a live
/// wgpu Vulkan/Metal/DX12 device to verify zero Naga translation panics and
/// zero wgpu validation errors.
#[cfg(feature = "probes")]
pub fn gpu_smoke_check() -> Result<String, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .map_err(|e| format!("no GPU adapter: {e}"))?;
    let info = adapter.get_info();
    let required = sp_fidelity_wgpu::required_features();
    let available = adapter.features();
    if !available.contains(required) {
        return Err(format!(
            "adapter {} ({:?}) missing required FG features: {:?}",
            info.name,
            info.backend,
            required - available
        ));
    }
    let optional = available & sp_fidelity_wgpu::optional_features();
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("fg_smoke"),
        required_features: required | optional,
        required_limits: adapter.limits(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
    }))
    .map_err(|e| format!("device creation failed: {e}"))?;

    let (backend, interface) = ffx_get_interface_wgpu(&device);
    let size = UVec2::new(640, 360);
    let mut report = Vec::new();

    for outgoing in [true, false] {
        let key = ContextKey {
            max_render: size,
            display_size: size,
            backbuffer_format: wgpu::TextureFormat::Bgra8UnormSrgb,
            outgoing_reconstruction: outgoing,
        };
        let mut live = create(&backend, &interface, key)?;
        let mk_tex = |label, format, usage| {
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
                format,
                usage,
                view_formats: &[],
            })
        };
        let color = mk_tex(
            "smoke_color",
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let depth = mk_tex(
            "smoke_depth",
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let motion = mk_tex(
            "smoke_motion",
            wgpu::TextureFormat::Rg16Float,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let output = mk_tex(
            "smoke_output",
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );

        let started = Instant::now();
        for frame_id in 0..4u64 {
            let debug = FgDebugFlags {
                debug_view: frame_id == 3,
                ..Default::default()
            };
            let (cmd, _) = dispatch(
                &device,
                &backend,
                &mut live,
                FgDispatch {
                    key,
                    frame_id,
                    hudless_color: color.clone(),
                    depth: depth.clone(),
                    motion_vectors: motion.clone(),
                    distortion_field: None,
                    output: output.clone(),
                    render_size: size,
                    display_size: size,
                    jitter: Vec2::ZERO,
                    motion_scale: -size.as_vec2(),
                    frame_time_ms: 16.67,
                    camera_near: f32::MAX,
                    camera_far: 0.05,
                    fov_vertical: 60f32.to_radians(),
                    camera: CameraBasis {
                        position: Vec3::new(frame_id as f32 * 0.1, 1.7, 0.0),
                        right: Vec3::X,
                        up: Vec3::Y,
                        forward: Vec3::NEG_Z,
                    },
                    reset: frame_id == 0,
                    debug,
                    timestamps: None,
                },
            )?;
            let idx = queue.submit([cmd]);
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: Some(idx),
                timeout: None,
            });
        }
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        live.destroy();
        report.push(format!(
            "outgoing_p34={outgoing}: 4 frames ok ({:.2} ms/frame incl poll)",
            elapsed_ms / 4.0
        ));
    }

    Ok(format!(
        "adapter={} backend={:?} f16={}: {}",
        info.name,
        info.backend,
        optional.contains(wgpu::Features::SHADER_F16),
        report.join("; ")
    ))
}
