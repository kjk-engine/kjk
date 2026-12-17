//! Dedicated Vulkan present queue (`Q_pres`, Queue Family 0 Index 1) and
//! FG-owned raw `VkSwapchainKHR` for zero-interference paced dual-frame
//! presentation (`KJK_FG_MULTI_QUEUE=1`).
//!
//! Architecture (matching AMD's `FrameInterpolationSwapchainVK` design while
//! respecting `wgpu-core`'s single-queue `EXCLUSIVE` image invariant):
//! - `Q_pres` lives in Queue Family 0, index 1 (`latency/vulkan.rs` reserves
//!   two priorities on Family 0 at device creation). Because `Q_gfx` and
//!   `Q_pres` share Family 0, `VK_SHARING_MODE_EXCLUSIVE` textures need zero
//!   queue-family ownership transfers.
//! - `Q_pres` is registered via `vkQueueNotifyOutOfBandNV(PRESENT)` so
//!   `OUT_OF_BAND_PRESENT_*` markers are spec-valid on NVIDIA GPUs.
//! - While active, `wgpu`'s swapchain on the primary surface is unconfigured
//!   and this module owns the sole `VkSwapchainKHR` (with
//!   `VkSwapchainLatencyCreateInfoNV`, `VkPresentIdKHR`, and optional
//!   `VK_KHR_present_wait`).
//! - Synchronization is strictly two-way via Vulkan timeline semaphores:
//!   `Q_gfx` signals `ready_timeline = ready_val` after recording `fg_cmd` +
//!   UI compose + a 1x1 `copy_texture_to_buffer` layout pin (leaving every
//!   source image in `VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL` inside
//!   `wgpu-core`'s tracker). `Q_pres` waits on `ready_timeline`, copies from
//!   `TRANSFER_SRC_OPTIMAL` into its swapchain image without modifying the
//!   source layout, presents on `Q_pres`, and signals `done_timeline = done_val`.
//!   Before `Q_gfx` reuses a slot, it stages `add_wait_semaphore(done_timeline,
//!   slot_done_val)` under `queue_submit_lock`.

#![cfg(any(windows, target_os = "linux"))]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ash::{khr, vk};
use bevy::log::{info, warn};
use bevy::math::UVec2;

use super::FrameGenStatus;
use super::pacing::{HighResWaiter, VrrDetector, dwm_vblank_period};

const CMD_RING: usize = 4;

struct CmdSlot {
    cmd: vk::CommandBuffer,
    acquire_sem: vk::Semaphore,
    present_sem: vk::Semaphore,
    fence: vk::Fence,
}

struct OwnedSwapchain {
    raw: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    extent: vk::Extent2D,
    vsync: bool,
}

/// Shared two-way timeline state between `Q_gfx` (`FgPresenterInner`) and
/// `Q_pres` (`VkPresentEngine`).
pub(crate) struct VkPresentSync {
    _device: wgpu::Device,
    raw_device: ash::Device,
    /// Signaled by `Q_pres` after it finishes reading a slot's composed textures.
    pub(crate) done_timeline: vk::Semaphore,
    next_done: AtomicU64,
}

impl VkPresentSync {
    fn new(device: &wgpu::Device, raw_device: ash::Device) -> Option<Arc<Self>> {
        let mut kind = vk::SemaphoreTypeCreateInfo::default()
            .semaphore_type(vk::SemaphoreType::TIMELINE)
            .initial_value(0);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
        let done_timeline = unsafe { raw_device.create_semaphore(&info, None) }.ok()?;
        Some(Arc::new(Self {
            _device: device.clone(),
            raw_device,
            done_timeline,
            next_done: AtomicU64::new(0),
        }))
    }

    pub(crate) fn next_done_value(&self) -> u64 {
        self.next_done.fetch_add(1, Ordering::AcqRel) + 1
    }
}

impl Drop for VkPresentSync {
    fn drop(&mut self) {
        unsafe {
            self.raw_device.destroy_semaphore(self.done_timeline, None);
        }
    }
}

