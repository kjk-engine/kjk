//! The Vulkan side of low latency mode: AMD's `VK_AMD_anti_lag` and NVIDIA's
//! `VK_NV_low_latency2` (`docs/LOW-LATENCY.md`).
//!
//! Both extensions are turned on when the render device is made, whenever the
//! driver offers them, so the setting can change without a restart. Neither
//! does anything until the setting asks for it.
//!
//! NVIDIA's calls take the window's swapchain. The window's surface marks
//! every swapchain it makes for low latency mode (`Surface::set_latency_mode`
//! in kjk's wgpu-hal copy), and the swapchain's handle is read again after
//! every configure, since a resize makes a new one. Every call of either
//! extension is made under a lock, because they come from the main thread,
//! the render thread and the frame generation presenter.

use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use ash::vk;
use bevy::prelude::*;
use bevy_render::renderer::raw_vulkan_init::RawVulkanInitSettings;
use wgpu::hal::api::Vulkan;

use super::{DriverSupport, LONGEST_WAIT, Method};

const AMD_ANTI_LAG: &CStr = c"VK_AMD_anti_lag";

// ash 0.38 (Vulkan headers 1.3.281) has no `VK_AMD_anti_lag`. These values
// come from `vulkan_core.h`.
const ANTI_LAG_FEATURES: vk::StructureType = vk::StructureType::from_raw(1_000_476_000);
const ANTI_LAG_DATA: vk::StructureType = vk::StructureType::from_raw(1_000_476_001);
const ANTI_LAG_PRESENTATION_INFO: vk::StructureType = vk::StructureType::from_raw(1_000_476_002);
const ANTI_LAG_MODE_ON: i32 = 1;
const ANTI_LAG_MODE_OFF: i32 = 2;
const ANTI_LAG_STAGE_INPUT: i32 = 0;
const ANTI_LAG_STAGE_PRESENT: i32 = 1;

/// `VkPhysicalDeviceAntiLagFeaturesAMD`.
#[repr(C)]
struct AntiLagFeatures {
    s_type: vk::StructureType,
    p_next: *mut c_void,
    anti_lag: vk::Bool32,
}

/// `VkAntiLagPresentationInfoAMD`.
#[repr(C)]
struct AntiLagPresentationInfo {
    s_type: vk::StructureType,
    p_next: *mut c_void,
    stage: i32,
    frame_index: u64,
}

/// `VkAntiLagDataAMD`.
#[repr(C)]
struct AntiLagData {
    s_type: vk::StructureType,
    p_next: *const c_void,
    mode: i32,
    max_fps: u32,
    presentation_info: *const AntiLagPresentationInfo,
}

/// `vkAntiLagUpdateAMD`.
type AntiLagUpdate = unsafe extern "system" fn(vk::Device, *const AntiLagData);

/// The extensions NVIDIA's mode needs. `VK_KHR_present_id` is a dependency of
/// `VK_NV_low_latency2`.
const NVIDIA_EXTENSIONS: [&CStr; 2] = [ash::nv::low_latency2::NAME, ash::khr::present_id::NAME];

/// Whether the Vulkan device was created with a second queue in Family 0
/// (index 1) for frame generation's independent present queue (`Q_pres`).
static HAS_PRESENT_QUEUE: AtomicBool = AtomicBool::new(false);
/// Whether `VK_KHR_present_id` was enabled with its `presentId` feature.
static HAS_PRESENT_ID: AtomicBool = AtomicBool::new(false);
/// Whether `VK_KHR_present_wait` was enabled with its `presentWait` feature.
static HAS_PRESENT_WAIT: AtomicBool = AtomicBool::new(false);

#[cfg(feature = "fsr")]
pub(crate) fn has_present_queue() -> bool {
    HAS_PRESENT_QUEUE.load(Ordering::Acquire)
}

pub(crate) fn has_present_id() -> bool {
    HAS_PRESENT_ID.load(Ordering::Acquire)
}

#[cfg(feature = "fsr")]
pub(crate) fn has_present_wait() -> bool {
    HAS_PRESENT_WAIT.load(Ordering::Acquire)
}

fn multi_queue_disabled_by_env() -> bool {
    matches!(
        std::env::var("KJK_FG_MULTI_QUEUE")
            .ok()
            .map(|v| v.trim().to_ascii_lowercase())
            .as_deref(),
        Some("0" | "false" | "off")
    )
}

