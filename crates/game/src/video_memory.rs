//! The video memory that textures may fill (issue 1310).
//!
//! A player with an RTX 3050 went through five areas in one session, and
//! the graphics card refused a texture three seconds after 202tel was
//! installed. That one refusal ended the game. The copy of Bevy's renderer
//! (`third_party/bevy_render`, `texture/gpu_image.rs`) now catches a refused
//! texture. The texture waits four frames for memory to be freed, and is then
//! made without its largest mip levels until it fits.
//!
//! This module tells the renderer how much room the card has, so that the
//! textures shrink before the driver has to refuse anything. On a discrete
//! card whose driver reports a memory budget, a texture made from an image
//! may fill the card up to `reserve` short of that budget. The memory left is
//! kept for what cannot be made smaller: the buffers of meshes, the render
//! targets and the ray tracing structures. The budget is read from Vulkan's
//! `VK_EXT_memory_budget`, and on Windows from DXGI where the game draws with
//! another API. A card that reports no budget, an integrated GPU that shares
//! the system's memory, and Apple's GPUs get no budget, and only the driver
//! decides there.
//!
//! `KJK_VIDEO_MEMORY_MIB` caps the budget at that many MiB, on any card. A
//! run with a small cap acts as a card with that much memory would, so a
//! large graphics card can show what a small one does.
//!
//! `KJK_VIDEO_MEMORY_REFUSE_PERCENT` is for tests of a full card. wgpu then
//! refuses any allocation that would take the game past that percent of the
//! card's budget, as the driver of a full card does (`refuse_over`).

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

#[cfg(any(windows, target_os = "linux"))]
use ash::vk;
use bevy::prelude::*;
use bevy::render::renderer::{RenderAdapterInfo, RenderDevice};

/// The environment variable that caps the budget, in MiB.
const CAP_VAR: &str = "KJK_VIDEO_MEMORY_MIB";

/// The environment variable that makes wgpu refuse allocations past a
/// percent of the card's budget (`refuse_over`).
const REFUSE_VAR: &str = "KJK_VIDEO_MEMORY_REFUSE_PERCENT";

/// How old a reading of the budget may be before it is read again. Between
/// readings, the bytes of the textures made since are added to the reading.
const READ_EVERY: Duration = Duration::from_millis(50);

const MIB: u64 = 1024 * 1024;

/// The smallest amount of video memory that textures leave free.
const RESERVE_LEAST: u64 = 256 * MIB;

/// The video memory that textures leave free on a card with this budget:
/// an eighth of the budget, and at least `RESERVE_LEAST`.
pub fn reserve(budget: u64) -> u64 {
    (budget / 8).max(RESERVE_LEAST)
}

/// Where the budget is read from.
enum Source {
    /// Vulkan's memory budget extension, for the largest heap on the card.
    /// The instance's table of functions is large, so it is kept boxed.
    #[cfg(any(windows, target_os = "linux"))]
    Vulkan {
        instance: Box<ash::Instance>,
        physical: vk::PhysicalDevice,
    },
    /// DXGI's report of the card's local memory, by its PCI numbers.
    #[cfg(windows)]
    Dxgi { vendor: u32, device: u32 },
    /// wgpu's own count of what it has allocated, with the cap as the
    /// budget. Only used when the cap is set, and the card either reports
    /// nothing or shares the system's memory.
    Allocator,
}

/// The budget and what the program uses of it, in bytes, as read at `at`.
#[derive(Clone, Copy)]
struct Reading {
    at: Instant,
    budget: u64,
    used: u64,
}

struct Budget {
    /// The render device, kept so that the raw handles of `source` stay valid.
    device: wgpu::Device,
    source: Source,
    cap: Option<u64>,
    last: Option<Reading>,
    /// The bytes of the textures made since `last` was read.
    since: u64,
}

impl Budget {
    fn read(&self) -> Option<(u64, u64)> {
        let (budget, used) = match &self.source {
            #[cfg(any(windows, target_os = "linux"))]
            Source::Vulkan { instance, physical } => vulkan_budget(instance, *physical)?,
            #[cfg(windows)]
            Source::Dxgi { vendor, device } => {
                crate::report_perf::video_memory(*vendor, *device)?.budget?
            }
            Source::Allocator => (
                u64::MAX,
                self.device
                    .generate_allocator_report()?
                    .total_allocated_bytes,
            ),
        };
        Some((self.cap.map_or(budget, |cap| budget.min(cap)), used))
    }