/// Dedicated Vulkan present engine bound to Queue Family 0, Index 1 (`Q_pres`).
pub(crate) struct VkPresentEngine {
    _device: wgpu::Device,
    raw_device: ash::Device,
    physical_device: vk::PhysicalDevice,
    surface_fn: khr::surface::Instance,
    swapchain_fn: khr::swapchain::Device,
    present_wait_fn: Option<khr::present_wait::Device>,
    queue: vk::Queue,
    cmd_pool: vk::CommandPool,
    ring: Vec<CmdSlot>,
    ring_cursor: usize,
    swapchain: Option<OwnedSwapchain>,
    surface: Option<vk::SurfaceKHR>,
    sync: Arc<VkPresentSync>,
    has_nv_latency: bool,
    has_present_id: bool,
    waiter: HighResWaiter,
    vrr: VrrDetector,
    vblank_period: Option<Duration>,
    vblank_checked_at: Instant,
    last_present: Option<Instant>,
    last_present_id: u64,
}

// SAFETY: `VkPresentEngine` is guarded by a `Mutex` so only one thread uses its
// Vulkan queue, command pool, and swapchain at a time.
unsafe impl Send for VkPresentEngine {}

impl VkPresentEngine {
    pub(crate) fn try_new(device: &wgpu::Device) -> Option<(Arc<Mutex<Self>>, Arc<VkPresentSync>)> {
        if !crate::latency::has_present_queue() {
            return None;
        }
        let hal = unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }?;
        let raw_device = hal.raw_device().clone();
        let instance = hal.shared_instance().raw_instance();
        let entry = hal.shared_instance().entry();
        let physical_device = hal.raw_physical_device();
        let enabled_exts = hal.enabled_device_extensions();
        let has_nv_latency = enabled_exts.contains(&ash::nv::low_latency2::NAME);
        let has_present_id = crate::latency::has_present_id();
        let has_present_wait = crate::latency::has_present_wait();

        let queue = unsafe { raw_device.get_device_queue(0, 1) };
        if has_nv_latency {
            crate::latency::notify_out_of_band_present_queue(queue);
        }

        let pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(0)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let cmd_pool = unsafe { raw_device.create_command_pool(&pool_info, None) }.ok()?;

        let alloc_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(cmd_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(CMD_RING as u32);
        let cmds = match unsafe { raw_device.allocate_command_buffers(&alloc_info) } {
            Ok(cmds) => cmds,
            Err(_) => {
                unsafe { raw_device.destroy_command_pool(cmd_pool, None) };
                return None;
            }
        };

        let mut ring = Vec::with_capacity(CMD_RING);
        for cmd in cmds {
            let sem_info = vk::SemaphoreCreateInfo::default();
            let fence_info = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
            let acquire_sem = unsafe { raw_device.create_semaphore(&sem_info, None) }.ok();
            let present_sem = unsafe { raw_device.create_semaphore(&sem_info, None) }.ok();
            let fence = unsafe { raw_device.create_fence(&fence_info, None) }.ok();
            match (acquire_sem, present_sem, fence) {
                (Some(acquire_sem), Some(present_sem), Some(fence)) => {
                    ring.push(CmdSlot {
                        cmd,
                        acquire_sem,
                        present_sem,
                        fence,
                    });
                }
                (a, p, f) => {
                    unsafe {
                        if let Some(s) = a {
                            raw_device.destroy_semaphore(s, None);
                        }
                        if let Some(s) = p {
                            raw_device.destroy_semaphore(s, None);
                        }
                        if let Some(f) = f {
                            raw_device.destroy_fence(f, None);
                        }
                        for slot in ring.drain(..) {
                            raw_device.destroy_semaphore(slot.acquire_sem, None);
                            raw_device.destroy_semaphore(slot.present_sem, None);
                            raw_device.destroy_fence(slot.fence, None);
                        }
                        raw_device.destroy_command_pool(cmd_pool, None);
                    }
                    return None;
                }
            }
        }

        let Some(sync) = VkPresentSync::new(device, raw_device.clone()) else {
            unsafe {
                for slot in ring.drain(..) {
                    raw_device.destroy_semaphore(slot.acquire_sem, None);
                    raw_device.destroy_semaphore(slot.present_sem, None);
                    raw_device.destroy_fence(slot.fence, None);
                }
                raw_device.destroy_command_pool(cmd_pool, None);
            }
            return None;
        };

        let surface_fn = khr::surface::Instance::new(entry, instance);
        let swapchain_fn = khr::swapchain::Device::new(instance, &raw_device);
        let present_wait_fn =
            has_present_wait.then(|| khr::present_wait::Device::new(instance, &raw_device));

        info!(
            "fsr_fg: Q_pres dedicated Vulkan present engine initialized (nv_latency={has_nv_latency}, present_id={has_present_id}, present_wait={has_present_wait})"
        );

        let engine = Self {
            _device: device.clone(),
            raw_device,
            physical_device,
            surface_fn,
            swapchain_fn,
            present_wait_fn,
            queue,
            cmd_pool,
            ring,
            ring_cursor: 0,
            swapchain: None,
            surface: None,
            sync: Arc::clone(&sync),
            has_nv_latency,
            has_present_id,
            waiter: HighResWaiter::new(),
            vrr: VrrDetector::new(),
            vblank_period: dwm_vblank_period(),
            vblank_checked_at: Instant::now(),
            last_present: None,
            last_present_id: 0,
        };
        Some((Arc::new(Mutex::new(engine)), sync))
    }