/// Turns on low-latency extensions, `VK_KHR_present_id`/`present_wait`, and a
/// second queue in Family 0 (for `Q_pres`) when the adapter supports them.
pub(super) fn configure_device(app: &mut App) {
    let mut raw_vulkan = app
        .world_mut()
        .get_resource_or_init::<RawVulkanInitSettings>();
    // SAFETY: adds only extensions, features, and queue counts that the adapter
    // supports, and turns nothing off.
    unsafe {
        raw_vulkan.add_create_device_callback(|args, adapter, _| {
            let caps = adapter.physical_device_capabilities();
            let instance = adapter.shared_instance().raw_instance();
            let phd = adapter.raw_physical_device();

            // Reserve a second queue in Family 0 (index 1) for FG's dedicated
            // present queue `Q_pres` so swapchain copies & presents never wait
            // behind the next real frame's render graph on Queue 0. Mutate the
            // existing Family 0 create-info in-place (never push a duplicate
            // entry for the same queue family).
            if !multi_queue_disabled_by_env() {
                let families = instance.get_physical_device_queue_family_properties(phd);
                if let Some(qci) = args
                    .queue_create_infos
                    .iter_mut()
                    .find(|q| q.queue_family_index == 0)
                    && families.first().is_some_and(|props| props.queue_count >= 2)
                {
                    let priorities: &'static [f32] = Box::leak(Box::new([1.0f32, 1.0f32]));
                    *qci = qci.queue_priorities(priorities);
                    HAS_PRESENT_QUEUE.store(true, Ordering::Release);
                    info!(
                        target: "latency",
                        "reserved Vulkan Family 0 queue index 1 for frame-generation Q_pres"
                    );
                }
            }

            // Enable `VK_KHR_present_id` + its `presentId` feature (required
            // by Vulkan spec for any non-zero `VkPresentIdKHR` value).
            if caps.supports_extension(ash::khr::present_id::NAME)
                && present_id_feature(instance, phd)
            {
                if !args.extensions.contains(&ash::khr::present_id::NAME) {
                    args.extensions.push(ash::khr::present_id::NAME);
                }
                let features = Box::leak(Box::new(
                    vk::PhysicalDevicePresentIdFeaturesKHR::default().present_id(true),
                ));
                features.p_next = args.create_info.p_next.cast_mut();
                args.create_info.p_next =
                    std::ptr::from_mut(features).cast::<c_void>().cast_const();
                HAS_PRESENT_ID.store(true, Ordering::Release);
            }

            // Enable `VK_KHR_present_wait` + its `presentWait` feature when
            // offered, for hardware-synced VBlank/VRR pacing on `Q_pres`.
            if HAS_PRESENT_ID.load(Ordering::Acquire)
                && caps.supports_extension(ash::khr::present_wait::NAME)
                && present_wait_feature(instance, phd)
            {
                if !args.extensions.contains(&ash::khr::present_wait::NAME) {
                    args.extensions.push(ash::khr::present_wait::NAME);
                }
                let features = Box::leak(Box::new(
                    vk::PhysicalDevicePresentWaitFeaturesKHR::default().present_wait(true),
                ));
                features.p_next = args.create_info.p_next.cast_mut();
                args.create_info.p_next =
                    std::ptr::from_mut(features).cast::<c_void>().cast_const();
                HAS_PRESENT_WAIT.store(true, Ordering::Release);
                info!(target: "latency", "enabling VK_KHR_present_wait");
            }

            if NVIDIA_EXTENSIONS
                .iter()
                .all(|name| caps.supports_extension(name))
            {
                for name in NVIDIA_EXTENSIONS {
                    if !args.extensions.contains(&name) {
                        args.extensions.push(name);
                    }
                }
                info!(target: "latency", "enabling VK_NV_low_latency2");
            }
            if caps.supports_extension(AMD_ANTI_LAG) && anti_lag_feature(adapter) {
                if !args.extensions.contains(&AMD_ANTI_LAG) {
                    args.extensions.push(AMD_ANTI_LAG);
                }
                // The device create info only borrows its chain for the call
                // that makes the device, so the feature is leaked once.
                let features = Box::leak(Box::new(AntiLagFeatures {
                    s_type: ANTI_LAG_FEATURES,
                    p_next: args.create_info.p_next.cast_mut(),
                    anti_lag: vk::TRUE,
                }));
                args.create_info.p_next =
                    std::ptr::from_mut(features).cast::<c_void>().cast_const();
                info!(target: "latency", "enabling VK_AMD_anti_lag");
            }
        });
    }
}

