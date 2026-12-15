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
//!
//! A third extension, `VK_EXT_present_timing`, tells whether the window's
//! screen uses a variable refresh rate (`refresh_timing`). It is turned on
//! with its three dependencies whenever the driver offers all of them.

use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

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

const PRESENT_TIMING: &CStr = c"VK_EXT_present_timing";

/// The device extensions `VK_EXT_present_timing` needs, itself included. It
/// also needs the instance extension `VK_KHR_get_surface_capabilities2`.
const PRESENT_TIMING_EXTENSIONS: [&CStr; 3] = [
    PRESENT_TIMING,
    c"VK_KHR_present_id2",
    c"VK_KHR_calibrated_timestamps",
];

// ash 0.38 has no `VK_EXT_present_timing` either. These values come from
// `vulkan_core.h` (header version 371).
const PRESENT_TIMING_FEATURES: vk::StructureType = vk::StructureType::from_raw(1_000_208_000);
const SWAPCHAIN_TIMING_PROPERTIES: vk::StructureType = vk::StructureType::from_raw(1_000_208_001);

/// `VkPhysicalDevicePresentTimingFeaturesEXT`.
#[repr(C)]
struct PresentTimingFeatures {
    s_type: vk::StructureType,
    p_next: *mut c_void,
    present_timing: vk::Bool32,
    present_at_absolute_time: vk::Bool32,
    present_at_relative_time: vk::Bool32,
}

/// `VkSwapchainTimingPropertiesEXT`.
#[repr(C)]
struct SwapchainTimingProperties {
    s_type: vk::StructureType,
    p_next: *mut c_void,
    refresh_duration: u64,
    refresh_interval: u64,
}

/// `vkGetSwapchainTimingPropertiesEXT`.
type GetSwapchainTimingProperties = unsafe extern "system" fn(
    vk::Device,
    vk::SwapchainKHR,
    *mut SwapchainTimingProperties,
    *mut u64,
) -> vk::Result;

/// Turns on the extensions when the render device is made, if the driver
/// offers them.
pub(super) fn configure_device(app: &mut App) {
    let mut raw_vulkan = app
        .world_mut()
        .get_resource_or_init::<RawVulkanInitSettings>();
    // SAFETY: both callbacks add only extensions and features that the
    // instance or the adapter supports, and turn nothing off.
    unsafe {
        raw_vulkan.add_create_instance_callback(|args, _| add_surface_capabilities2(args));
        raw_vulkan.add_create_device_callback(|args, adapter, _| {
            let caps = adapter.physical_device_capabilities();
            if NVIDIA_EXTENSIONS
                .iter()
                .all(|name| caps.supports_extension(name))
            {
                add_extensions(args.extensions, &NVIDIA_EXTENSIONS);
                info!(target: "latency", "enabling VK_NV_low_latency2");
            }
            if caps.supports_extension(AMD_ANTI_LAG) && anti_lag_feature(adapter) {
                add_extensions(args.extensions, &[AMD_ANTI_LAG]);
                let features = AntiLagFeatures {
                    s_type: ANTI_LAG_FEATURES,
                    p_next: args.create_info.p_next.cast_mut(),
                    anti_lag: vk::TRUE,
                };
                chain_feature(args.create_info, features);
                info!(target: "latency", "enabling VK_AMD_anti_lag");
            }
            if present_timing_offered(adapter) {
                add_extensions(args.extensions, &PRESENT_TIMING_EXTENSIONS);
                let features = PresentTimingFeatures {
                    s_type: PRESENT_TIMING_FEATURES,
                    p_next: args.create_info.p_next.cast_mut(),
                    present_timing: vk::TRUE,
                    present_at_absolute_time: vk::FALSE,
                    present_at_relative_time: vk::FALSE,
                };
                chain_feature(args.create_info, features);
                info!(target: "latency", "enabling VK_EXT_present_timing");
            }
        });
    }
}

/// Turns on the instance extension `VK_KHR_get_surface_capabilities2`, which
/// `VK_EXT_present_timing` needs, when the Vulkan loader offers it. wgpu
/// itself does not use it.
fn add_surface_capabilities2(args: &mut wgpu::hal::vulkan::CreateInstanceCallbackArgs<'_, '_, '_>) {
    let name = ash::khr::get_surface_capabilities2::NAME;
    // SAFETY: lists the instance extensions, with no layer.
    let offered = unsafe { args.entry.enumerate_instance_extension_properties(None) };
    let offers = offered.is_ok_and(|offered| {
        offered
            .iter()
            .any(|extension| extension.extension_name_as_c_str() == Ok(name))
    });
    if offers {
        add_extensions(args.extensions, &[name]);
    }
}