    pub(crate) fn wait_idle(&mut self) {
        let _ = unsafe { self.raw_device.queue_wait_idle(self.queue) };
    }

    pub(crate) fn destroy_swapchain(&mut self) {
        self.wait_idle();
        crate::latency::set_override_swapchain(None);
        if let Some(sc) = self.swapchain.take() {
            unsafe {
                self.swapchain_fn.destroy_swapchain(sc.raw, None);
            }
        }
        self.surface = None;
        self.last_present = None;
        self.last_present_id = 0;
        self.vrr.reset();
    }

    pub(crate) fn configure(
        &mut self,
        surface: &wgpu::Surface<'static>,
        config: &wgpu::SurfaceConfiguration,
    ) -> Result<(), String> {
        let raw_surface = unsafe { surface.as_hal::<wgpu::hal::api::Vulkan>() }
            .and_then(|hal| hal.raw_native_surface())
            .ok_or_else(|| "surface is not a native Vulkan surface".to_string())?;

        self.wait_idle();
        let old_sc = self.swapchain.take();
        let old_handle = old_sc.as_ref().map_or(vk::SwapchainKHR::null(), |s| s.raw);

        let caps = unsafe {
            self.surface_fn
                .get_physical_device_surface_capabilities(self.physical_device, raw_surface)
        }
        .map_err(|e| format!("surface caps failed: {e:?}"))?;

        let modes = unsafe {
            self.surface_fn
                .get_physical_device_surface_present_modes(self.physical_device, raw_surface)
        }
        .map_err(|e| format!("surface present modes failed: {e:?}"))?;

        let formats = unsafe {
            self.surface_fn
                .get_physical_device_surface_formats(self.physical_device, raw_surface)
        }
        .map_err(|e| format!("surface formats failed: {e:?}"))?;

        let wanted_format = map_wgpu_format(config.format);
        let chosen_fmt = formats
            .iter()
            .copied()
            .find(|sf| sf.format == wanted_format)
            .or_else(|| {
                formats
                    .iter()
                    .copied()
                    .find(|sf| sf.format == vk::Format::B8G8R8A8_SRGB)
            })
            .or_else(|| formats.first().copied())
            .ok_or_else(|| "no supported Vulkan surface format".to_string())?;

        // Under Frame Generation, VSync uses strict FIFO (never FIFO_RELAXED)
        // so late presents never tear off-grid or fool VRR detection on
        // fixed-refresh displays.
        let wanted_mode = match config.present_mode {
            wgpu::PresentMode::Immediate => vk::PresentModeKHR::IMMEDIATE,
            _ => vk::PresentModeKHR::FIFO,
        };
        let chosen_mode = if modes.contains(&wanted_mode) {
            wanted_mode
        } else {
            vk::PresentModeKHR::FIFO
        };
        let vsync = chosen_mode == vk::PresentModeKHR::FIFO;

        let min_images = if vsync {
            caps.min_image_count.saturating_add(1).max(4)
        } else {
            caps.min_image_count.max(3)
        };
        let image_count = if caps.max_image_count > 0 {
            min_images.min(caps.max_image_count)
        } else {
            min_images
        };

        let extent = if caps.current_extent.width != u32::MAX && caps.current_extent.width > 0 {
            caps.current_extent
        } else {
            vk::Extent2D {
                width: config
                    .width
                    .clamp(caps.min_image_extent.width, caps.max_image_extent.width),
                height: config
                    .height
                    .clamp(caps.min_image_extent.height, caps.max_image_extent.height),
            }
        };

        let mut usage = vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::COLOR_ATTACHMENT;
        usage &= caps.supported_usage_flags;
        if !usage.contains(vk::ImageUsageFlags::TRANSFER_DST) {
            return Err("Vulkan surface does not support TRANSFER_DST for Q_pres".into());
        }

        let composite_alpha = if caps
            .supported_composite_alpha
            .contains(vk::CompositeAlphaFlagsKHR::OPAQUE)
        {
            vk::CompositeAlphaFlagsKHR::OPAQUE
        } else {
            vk::CompositeAlphaFlagsKHR::INHERIT
        };

        let mut create_info = vk::SwapchainCreateInfoKHR::default()
            .surface(raw_surface)
            .min_image_count(image_count)
            .image_format(chosen_fmt.format)
            .image_color_space(chosen_fmt.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(usage)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(vk::SurfaceTransformFlagsKHR::IDENTITY)
            .composite_alpha(composite_alpha)
            .present_mode(chosen_mode)
            .clipped(true)
            .old_swapchain(old_handle);

        let mut latency_info =
            vk::SwapchainLatencyCreateInfoNV::default().latency_mode_enable(true);
        if self.has_nv_latency {
            create_info = create_info.push_next(&mut latency_info);
        }

        let raw = unsafe { self.swapchain_fn.create_swapchain(&create_info, None) }
            .map_err(|e| format!("vkCreateSwapchainKHR failed: {e:?}"))?;

        if let Some(old) = old_sc {
            unsafe {
                self.swapchain_fn.destroy_swapchain(old.raw, None);
            }
        }

        let images = unsafe { self.swapchain_fn.get_swapchain_images(raw) }
            .map_err(|e| format!("vkGetSwapchainImagesKHR failed: {e:?}"))?;

        info!(
            "fsr_fg: Q_pres created raw swapchain {}x{}, {:?}, mode={:?}, images={}",
            extent.width,
            extent.height,
            chosen_fmt.format,
            chosen_mode,
            images.len()
        );

        crate::latency::set_override_swapchain(Some(raw));
        self.surface = Some(raw_surface);
        self.swapchain = Some(OwnedSwapchain {
            raw,
            images,
            extent,
            vsync,
        });
        self.vblank_period = dwm_vblank_period();
        self.vblank_checked_at = Instant::now();
        self.last_present = None;
        self.last_present_id = 0;
        self.vrr.reset();
        Ok(())
    }

    /// Presents one texture (already pinned in `VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL`
    /// by `wgpu-core`) on `Q_pres`, waiting in hardware on `(ready_sem, ready_val)`
    /// and signaling `(done_timeline, done_val)` on completion.
    ///
    /// Returns `(needs_reconfigure, done_signaled)`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn present_frame(
        &mut self,
        src_tex: &wgpu::Texture,
        src_size: UVec2,
        ready_sem: Option<(vk::Semaphore, u64)>,
        done_val: u64,
        latency_frame: u64,
        interpolated: bool,
        pace_interval: Duration,
        mean_real_period: Duration,
        reset: bool,
        stop: &AtomicBool,
        status: &FrameGenStatus,
    ) -> (bool, bool) {
        let Some(sc) = self.swapchain.as_ref() else {
            return (true, false);
        };
        let Some(src_image) = unsafe { src_tex.as_hal::<wgpu::hal::api::Vulkan>() }
            .map(|t| unsafe { t.raw_handle() })
        else {
            return (true, false);
        };
        let sc_raw = sc.raw;
        let sc_extent = sc.extent;
        let sc_vsync = sc.vsync;

        if reset {
            self.last_present = None;
            self.vrr.reset();
        }
        if self.vblank_checked_at.elapsed() >= Duration::from_secs(2) {
            self.vblank_period = dwm_vblank_period();
            self.vblank_checked_at = Instant::now();
        }

        let slot_idx = self.ring_cursor;
        self.ring_cursor = (self.ring_cursor + 1) % self.ring.len();
        let (cmd, acquire_sem, present_sem, fence) = {
            let s = &self.ring[slot_idx];
            (s.cmd, s.acquire_sem, s.present_sem, s.fence)
        };

        // Wait for this command slot's previous Q_pres submission (not Q_gfx!).
        let _ = unsafe {
            self.raw_device.wait_for_fences(
                &[fence],
                true,
                Duration::from_secs(2).as_nanos() as u64,
            )
        };
        let _ = unsafe { self.raw_device.reset_fences(&[fence]) };

        // Semaphore-only acquire (no synchronous Windows acquire fence stall!).
        let acquire_timeout_ns = Duration::from_millis(500).as_nanos() as u64;
        let image_index = match unsafe {
            self.swapchain_fn.acquire_next_image(
                sc_raw,
                acquire_timeout_ns,
                acquire_sem,
                vk::Fence::null(),
            )
        } {
            Ok((idx, _suboptimal)) => idx,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR | vk::Result::SUBOPTIMAL_KHR) => {
                let _ = unsafe { self.raw_device.queue_submit(self.queue, &[], fence) };
                return (true, false);
            }
            Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => {
                // Re-signal fence since we didn't submit, so slot stays reusable.
                let _ = unsafe { self.raw_device.queue_submit(self.queue, &[], fence) };
                return (false, false);
            }
            Err(err) => {
                warn!("fsr_fg: Q_pres acquire_next_image failed: {err:?}");
                let _ = unsafe { self.raw_device.queue_submit(self.queue, &[], fence) };
                return (true, false);
            }
        };