fn present_id_feature(instance: &ash::Instance, phd: vk::PhysicalDevice) -> bool {
    let mut features = vk::PhysicalDevicePresentIdFeaturesKHR::default();
    let mut features2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut features);
    unsafe {
        instance.get_physical_device_features2(phd, &mut features2);
    }
    features.present_id == vk::TRUE
}

fn present_wait_feature(instance: &ash::Instance, phd: vk::PhysicalDevice) -> bool {
    let mut features = vk::PhysicalDevicePresentWaitFeaturesKHR::default();
    let mut features2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut features);
    unsafe {
        instance.get_physical_device_features2(phd, &mut features2);
    }
    features.present_wait == vk::TRUE
}

/// Whether the adapter's `antiLag` feature is there.
fn anti_lag_feature(adapter: &wgpu::hal::vulkan::Adapter) -> bool {
    let mut features = AntiLagFeatures {
        s_type: ANTI_LAG_FEATURES,
        p_next: std::ptr::null_mut(),
        anti_lag: vk::FALSE,
    };
    let mut features2 = vk::PhysicalDeviceFeatures2 {
        p_next: std::ptr::from_mut(&mut features).cast::<c_void>(),
        ..Default::default()
    };
    let instance = adapter.shared_instance().raw_instance();
    // SAFETY: a driver that offers `VK_AMD_anti_lag` offers Vulkan 1.1, and
    // the chain holds one structure that lives for the call.
    unsafe {
        instance.get_physical_device_features2(adapter.raw_physical_device(), &mut features2);
    }
    features.anti_lag == vk::TRUE
}

struct Vendor {
    device: ash::Device,
    amd: Option<Amd>,
    nvidia: Option<Nvidia>,
}

struct Amd {
    update: AntiLagUpdate,
    state: Mutex<AmdState>,
}

#[derive(Default)]
struct AmdState {
    on: bool,
    max_fps: u32,
}

struct Nvidia {
    calls: ash::nv::low_latency2::Device,
    /// The timeline semaphore `vkLatencySleepNV` signals.
    semaphore: vk::Semaphore,
    state: Mutex<NvidiaState>,
    /// A call failed, so kjk's own limiter takes over for the rest of the run.
    failed: AtomicBool,
}

#[derive(Default)]
struct NvidiaState {
    swapchain: Option<vk::SwapchainKHR>,
    /// Owned swapchain override when FG's `Q_pres` owns the surface swapchain.
    override_swapchain: Option<vk::SwapchainKHR>,
    /// The semaphore's newest value.
    value: u64,
    /// The sleep mode last set on the swapchain.
    applied: Option<SleepMode>,
}

impl NvidiaState {
    fn active_swapchain(&self) -> Option<vk::SwapchainKHR> {
        self.override_swapchain.or(self.swapchain)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SleepMode {
    on: bool,
    boost: bool,
    interval_us: u32,
}

const SLEEP_OFF: SleepMode = SleepMode {
    on: false,
    boost: false,
    interval_us: 0,
};

impl SleepMode {
    /// The mode as `vkSetLatencySleepModeNV` takes it. kjk passes one even
    /// to turn the mode off. The spec lets a null pointer turn it off, but
    /// NVIDIA's driver 621.40 crashes on a null pointer.
    fn info(self) -> vk::LatencySleepModeInfoNV<'static> {
        vk::LatencySleepModeInfoNV::default()
            .low_latency_mode(self.on)
            .low_latency_boost(self.boost)
            .minimum_interval_us(self.interval_us)
    }
}

static VENDOR: OnceLock<Vendor> = OnceLock::new();

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn nvidia() -> Option<&'static Nvidia> {
    VENDOR
        .get()?
        .nvidia
        .as_ref()
        .filter(|nvidia| !nvidia.failed.load(Ordering::Acquire))
}