    /// A reading at most `READ_EVERY` old.
    fn reading(&mut self) -> Option<Reading> {
        if self.last.is_none_or(|last| last.at.elapsed() >= READ_EVERY) {
            self.last = self.read().map(|(budget, used)| Reading {
                at: Instant::now(),
                budget,
                used,
            });
            self.since = 0;
        }
        self.last
    }

    /// Whether `bytes` more fit with the reserve still free. A yes counts
    /// the bytes as used until the next reading. A no makes the next ask
    /// read the budget again, so that memory freed meanwhile, such as the
    /// textures of an area the party left, counts at once.
    fn room(&mut self, bytes: u64) -> bool {
        let Some(reading) = self.reading() else {
            return true;
        };
        let limit = reading.budget.saturating_sub(reserve(reading.budget));
        let fits = reading.used + self.since + bytes <= limit;
        if fits {
            self.since += bytes;
        } else {
            self.last = None;
        }
        fits
    }
}

static BUDGET: Mutex<Option<Budget>> = Mutex::new(None);

/// The check the renderer asks before it makes a texture from an image
/// (`bevy::render::texture::set_texture_room`).
fn room(bytes: u64) -> bool {
    BUDGET
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
        .is_none_or(|budget| budget.room(bytes))
}

/// The budget and the memory in use, in MiB, as last read. `None` when the
/// card reports no budget.
pub fn latest() -> Option<(u64, u64)> {
    let budget = BUDGET.lock().unwrap_or_else(PoisonError::into_inner);
    let reading = budget.as_ref()?.last?;
    Some((reading.budget / MIB, reading.used / MIB))
}

/// The percent of the card's budget past which wgpu refuses any
/// allocation, from `KJK_VIDEO_MEMORY_REFUSE_PERCENT` (1 to 100). The render
/// device is made with it, so that a test can make a graphics card refuse a
/// texture as a full card does. wgpu checks it only on Vulkan with the
/// memory budget extension.
pub fn refuse_over() -> Option<u8> {
    let percent: u8 = std::env::var(REFUSE_VAR).ok()?.trim().parse().ok()?;
    (1..=100).contains(&percent).then_some(percent)
}

/// The cap that `KJK_VIDEO_MEMORY_MIB` sets, in bytes.
fn cap() -> Option<u64> {
    let mib: u64 = std::env::var(CAP_VAR).ok()?.trim().parse().ok()?;
    (mib > 0).then(|| mib * MIB)
}

/// The budget and the memory in use of the largest device-local heap, as
/// Vulkan's memory budget extension reports them.
#[cfg(any(windows, target_os = "linux"))]
fn vulkan_budget(instance: &ash::Instance, physical: vk::PhysicalDevice) -> Option<(u64, u64)> {
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
    // SAFETY: the instance and the physical device belong to the render
    // device that `Budget` keeps, and the instance's API version is 1.1 or
    // later (`vulkan_source`), so the call is loaded.
    unsafe { instance.get_physical_device_memory_properties2(physical, &mut properties) };
    let memory = properties.memory_properties;
    let heaps = memory.memory_heaps_as_slice();
    let (index, _) = heaps
        .iter()
        .enumerate()
        .filter(|(_, heap)| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
        .max_by_key(|(_, heap)| heap.size)?;
    let reported = budget.heap_budget[index];
    (reported > 0).then_some((reported, budget.heap_usage[index]))
}

/// The Vulkan source of a render device made with the memory budget
/// extension.
#[cfg(any(windows, target_os = "linux"))]
fn vulkan_source(device: &wgpu::Device) -> Option<Source> {
    // SAFETY: the raw handles are used only while `Budget` keeps a clone of
    // `device`, which it does for the rest of the run.
    let hal = unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }?;
    let shared = hal.shared_instance();
    if !hal
        .enabled_device_extensions()
        .contains(&ash::ext::memory_budget::NAME)
        || shared.instance_api_version() < vk::API_VERSION_1_1
    {
        return None;
    }
    Some(Source::Vulkan {
        instance: Box::new(shared.raw_instance().clone()),
        physical: hal.raw_physical_device(),
    })
}