        let dst_image = sc.images[image_index as usize];
        let copy_w = src_size.x.min(sc_extent.width).max(1);
        let copy_h = src_size.y.min(sc_extent.height).max(1);

        // Record Q_pres copy command buffer:
        // - `src_image` is ALREADY in TRANSFER_SRC_OPTIMAL (pinned by Q_gfx's 1x1 read)
        //   and we leave it untouched in TRANSFER_SRC_OPTIMAL.
        // - `dst_image` transitions UNDEFINED -> TRANSFER_DST_OPTIMAL -> PRESENT_SRC_KHR.
        let begin_info = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        if unsafe { self.raw_device.begin_command_buffer(cmd, &begin_info) }.is_err() {
            let _ = unsafe { self.raw_device.queue_submit(self.queue, &[], fence) };
            return (true, false);
        }
        let subresource = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let to_dst = vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(dst_image)
            .subresource_range(subresource)
            .src_access_mask(vk::AccessFlags::empty())
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
        unsafe {
            self.raw_device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_dst],
            );
        }

        let region = vk::ImageCopy {
            src_subresource: vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            },
            src_offset: vk::Offset3D { x: 0, y: 0, z: 0 },
            dst_subresource: vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            },
            dst_offset: vk::Offset3D { x: 0, y: 0, z: 0 },
            extent: vk::Extent3D {
                width: copy_w,
                height: copy_h,
                depth: 1,
            },
        };
        unsafe {
            self.raw_device.cmd_copy_image(
                cmd,
                src_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                dst_image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
        }

        let to_present = vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(dst_image)
            .subresource_range(subresource)
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::empty());
        unsafe {
            self.raw_device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_present],
            );
        }
        if unsafe { self.raw_device.end_command_buffer(cmd) }.is_err() {
            let _ = unsafe { self.raw_device.queue_submit(self.queue, &[], fence) };
            return (true, false);
        }

        // Build Q_pres submit: wait on acquire_sem (+ ready_timeline if provided),
        // signal present_sem (+ done_timeline if done_val > 0).
        let present_id = crate::latency::present_id_for(latency_frame, interpolated);
        let mut wait_sems = [vk::Semaphore::null(); 2];
        let mut wait_stages = [vk::PipelineStageFlags::TRANSFER; 2];
        let mut wait_vals = [0u64; 2];
        wait_sems[0] = acquire_sem;
        let wait_count = if let Some((r_sem, r_val)) = ready_sem {
            wait_sems[1] = r_sem;
            wait_stages[1] = vk::PipelineStageFlags::TRANSFER;
            wait_vals[1] = r_val;
            2
        } else {
            1
        };

        let mut sig_sems = [vk::Semaphore::null(); 2];
        let mut sig_vals = [0u64; 2];
        sig_sems[0] = present_sem;
        let sig_count = if done_val > 0 {
            sig_sems[1] = self.sync.done_timeline;
            sig_vals[1] = done_val;
            2
        } else {
            1
        };

        let mut timeline_info = vk::TimelineSemaphoreSubmitInfo::default()
            .wait_semaphore_values(&wait_vals[..wait_count])
            .signal_semaphore_values(&sig_vals[..sig_count]);
        let cmds = [cmd];
        let submit_info = vk::SubmitInfo::default()
            .wait_semaphores(&wait_sems[..wait_count])
            .wait_dst_stage_mask(&wait_stages[..wait_count])
            .command_buffers(&cmds)
            .signal_semaphores(&sig_sems[..sig_count])
            .push_next(&mut timeline_info);

        // Do not chain `VkLatencySubmissionPresentIdNV` on `Q_pres`: `Q_pres`
        // is registered via `vkQueueNotifyOutOfBandNV(PRESENT)`, and render
        // GPU timing is already bound to `present_id` on `Q_gfx`.
        if let Some(err) = unsafe {
            self.raw_device
                .queue_submit(self.queue, &[submit_info], fence)
        }
        .err()
        {
            warn!("fsr_fg: Q_pres queue_submit failed: {err:?}");
            return (true, false);
        }

        // Precision pacing BEFORE vkQueuePresentKHR so the GPU copy overlaps the wait:
        // - On fixed-refresh VSync (`sc_vsync && vrr != Some(true)`):
        //   - At ceiling (`mean_real_period <= 2 * vblank * 1.04`), let hardware
        //     VBlank pace the 1+1 cadence directly (zero software double-wait).
        //   - Never sleep before `interp` under fixed-refresh VSync so a transient
        //     dip into 3 VBlanks cannot self-lock the pacer at R/3 once GPU time
        //     recovers below `2 * vblank`.
        // - Under VRR or VSync off, pace every frame smoothly to `last_present + pace_interval`
        //   using Windows high-resolution waitable timer + 600 us spin.
        let fixed_vsync = sc_vsync && self.vrr.is_vrr() != Some(true);
        let at_fixed_ceiling = fixed_vsync
            && self.vblank_period.is_some_and(|vb| {
                !mean_real_period.is_zero()
                    && mean_real_period.as_secs_f64() <= vb.as_secs_f64() * 2.04
            });
        let skip_wait = at_fixed_ceiling || (fixed_vsync && interpolated);
        if !skip_wait
            && let Some(prev) = self.last_present
            && !pace_interval.is_zero()
        {
            self.waiter.wait_until(prev + pace_interval, stop);
        }

        let now = Instant::now();
        if let Some(prev) = self.last_present {
            status.record_present_interval_ms(now.duration_since(prev).as_secs_f64() * 1000.0);
        }
        self.last_present = Some(now);

        let swapchains = [sc_raw];
        let image_indices = [image_index];
        let present_waits = [present_sem];
        let mut present_info = vk::PresentInfoKHR::default()
            .wait_semaphores(&present_waits)
            .swapchains(&swapchains)
            .image_indices(&image_indices);

        let present_ids = [present_id];
        let mut present_id_info;
        if self.has_present_id && present_id > 0 {
            present_id_info = vk::PresentIdKHR::default().present_ids(&present_ids);
            present_info = present_info.push_next(&mut present_id_info);
        }

        crate::latency::presenter_present_start(latency_frame, interpolated);
        let res = unsafe { self.swapchain_fn.queue_present(self.queue, &present_info) };
        crate::latency::presenter_present_end(latency_frame, interpolated);

        // Classify VRR vs fixed-refresh once after swapchain creation using
        // `VK_KHR_present_wait`, then stop waiting so steady-state incurs zero wait.
        if sc_vsync
            && self.vrr.is_vrr().is_none()
            && let Some(pw) = self.present_wait_fn.as_ref()
            && self.last_present_id > 0
        {
            let prev_id = self.last_present_id;
            let wait_ms = self
                .vblank_period
                .map_or(20, |vb| (vb.as_millis() as u64 + 6).clamp(8, 30));
            if unsafe {
                pw.wait_for_present(
                    sc_raw,
                    prev_id,
                    Duration::from_millis(wait_ms).as_nanos() as u64,
                )
            }
            .is_ok()
            {
                self.vrr.observe(Instant::now(), self.vblank_period);
            }
        }
        if self.has_present_id && present_id > 0 {
            self.last_present_id = present_id;
        }

        status.set_vrr_active(self.vrr.is_vrr());

        let needs_reconfig = match res {
            Ok(false) => false,
            Ok(true) => false, // Suboptimal is tolerated until next resize
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR | vk::Result::SUBOPTIMAL_KHR) => true,
            Err(err) => {
                warn!("fsr_fg: Q_pres queue_present failed: {err:?}");
                true
            }
        };
        (needs_reconfig, done_val > 0)
    }
}