/// Loads the calls of the extensions the render device was made with.
pub(super) fn start(device: &wgpu::Device) {
    // SAFETY: the raw device is used only while `latency::Shared` keeps a
    // clone of `device`, which it does for the rest of the run.
    let Some(hal) = (unsafe { device.as_hal::<Vulkan>() }) else {
        return;
    };
    let enabled = hal.enabled_device_extensions();
    let raw = hal.raw_device().clone();
    let instance = hal.shared_instance().raw_instance();
    let amd = enabled
        .contains(&AMD_ANTI_LAG)
        .then(|| {
            // SAFETY: the device was made with `VK_AMD_anti_lag`.
            unsafe { instance.get_device_proc_addr(raw.handle(), c"vkAntiLagUpdateAMD".as_ptr()) }
        })
        .flatten()
        .map(|update| Amd {
            // SAFETY: `vkAntiLagUpdateAMD` has this signature.
            update: unsafe {
                std::mem::transmute::<unsafe extern "system" fn(), AntiLagUpdate>(update)
            },
            state: Mutex::default(),
        });
    let nvidia = enabled
        .contains(&ash::nv::low_latency2::NAME)
        .then(|| nvidia_calls(instance, &raw))
        .flatten();
    info!(
        target: "latency",
        amd_anti_lag = amd.is_some(),
        nvidia_low_latency = nvidia.is_some(),
        "low latency mode's driver support"
    );
    let _ = VENDOR.set(Vendor {
        device: raw,
        amd,
        nvidia,
    });
}

fn nvidia_calls(instance: &ash::Instance, device: &ash::Device) -> Option<Nvidia> {
    let mut kind = vk::SemaphoreTypeCreateInfo::default()
        .semaphore_type(vk::SemaphoreType::TIMELINE)
        .initial_value(0);
    let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
    // SAFETY: wgpu turns on timeline semaphores where the driver has them,
    // and `VK_NV_low_latency2` needs them.
    let semaphore = unsafe { device.create_semaphore(&info, None) }
        .inspect_err(|error| {
            warn!(target: "latency", ?error, "no timeline semaphore for NVIDIA's low latency mode");
        })
        .ok()?;
    Some(Nvidia {
        calls: ash::nv::low_latency2::Device::new(instance, device),
        semaphore,
        state: Mutex::default(),
        failed: AtomicBool::new(false),
    })
}

/// What the driver offers this run.
pub(super) fn support() -> DriverSupport {
    let Some(vendor) = VENDOR.get() else {
        return DriverSupport::default();
    };
    DriverSupport {
        amd: vendor.amd.is_some(),
        nvidia: nvidia().is_some_and(|nvidia| locked(&nvidia.state).active_swapchain().is_some()),
    }
}

/// AMD Anti-Lag's call before the frame `frame` reads input. The driver may
/// wait inside it. `limit` is the frame rate limit for the driver, or 0.
pub(super) fn amd_input(frame: u64, limit: u32) {
    amd_update(
        ANTI_LAG_MODE_ON,
        Some(limit),
        Some((ANTI_LAG_STAGE_INPUT, frame)),
    );
}

/// AMD Anti-Lag's call before frame `frame` is presented.
pub(super) fn amd_present(frame: u64) {
    amd_update(
        ANTI_LAG_MODE_ON,
        None,
        Some((ANTI_LAG_STAGE_PRESENT, frame)),
    );
}

/// Calls `vkAntiLagUpdateAMD`. `max_fps` of none keeps the last limit.
fn amd_update(mode: i32, max_fps: Option<u32>, stage: Option<(i32, u64)>) {
    let Some(vendor) = VENDOR.get() else {
        return;
    };
    let Some(amd) = &vendor.amd else {
        return;
    };
    let current_max_fps = {
        let mut state = locked(&amd.state);
        if let Some(max_fps) = max_fps {
            state.max_fps = max_fps;
        }
        state.on = mode == ANTI_LAG_MODE_ON;
        state.max_fps
    };
    let info = stage.map(|(stage, frame_index)| AntiLagPresentationInfo {
        s_type: ANTI_LAG_PRESENTATION_INFO,
        p_next: std::ptr::null_mut(),
        stage,
        frame_index,
    });
    let data = AntiLagData {
        s_type: ANTI_LAG_DATA,
        p_next: std::ptr::null(),
        mode,
        max_fps: current_max_fps,
        presentation_info: info.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
    };
    // SAFETY: the device was made with `VK_AMD_anti_lag` and its feature,
    // and `data` and `info` live for the call. Drop `amd.state` before calling
    // into the driver so `ANTI_LAG_STAGE_INPUT` sleeping inside the driver never
    // blocks `ANTI_LAG_STAGE_PRESENT` on `fg_presenter`.
    unsafe { (amd.update)(vendor.device.handle(), &data) };
}