fn add_extensions(enabled: &mut Vec<&'static CStr>, names: &[&'static CStr]) {
    for name in names {
        if !enabled.contains(name) {
            enabled.push(name);
        }
    }
}

/// Puts a feature structure at the front of the device create info's chain.
/// `features` must already point its `pNext` at the chain. The create info
/// only borrows its chain for the call that makes the device, so the
/// structure is leaked, once per device.
fn chain_feature<T>(create_info: &mut vk::DeviceCreateInfo<'_>, features: T) {
    let features = Box::leak(Box::new(features));
    create_info.p_next = std::ptr::from_mut(features).cast::<c_void>().cast_const();
}

/// Fills one feature structure from the driver. `features` must be a
/// Vulkan feature structure whose `pNext` is null.
fn read_features<T>(adapter: &wgpu::hal::vulkan::Adapter, features: &mut T) {
    let mut features2 = vk::PhysicalDeviceFeatures2 {
        p_next: std::ptr::from_mut(features).cast::<c_void>(),
        ..Default::default()
    };
    let instance = adapter.shared_instance().raw_instance();
    // SAFETY: the callers ask only drivers that offer the structure's
    // extension, which needs Vulkan 1.1, and the chain holds one structure
    // that lives for the call.
    unsafe {
        instance.get_physical_device_features2(adapter.raw_physical_device(), &mut features2);
    }
}

/// Whether the adapter's `antiLag` feature is there.
fn anti_lag_feature(adapter: &wgpu::hal::vulkan::Adapter) -> bool {
    let mut features = AntiLagFeatures {
        s_type: ANTI_LAG_FEATURES,
        p_next: std::ptr::null_mut(),
        anti_lag: vk::FALSE,
    };
    read_features(adapter, &mut features);
    features.anti_lag == vk::TRUE
}

/// Whether the driver offers `VK_EXT_present_timing` with its `presentTiming`
/// feature, its device dependencies, and the instance extension it needs.
fn present_timing_offered(adapter: &wgpu::hal::vulkan::Adapter) -> bool {
    let caps = adapter.physical_device_capabilities();
    let instance_has = adapter
        .shared_instance()
        .extensions()
        .contains(&ash::khr::get_surface_capabilities2::NAME);
    if !instance_has
        || !PRESENT_TIMING_EXTENSIONS
            .iter()
            .all(|name| caps.supports_extension(name))
    {
        return false;
    }
    let mut features = PresentTimingFeatures {
        s_type: PRESENT_TIMING_FEATURES,
        p_next: std::ptr::null_mut(),
        present_timing: vk::FALSE,
        present_at_absolute_time: vk::FALSE,
        present_at_relative_time: vk::FALSE,
    };
    read_features(adapter, &mut features);
    features.present_timing == vk::TRUE
}

struct Vendor {
    device: ash::Device,
    amd: Option<Amd>,
    nvidia: Option<Nvidia>,
    /// `vkGetSwapchainTimingPropertiesEXT`, when the device was made with
    /// `VK_EXT_present_timing`.
    timing: Option<GetSwapchainTimingProperties>,
}

/// The window's surface, for the refresh mode's query from the main thread.
/// It is weak, so that the window's surface still goes away with the window.
static WINDOW_SURFACE: Mutex<Option<Weak<wgpu::Surface<'static>>>> = Mutex::new(None);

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
    /// The semaphore's newest value.
    value: u64,
    /// The sleep mode last set on the swapchain.
    applied: Option<SleepMode>,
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
    let timing = enabled
        .contains(&PRESENT_TIMING)
        .then(|| {
            // SAFETY: the device was made with `VK_EXT_present_timing`.
            unsafe {
                instance.get_device_proc_addr(
                    raw.handle(),
                    c"vkGetSwapchainTimingPropertiesEXT".as_ptr(),
                )
            }
        })
        .flatten()
        .map(|call| {
            // SAFETY: `vkGetSwapchainTimingPropertiesEXT` has this signature.
            unsafe {
                std::mem::transmute::<unsafe extern "system" fn(), GetSwapchainTimingProperties>(
                    call,
                )
            }
        });
    info!(
        target: "latency",
        amd_anti_lag = amd.is_some(),
        nvidia_low_latency = nvidia.is_some(),
        present_timing = timing.is_some(),
        "low latency mode's driver support"
    );
    let _ = VENDOR.set(Vendor {
        device: raw,
        amd,
        nvidia,
        timing,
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
        nvidia: nvidia().is_some_and(|nvidia| locked(&nvidia.state).swapchain.is_some()),
        present_timing: vendor.timing.is_some(),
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
    let mut state = locked(&amd.state);
    if let Some(max_fps) = max_fps {
        state.max_fps = max_fps;
    }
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
        max_fps: state.max_fps,
        presentation_info: info.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
    };
    // SAFETY: the device was made with `VK_AMD_anti_lag` and its feature,
    // and `data` and `info` live for the call.
    unsafe { (amd.update)(vendor.device.handle(), &data) };
    state.on = mode == ANTI_LAG_MODE_ON;
}