/// Where this run reads the budget from, if anywhere. A device that shares
/// the system's memory reports no budget of its own, and some of their
/// drivers, such as lavapipe, count the whole system's memory as in use. A
/// capped run on such a device counts only what wgpu has allocated.
fn source(device: &wgpu::Device, info: &wgpu::AdapterInfo, capped: bool) -> Option<Source> {
    if info.device_type != wgpu::DeviceType::DiscreteGpu {
        return capped.then_some(Source::Allocator);
    }
    #[cfg(any(windows, target_os = "linux"))]
    let reported = vulkan_source(device);
    // macOS reports no Vulkan or DXGI budget for a discrete card either.
    #[cfg(not(any(windows, target_os = "linux")))]
    let reported: Option<Source> = {
        let _ = device;
        None
    };
    #[cfg(windows)]
    let reported = reported.or_else(|| {
        crate::report_perf::video_memory(info.vendor, info.device)
            .and_then(|memory| memory.budget)
            .map(|_| Source::Dxgi {
                vendor: info.vendor,
                device: info.device,
            })
    });
    reported.or_else(|| capped.then_some(Source::Allocator))
}

/// Reads the card's budget once the render device is made, and gives the
/// renderer its check.
fn start(device: Res<RenderDevice>, info: Res<RenderAdapterInfo>) {
    let device = device.wgpu_device().clone();
    let cap = cap();
    let Some(source) = source(&device, &info, cap.is_some()) else {
        info!(
            target: "video_memory",
            "{} reports no video memory budget, so only its driver decides whether a texture fits",
            info.name
        );
        bevy::render::texture::set_texture_room(None);
        return;
    };
    let mut budget = Budget {
        device,
        source,
        cap,
        last: None,
        since: 0,
    };
    match budget.reading() {
        Some(reading) => info!(
            target: "video_memory",
            "{}: a video memory budget of {} MiB{}, {} MiB in use, and textures leave {} MiB free",
            info.name,
            reading.budget / MIB,
            if cap.is_some() { format!(" (capped by {CAP_VAR})") } else { String::new() },
            reading.used / MIB,
            reserve(reading.budget) / MIB,
        ),
        None => info!(
            target: "video_memory",
            "{}: the video memory budget did not read, so only the driver decides whether a texture fits",
            info.name
        ),
    }
    *BUDGET.lock().unwrap_or_else(PoisonError::into_inner) = Some(budget);
    bevy::render::texture::set_texture_room(Some(room));
}

/// Gives the renderer the card's video memory budget (`start`).
pub struct VideoMemoryPlugin;

impl Plugin for VideoMemoryPlugin {
    fn build(&self, _app: &mut App) {}

    fn finish(&self, app: &mut App) {
        if let Some(render_app) = app.get_sub_app_mut(bevy::render::RenderApp) {
            render_app.add_systems(bevy::render::RenderStartup, start);
        }
    }
}

/// The probes of the video memory budget (`kjk sim probes --only "video
/// memory"`, and the approved test `texture_memory`). A texture that the
/// graphics card refuses is made smaller and the refusal does not reach the
/// program as an error. A texture that the budget has no room for is made
/// smaller before the driver is asked. A texture that loses its largest
/// levels keeps the data of the levels left, in either data order, and a
/// block-compressed one keeps whole blocks.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![
        ("a refused texture is drawn smaller", refused_probe()),
        ("the budget makes a texture smaller", budget_probe()),
        ("a smaller texture keeps its levels' data", levels_probe()),
    ]
}

/// A graphics device for the probes, with the errors it did not catch.
#[cfg(feature = "probes")]
struct ProbeDevice {
    device: wgpu::Device,
    queue: wgpu::Queue,
    name: String,
    errors: std::sync::Arc<Mutex<Vec<String>>>,
}