/// Marks `present_id` for NVIDIA's driver.
pub(super) fn marker(present_id: u64, marker: vk::LatencyMarkerNV) {
    let Some(nvidia) = nvidia() else {
        return;
    };
    let state = locked(&nvidia.state);
    let Some(swapchain) = state.active_swapchain() else {
        return;
    };
    let info = vk::SetLatencyMarkerInfoNV::default()
        .present_id(present_id)
        .marker(marker);
    // SAFETY: the swapchain is the window's current one, read after its
    // last configure under this lock.
    unsafe { nvidia.calls.set_latency_marker(swapchain, &info) };
}

/// Registers an independent Vulkan present queue (`Q_pres`) with NVIDIA's
/// `VK_NV_low_latency2` driver so `OUT_OF_BAND_PRESENT_*` markers on that
/// queue are valid per specification.
#[cfg(feature = "fsr")]
pub(crate) fn notify_out_of_band_present_queue(queue: vk::Queue) {
    let Some(nvidia) = nvidia() else {
        return;
    };
    let info =
        vk::OutOfBandQueueTypeInfoNV::default().queue_type(vk::OutOfBandQueueTypeNV::PRESENT);
    // SAFETY: `queue` is a valid device queue created on this device.
    unsafe { nvidia.calls.queue_notify_out_of_band(queue, &info) };
    info!(target: "latency", "registered Q_pres with vkQueueNotifyOutOfBandNV(PRESENT)");
}

/// Sets or clears the swapchain handle owned by frame generation's `Q_pres`.
#[cfg(feature = "fsr")]
pub(crate) fn set_override_swapchain(swapchain: Option<vk::SwapchainKHR>) {
    let Some(vendor) = VENDOR.get() else {
        return;
    };
    let Some(nvidia) = &vendor.nvidia else {
        return;
    };
    let mut state = locked(&nvidia.state);
    state.override_swapchain = swapchain;
    state.applied = None;
}

/// Tags the next `vkQueueSubmit` on the calling thread with
/// `VkLatencySubmissionPresentIdNV` when NVIDIA low-latency mode is active.
pub(crate) fn set_next_submission_present_id(present_id: Option<u64>) {
    if nvidia().is_some() && has_present_id() {
        wgpu::hal::vulkan::set_next_submission_present_id(present_id);
    } else {
        wgpu::hal::vulkan::set_next_submission_present_id(None);
    }
}

/// Tags the next `vkQueuePresentKHR` on `surface` with `VkPresentIdKHR`.
#[cfg(feature = "fsr")]
pub(crate) fn set_next_surface_present_id(surface: &wgpu::Surface<'static>, present_id: u64) {
    if !has_present_id() || present_id == 0 {
        return;
    }
    if let Some(hal) = unsafe { surface.as_hal::<Vulkan>() } {
        hal.set_next_present_id(present_id);
    }
}

/// NVIDIA's latency sleep before the next frame starts. The driver signals
/// the semaphore when the game should go on, and the game waits for it.
/// `limit` is the frame rate limit for the driver, or 0. The next frame sets
/// its simulation start and input markers after the sleep (`frame_start`).
pub(super) fn nv_before_input(boost: bool, limit: u32) {
    let Some(nvidia) = nvidia() else {
        return;
    };
    let mode = SleepMode {
        on: true,
        boost,
        interval_us: 1_000_000u32.checked_div(limit).unwrap_or(0),
    };
    let value = {
        let mut state = locked(&nvidia.state);
        let Some(swapchain) = state.active_swapchain() else {
            return;
        };
        if state.applied != Some(mode) {
            // SAFETY: as in `marker`.
            if let Err(error) = unsafe {
                nvidia
                    .calls
                    .set_latency_sleep_mode(swapchain, Some(&mode.info()))
            } {
                give_up(nvidia, "vkSetLatencySleepModeNV", error);
                return;
            }
            state.applied = Some(mode);
        }
        state.value += 1;
        let sleep = vk::LatencySleepInfoNV::default()
            .signal_semaphore(nvidia.semaphore)
            .value(state.value);
        // SAFETY: as in `marker`.
        if let Err(error) = unsafe { nvidia.calls.latency_sleep(swapchain, &sleep) } {
            give_up(nvidia, "vkLatencySleepNV", error);
            return;
        }
        state.value
    };
    let semaphores = [nvidia.semaphore];
    let values = [value];
    let wait = vk::SemaphoreWaitInfo::default()
        .semaphores(&semaphores)
        .values(&values);
    if let Some(vendor) = VENDOR.get() {
        // SAFETY: the semaphore belongs to this device. A timeout only
        // means the game goes on without the driver's signal.
        let _ = unsafe {
            vendor
                .device
                .wait_semaphores(&wait, LONGEST_WAIT.as_nanos() as u64)
        };
    }
}