/// Marks frame `frame` for NVIDIA's driver.
pub(super) fn marker(frame: u64, marker: vk::LatencyMarkerNV) {
    let Some(nvidia) = nvidia() else {
        return;
    };
    let state = locked(&nvidia.state);
    let Some(swapchain) = state.swapchain else {
        return;
    };
    let info = vk::SetLatencyMarkerInfoNV::default()
        .present_id(frame)
        .marker(marker);
    // SAFETY: the swapchain is the window's current one, read after its
    // last configure under this lock.
    unsafe { nvidia.calls.set_latency_marker(swapchain, &info) };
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
        let Some(swapchain) = state.swapchain else {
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
        if let Some(swapchain) = state.swapchain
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
    let swapchain = state.swapchain?;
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
/// and the new one is made for NVIDIA's mode and for the refresh mode's
/// query.
pub(super) fn surface_configuring(surface: &Arc<wgpu::Surface<'static>>) {
    let Some(vendor) = VENDOR.get() else {
        return;
    };
    // SAFETY: only reads the surface.
    let hal = unsafe { surface.as_hal::<Vulkan>() };
    if vendor.timing.is_some()
        && let Some(hal) = &hal
    {
        // SAFETY: the device was made with `VK_EXT_present_timing` and its
        // `presentTiming` feature.
        unsafe { hal.set_present_timing(true) };
    }
    let Some(nvidia) = &vendor.nvidia else {
        return;
    };
    let mut state = locked(&nvidia.state);
    state.swapchain = None;
    state.applied = None;
    // SAFETY: the device was made with `VK_NV_low_latency2`.
    let marked = hal.is_some_and(|hal| unsafe { hal.set_latency_mode(true) });
    if !marked {
        info!(target: "latency", "the window's surface is not a Vulkan swapchain");
    }
}

/// The window's swapchain's `refreshDuration` and `refreshInterval`, from
/// `vkGetSwapchainTimingPropertiesEXT`. None when the device has no
/// `VK_EXT_present_timing`, when there is no Vulkan swapchain, when another
/// thread is using the swapchain, and when the driver can't tell yet. Some
/// drivers tell only after the swapchain's first present.
pub(super) fn refresh_timing() -> Option<(u64, u64)> {
    let vendor = VENDOR.get()?;
    let get = vendor.timing?;
    let surface = locked(&WINDOW_SURFACE).as_ref()?.upgrade()?;
    // SAFETY: only reads the surface.
    let hal = unsafe { surface.as_hal::<Vulkan>() }?;
    let mut properties = SwapchainTimingProperties {
        s_type: SWAPCHAIN_TIMING_PROPERTIES,
        p_next: std::ptr::null_mut(),
        refresh_duration: 0,
        refresh_interval: 0,
    };
    let result = hal.try_with_raw_native_swapchain(|swapchain| {
        // SAFETY: the device was made with `VK_EXT_present_timing`, the
        // swapchain is the device's, and the surface holds the swapchain's
        // lock during the call, as the spec asks.
        unsafe {
            get(
                vendor.device.handle(),
                swapchain,
                &mut properties,
                std::ptr::null_mut(),
            )
        }
    })?;
    static WARNED: AtomicBool = AtomicBool::new(false);
    if ![vk::Result::SUCCESS, vk::Result::NOT_READY].contains(&result)
        && !WARNED.swap(true, Ordering::AcqRel)
    {
        warn!(target: "latency", ?result, "vkGetSwapchainTimingPropertiesEXT failed");
    }
    (result == vk::Result::SUCCESS)
        .then_some((properties.refresh_duration, properties.refresh_interval))
}

/// After the window's surface is configured: its swapchain may be new.
pub(super) fn surface_configured(surface: &Arc<wgpu::Surface<'static>>) {
    let Some(vendor) = VENDOR.get() else {
        return;
    };
    *locked(&WINDOW_SURFACE) = Some(Arc::downgrade(surface));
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