#[cfg(feature = "probes")]
impl ProbeDevice {
    /// A device on the first Vulkan or Metal graphics card. `refuse_over`
    /// makes wgpu refuse any allocation that would take the program past
    /// that percent of the card's budget, as a card with less memory would.
    fn open(refuse_over: Option<u8>) -> Result<ProbeDevice, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::METAL,
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds {
                for_resource_creation: refuse_over,
                for_device_loss: None,
            },
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter =
            bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
                apply_limit_buckets: false,
            }))
            .map_err(|error| format!("no Vulkan or Metal graphics card: {error}"))?;
        let name = adapter.get_info().name;
        let (device, queue) =
            bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("video_memory probes"),
                required_features: wgpu::Features::empty(),
                required_limits: adapter.limits(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            }))
            .map_err(|error| format!("{name}: {error}"))?;
        let errors: std::sync::Arc<Mutex<Vec<String>>> = std::sync::Arc::default();
        let kept = errors.clone();
        device.on_uncaptured_error(std::sync::Arc::new(move |error: wgpu::Error| {
            kept.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(error.to_string().lines().next().unwrap_or("").to_string());
        }));
        Ok(ProbeDevice {
            device,
            queue,
            name,
            errors,
        })
    }

    /// `probe` run on a device from `open`. A machine without a graphics
    /// card passes with a note, as there is no texture to make there.
    fn with(
        refuse_over: Option<u8>,
        probe: impl FnOnce(ProbeDevice) -> Result<String, String>,
    ) -> Result<String, String> {
        match ProbeDevice::open(refuse_over) {
            Ok(device) => probe(device),
            Err(why) => Ok(format!("{why}, so there is nothing to see")),
        }
    }

    /// The texture of `image` as the renderer makes it, given up to
    /// `frames` frames, and the errors that reached the program meanwhile.
    fn prepared(
        &self,
        image: bevy::image::Image,
        frames: usize,
    ) -> Result<(Option<bevy::render::texture::GpuImage>, Vec<String>), String> {
        use bevy::ecs::system::{SystemState, lifetimeless::SRes};
        use bevy::render::render_asset::{PrepareAssetError, RenderAsset};
        use bevy::render::render_resource::DefaultImageSamplerDescriptor;
        use bevy::render::renderer::RenderQueue;
        use bevy::render::texture::{DefaultImageSampler, GpuImage};
        let mut world = World::new();
        world.insert_resource(RenderDevice::new(self.device.clone()));
        world.insert_resource(RenderQueue::new(self.queue.clone()));
        world.insert_resource(DefaultImageSamplerDescriptor(default()));
        world.init_resource::<DefaultImageSampler>();
        let mut state = SystemState::<(
            SRes<RenderDevice>,
            SRes<RenderQueue>,
            SRes<DefaultImageSampler>,
        )>::new(&mut world);
        let mut param = state
            .get(&world)
            .map_err(|error| format!("the renderer's resources: {error}"))?;
        let id = AssetId::<bevy::image::Image>::Uuid {
            uuid: bevy::asset::uuid::Uuid::new_v4(),
        };
        let mut image = image;
        let mut made = None;
        for _ in 0..frames {
            match GpuImage::prepare_asset(image, id, &mut param, None) {
                Ok(gpu) => {
                    made = Some(gpu);
                    break;
                }
                Err(PrepareAssetError::RetryNextUpdate(back)) => image = back,
                Err(PrepareAssetError::AsBindGroupError(_)) => break,
            }
        }
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let errors =
            std::mem::take(&mut *self.errors.lock().unwrap_or_else(PoisonError::into_inner));
        Ok((made, errors))
    }
}

/// A two-dimensional image of `side` texels square and `layers` layers in
/// `format`, with `levels` mip levels whose data is `data`, laid out in
/// `order`. Bevy's `Image::new` checks the data against one level only, so
/// the image is made empty and given its data after.
#[cfg(feature = "probes")]
fn probe_image(
    side: u32,
    layers: u32,
    format: bevy::render::render_resource::TextureFormat,
    levels: u32,
    data: Vec<u8>,
    order: bevy::render::render_resource::TextureDataOrder,
) -> bevy::image::Image {
    use bevy::render::render_resource::{Extent3d, TextureDimension};
    let mut image = bevy::image::Image::new_uninit(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers,
        },
        TextureDimension::D2,
        format,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = levels;
    image.data = Some(data);
    image.data_order = order;
    image
}