fn give_up(nvidia: &Nvidia, call: &str, error: vk::Result) {
    warn!(
        target: "latency",
        call,
        ?error,
        "NVIDIA's low latency mode failed, so kjk's own limiter takes over"
    );
    nvidia.failed.store(true, Ordering::Release);
}

/// Turns off a driver's mode that the game no longer uses: the player
/// switched the setting, or another method took over.
pub(super) fn turn_off_unused(method: Method) {
    let Some(vendor) = VENDOR.get() else {
        return;
    };
    if method != Method::NvLowLatency
        && let Some(nvidia) = &vendor.nvidia
    {
        let mut state = locked(&nvidia.state);
        if let Some(swapchain) = state.active_swapchain()
            && state.applied.is_some_and(|applied| applied.on)
        {
            // SAFETY: as in `marker`. This turns the mode and Boost off and
            // clears the frame rate limit.
            let _ = unsafe {
                nvidia
                    .calls
                    .set_latency_sleep_mode(swapchain, Some(&SLEEP_OFF.info()))
            };
            state.applied = Some(SLEEP_OFF);
        }
    }
    if method != Method::AmdAntiLag
        && let Some(amd) = &vendor.amd
        && locked(&amd.state).on
    {
        amd_update(ANTI_LAG_MODE_OFF, Some(0), None);
    }
}

/// The driver's own times of the newest whole frame report, in milliseconds:
/// from input to the end of the present, and to the end of the graphics
/// card's work.
pub(super) fn driver_times() -> Option<(f32, f32)> {
    let nvidia = nvidia()?;
    let state = locked(&nvidia.state);
    let swapchain = state.active_swapchain()?;
    let mut count = vk::GetLatencyMarkerInfoNV::default();
    // SAFETY: as in `marker`. A call with no reports asks for their count.
    unsafe { nvidia.calls.get_latency_timings(swapchain, &mut count) };
    if count.timing_count == 0 {
        return None;
    }
    let mut reports = vec![vk::LatencyTimingsFrameReportNV::default(); count.timing_count as usize];
    {
        let mut info = vk::GetLatencyMarkerInfoNV::default().timings(&mut reports);
        // SAFETY: as above, with room for every report.
        unsafe { nvidia.calls.get_latency_timings(swapchain, &mut info) };
    }
    let report = reports.iter().rev().find(|report| {
        report.input_sample_time_us != 0
            && report.present_end_time_us > report.input_sample_time_us
            && report.gpu_render_end_time_us > report.input_sample_time_us
    })?;
    let since_input = |end: u64| end.saturating_sub(report.input_sample_time_us) as f32 / 1000.0;
    Some((
        since_input(report.present_end_time_us),
        since_input(report.gpu_render_end_time_us),
    ))
}

/// Before the window's surface is configured: the old swapchain goes away,
/// and the new one is made for NVIDIA's mode.
pub(super) fn surface_configuring(surface: &Arc<wgpu::Surface<'static>>) {
    let Some(vendor) = VENDOR.get() else {
        return;
    };
    let Some(nvidia) = &vendor.nvidia else {
        return;
    };
    let mut state = locked(&nvidia.state);
    state.swapchain = None;
    state.applied = None;
    // SAFETY: the device was made with `VK_NV_low_latency2`.
    let marked = unsafe { surface.as_hal::<Vulkan>() }
        .is_some_and(|hal| unsafe { hal.set_latency_mode(true) });
    if !marked {
        info!(target: "latency", "the window's surface is not a Vulkan swapchain");
    }
}

/// After the window's surface is configured: its swapchain may be new.
pub(super) fn surface_configured(surface: &Arc<wgpu::Surface<'static>>) {
    let Some(vendor) = VENDOR.get() else {
        return;
    };
    let Some(nvidia) = &vendor.nvidia else {
        return;
    };
    // SAFETY: only reads the handle.
    let swapchain =
        unsafe { surface.as_hal::<Vulkan>() }.and_then(|hal| hal.raw_native_swapchain());
    let mut state = locked(&nvidia.state);
    state.swapchain = swapchain;
    state.applied = None;
}