impl Drop for VkPresentEngine {
    fn drop(&mut self) {
        self.destroy_swapchain();
        unsafe {
            for slot in self.ring.drain(..) {
                self.raw_device.destroy_semaphore(slot.acquire_sem, None);
                self.raw_device.destroy_semaphore(slot.present_sem, None);
                self.raw_device.destroy_fence(slot.fence, None);
            }
            self.raw_device.destroy_command_pool(self.cmd_pool, None);
        }
    }
}

fn map_wgpu_format(format: wgpu::TextureFormat) -> vk::Format {
    match format {
        wgpu::TextureFormat::Bgra8UnormSrgb => vk::Format::B8G8R8A8_SRGB,
        wgpu::TextureFormat::Bgra8Unorm => vk::Format::B8G8R8A8_UNORM,
        wgpu::TextureFormat::Rgba8UnormSrgb => vk::Format::R8G8B8A8_SRGB,
        wgpu::TextureFormat::Rgba8Unorm => vk::Format::R8G8B8A8_UNORM,
        wgpu::TextureFormat::Rgb10a2Unorm => vk::Format::A2B10G10R10_UNORM_PACK32,
        wgpu::TextureFormat::Rgba16Float => vk::Format::R16G16B16A16_SFLOAT,
        _ => vk::Format::B8G8R8A8_SRGB,
    }
}