/// An RGBA8 image `side` texels square with its whole mip chain.
#[cfg(feature = "probes")]
fn chained_image(side: u32) -> bevy::image::Image {
    probe_image(
        side,
        1,
        bevy::render::render_resource::TextureFormat::Rgba8Unorm,
        side.ilog2() + 1,
        vec![0; chained_bytes(side) as usize],
        default(),
    )
}

/// The bytes of `chained_image(side)`.
#[cfg(feature = "probes")]
fn chained_bytes(side: u32) -> u64 {
    (0..=side.ilog2())
        .map(|level| u64::from(side >> level).pow(2) * 4)
        .sum()
}

/// The memory that `refused_probe`'s device may still take, past what the
/// program used when the probe began, before wgpu refuses an allocation.
/// On a device that shares the system's memory, such as lavapipe, a smaller
/// try also takes a copy of its data and a staging buffer from this room.
#[cfg(feature = "probes")]
const HEADROOM: u64 = 512 * MIB;

/// The frames `refused_probe` gives its texture. The texture waits four
/// frames for memory, and the fifth frame tries every smaller size. If none
/// fits, the texture waits again, so 16 frames allow three such rounds.
#[cfg(feature = "probes")]
const REFUSED_FRAMES: usize = 16;

/// The card's budget and the program's use of it, as Vulkan's memory budget
/// extension reports them for `probe`'s card.
#[cfg(all(feature = "probes", any(windows, target_os = "linux")))]
fn probe_budget(probe: &ProbeDevice) -> Option<(u64, u64)> {
    match vulkan_source(&probe.device)? {
        Source::Vulkan { instance, physical } => vulkan_budget(&instance, physical),
        _ => None,
    }
}

/// Apple's GPUs report no Vulkan budget.
#[cfg(all(feature = "probes", not(any(windows, target_os = "linux"))))]
fn probe_budget(_probe: &ProbeDevice) -> Option<(u64, u64)> {
    None
}

/// A device is made that refuses any allocation past the smallest percent
/// of the card's budget that leaves `HEADROOM` over what the program uses
/// when the probe begins. A texture larger than the room left under that
/// percent is refused by wgpu, as a full card's driver refuses it. The
/// renderer then makes it smaller, and no error reaches the program.
#[cfg(feature = "probes")]
fn refused_probe() -> Result<String, String> {
    let first = match ProbeDevice::open(None) {
        Ok(first) => first,
        Err(why) => return Ok(format!("{why}, so there is nothing to see")),
    };
    let Some((budget, used)) = probe_budget(&first) else {
        return Ok(format!(
            "{} reports no Vulkan memory budget, so wgpu refuses nothing and there is nothing to see",
            first.name
        ));
    };
    drop(first);
    let percent = ((used + HEADROOM) * 100).div_ceil(budget.max(1));
    let Some(percent) = u8::try_from(percent).ok().filter(|percent| *percent <= 100) else {
        return Ok(format!(
            "{} MiB of a {} MiB budget is in use, so no percent of the budget leaves {} MiB",
            used / MIB,
            budget / MIB,
            HEADROOM / MIB
        ));
    };
    let probe = ProbeDevice::open(Some(percent))?;
    let (budget, used) = probe_budget(&probe).ok_or("the budget no longer reads")?;
    let room = (budget / 100 * u64::from(percent)).saturating_sub(used);
    let largest = probe.device.limits().max_texture_dimension_2d;
    let Some(side) = (8..=largest.ilog2())
        .map(|power| 1u32 << power)
        .find(|&side| chained_bytes(side) > room)
    else {
        return Ok(format!(
            "{}: no texture of up to {largest} texels a side is over the room of {} MiB",
            probe.name,
            room / MIB
        ));
    };
    let (made, errors) = probe.prepared(chained_image(side), REFUSED_FRAMES)?;
    let made = made.map(|gpu| gpu.texture_descriptor.size.width);
    sim::probe::check(
        errors.is_empty() && made.is_some_and(|width| width < side),
        format!(
            "{}: {} MiB of room under {percent}% of a {} MiB budget, a texture of {side} texels \
             a side ({} MiB) made {} wide, errors that reached the program {errors:?}",
            probe.name,
            room / MIB,
            budget / MIB,
            chained_bytes(side) / MIB,
            made.map_or_else(|| "never".to_string(), |width| width.to_string()),
        ),
    )
}

/// Under a budget with room for 4 MiB of texture, a texture of 2048 texels
/// a side with its mip chain (21 MiB) is made at 512 (1.3 MiB), the largest
/// size that fits, though the driver would take the whole texture.
#[cfg(feature = "probes")]
fn budget_probe() -> Result<String, String> {
    const SIDE: u32 = 2048;
    const WANTED: u32 = 512;
    ProbeDevice::with(None, |probe| {
        bevy::render::texture::set_texture_room(Some(|bytes| bytes <= 4 * MIB));
        let prepared = probe.prepared(chained_image(SIDE), 8);
        bevy::render::texture::set_texture_room(None);
        let (made, errors) = prepared?;
        let made = made.map(|gpu| gpu.texture_descriptor.size.width);
        sim::probe::check(
            errors.is_empty() && made == Some(WANTED),
            format!(
                "{}: a texture of {SIDE} texels a side made {} wide (wanted {WANTED}), errors {errors:?}",
                probe.name,
                made.map_or_else(|| "never".to_string(), |width| width.to_string()),
            ),
        )
    })
}

/// A cube map of 4 texels a side with 3 levels, in both data orders, loses
/// its largest level and keeps the other two levels of each face. A BC1
/// texture of 8 texels a side loses one level but not two, as 2 texels is
/// not a whole block.
#[cfg(feature = "probes")]
fn levels_probe() -> Result<String, String> {
    use bevy::render::render_resource::{Extent3d, TextureDataOrder, TextureFormat};
    use bevy::render::texture::without_top_levels;
    let level_bytes = |level: u32| (4usize >> level).pow(2) * 4;
    // Each byte names its face and its level: face * 16 + level.
    let cube = |order: TextureDataOrder| {
        let mut data = Vec::new();
        let mut push = |face: u8, level: u32| {
            data.extend(std::iter::repeat_n(
                face * 16 + level as u8,
                level_bytes(level),
            ));
        };
        match order {
            TextureDataOrder::LayerMajor => {
                (0..6).for_each(|face| (0..3).for_each(|level| push(face, level)))
            }
            TextureDataOrder::MipMajor => {
                (0..3).for_each(|level| (0..6).for_each(|face| push(face, level)))
            }
        }
        probe_image(4, 6, TextureFormat::Rgba8Unorm, 3, data, order)
    };
    let mut seen = Vec::new();
    let mut good = true;
    for order in [TextureDataOrder::LayerMajor, TextureDataOrder::MipMajor] {
        let smaller = without_top_levels(&cube(order), 1);
        let wanted: Vec<u8> = match order {
            TextureDataOrder::LayerMajor => (0..6u8)
                .flat_map(|face| {
                    (1..3u32).flat_map(move |level| {
                        std::iter::repeat_n(face * 16 + level as u8, level_bytes(level))
                    })
                })
                .collect(),
            TextureDataOrder::MipMajor => (1..3u32)
                .flat_map(|level| {
                    (0..6u8).flat_map(move |face| {
                        std::iter::repeat_n(face * 16 + level as u8, level_bytes(level))
                    })
                })
                .collect(),
        };
        let ok = smaller.as_ref().is_some_and(|smaller| {
            let desc = &smaller.texture_descriptor;
            desc.size
                == Extent3d {
                    width: 2,
                    height: 2,
                    depth_or_array_layers: 6,
                }
                && desc.mip_level_count == 2
                && smaller.data.as_deref() == Some(wanted.as_slice())
        });
        good &= ok;
        seen.push(format!("{order:?} {}", if ok { "kept" } else { "wrong" }));
    }
    // Levels of 8, 4, 2 and 1 texels: 4, 1, 1 and 1 blocks of 8 bytes.
    let bc1 = probe_image(
        8,
        1,
        TextureFormat::Bc1RgbaUnorm,
        4,
        vec![0; (4 + 1 + 1 + 1) * 8],
        default(),
    );
    let one = without_top_levels(&bc1, 1).map(|image| image.texture_descriptor.size.width);
    let two = without_top_levels(&bc1, 2).map(|image| image.texture_descriptor.size.width);
    good &= one == Some(4) && two.is_none();
    seen.push(format!(
        "BC1 without one level {one:?}, without two {two:?}"
    ));
    sim::probe::check(good, seen.join(", "))
}
