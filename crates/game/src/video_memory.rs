//! The one authority over video memory (issue 1310).
//!
//! A player with an RTX 3050 went through five areas in one session, and
//! the graphics card refused a texture three seconds after 202tel was
//! installed. That one refusal ended the game. This module now decides, for
//! the whole program, how much video memory the game may fill and how full
//! it is. The renderer, the World Streaming caches and the shadow atlas all
//! read the same numbers from here.
//!
//! The card's budget is read from Vulkan's `VK_EXT_memory_budget`, and on
//! Windows from DXGI where the game draws with another API. The size of the
//! card's largest device-local heap is read from Vulkan as well, so a
//! discrete card on Linux knows its memory even when its driver offers no
//! other report. A card that reports no budget, an integrated GPU that shares
//! the system's memory, and Apple's GPUs get no budget, and only the driver
//! decides there.
//!
//! A part of the budget is never filled by textures (`reserve`). It is kept
//! for what cannot be made smaller: the buffers of meshes, the render
//! targets that a resize makes again, and the ray tracing structures. The
//! rest is the usable limit. How close the game is to that limit is the
//! pressure (`Pressure`). Under pressure, the main world frees what the
//! player cannot see first (`game_render::vram_pressure`), and only then are
//! textures made smaller.
//!
//! `KJK_VIDEO_MEMORY_MIB` caps the budget and the card's size at that many
//! MiB, on any card. A run with a small cap acts as a card with that much
//! memory would, so a large graphics card can show what a small one does.
//!
//! `KJK_VIDEO_MEMORY_REFUSE_PERCENT` is for tests of a full card. wgpu then
//! refuses any allocation that would take the game past that percent of the
//! card's budget, as the driver of a full card does (`refuse_over`). wgpu
//! also refuses the upload buffers of `Queue::write_buffer` and
//! `Queue::write_texture` past that percent, which a real driver places in
//! system memory instead, and wgpu loses the device when an upload buffer is
//! refused. On an NVIDIA T4, a game run with this setting ended with a lost
//! device at the first area whose textures filled the card. So the setting
//! suits the probes, which each check a few allocations, and not whole game
//! runs.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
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

/// How old a reading must be before a texture that did not fit makes the
/// next ask read the budget again. Within one burst of textures, the driver's
/// reading does not change between two tries of the same texture, and on
/// Windows each reading asks DXGI anew.
const READ_AGAIN_AFTER_NO: Duration = Duration::from_millis(8);

/// How old a reading of wgpu's own count of its allocations may be. Making
/// that count walks every block wgpu allocated, so it is read less often.
const READ_ALLOCATOR_EVERY: Duration = Duration::from_millis(250);

const MIB: u64 = 1024 * 1024;

/// The least memory kept free when ray tracing is off.
const RESERVE_FLOOR: u64 = 256 * MIB;

/// The least memory kept free when ray tracing is on. The history of the
/// ray-traced direct light (83 MiB at 1080p) is made lazily, and the ray
/// tracing structures of a new area are built after its textures.
const RESERVE_FLOOR_RAYS: u64 = 384 * MIB;

/// The most memory kept free, whatever the size of the card.
const RESERVE_CEILING: u64 = 768 * MIB;

/// The least memory kept free under a very small test cap.
const RESERVE_LEAST_TINY: u64 = 64 * MIB;

/// The memory kept free on a card with this budget: a tenth of the budget,
/// at least `RESERVE_FLOOR` (or `RESERVE_FLOOR_RAYS` with ray tracing on)
/// and at most `RESERVE_CEILING`. A budget under three times the floor is a
/// test cap, such as 480 MiB on a software renderer. There the reserve is
/// 35% of the budget, and at least `RESERVE_LEAST_TINY`, so that the first
/// area still has room for its textures.
pub fn reserve(budget: u64, rays: bool) -> u64 {
    let floor = if rays {
        RESERVE_FLOOR_RAYS
    } else {
        RESERVE_FLOOR
    };
    let target = (budget / 10).clamp(floor, RESERVE_CEILING);
    if budget < floor * 3 {
        (budget * 35 / 100).max(RESERVE_LEAST_TINY).min(target)
    } else {
        target
    }
}

/// How close the game is to the usable limit (the budget less the
/// reserve). The order of the variants is the order of severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
#[repr(u8)]
pub enum Pressure {
    /// There is room. Every cache may fill.
    #[default]
    Normal = 0,
    /// Less than `margins().0` is left. The main world stops staging the
    /// next area's textures and frees every cache the player cannot see.
    Tight = 1,
    /// Nothing is left. On top of `Tight`, new textures are made smaller.
    Critical = 2,
    /// The driver refused an allocation within the last `EMERGENCY_FRAMES`
    /// frames. The main world frees memory as under `Critical`, whatever
    /// room the last reading showed, because the refusal shows that the
    /// reading was out of date. No texture is made whole again meanwhile.
    Emergency = 3,
}

impl Pressure {
    fn from_u8(value: u8) -> Pressure {
        match value {
            1 => Pressure::Tight,
            2 => Pressure::Critical,
            3 => Pressure::Emergency,
            _ => Pressure::Normal,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Pressure::Normal => "normal",
            Pressure::Tight => "tight",
            Pressure::Critical => "critical",
            Pressure::Emergency => "emergency",
        }
    }
}

/// The frames that `Pressure::Emergency` lasts after a refusal.
const EMERGENCY_FRAMES: u64 = 16;

/// The room left at which the pressure becomes `Tight`, and the room at
/// which it goes back to `Normal`, for a usable limit of `usable` bytes. The
/// gap between the two keeps the pressure from flickering. Under a usable
/// limit of 512 MiB, the margins are a quarter and two fifths of it.
pub fn margins(usable: u64) -> (u64, u64) {
    if usable < 512 * MIB {
        (usable / 4, usable * 2 / 5)
    } else {
        (128 * MIB, 256 * MIB)
    }
}

/// The pressure after `previous`, with `headroom` bytes left under a usable
/// limit of `usable` bytes.
pub fn next_pressure(previous: Pressure, headroom: u64, usable: u64, refused: bool) -> Pressure {
    if refused {
        return Pressure::Emergency;
    }
    if headroom == 0 {
        return Pressure::Critical;
    }
    let (enter, exit) = margins(usable);
    let limit = if previous >= Pressure::Tight {
        exit
    } else {
        enter
    };
    if headroom < limit {
        Pressure::Tight
    } else {
        Pressure::Normal
    }
}

/// Where the budget is read from.
enum Source {
    /// Vulkan's memory budget extension, for the largest heap on the card.
    /// The instance's table of functions is large, so it is kept boxed. The
    /// device is kept so that the raw handles stay valid.
    #[cfg(any(windows, target_os = "linux"))]
    Vulkan {
        _device: wgpu::Device,
        instance: Box<ash::Instance>,
        physical: vk::PhysicalDevice,
    },
    /// DXGI's report of the card's local memory, by its PCI numbers.
    #[cfg(windows)]
    Dxgi { vendor: u32, device: u32 },
    /// wgpu's own count of what it has allocated, with the cap as the
    /// budget. Only used when the cap is set, and the card either reports
    /// nothing or shares the system's memory.
    Allocator(wgpu::Device),
    /// A fixed budget, with the use in `TEST_USED`, for the probes.
    #[cfg(feature = "probes")]
    Fixed(u64),
}

/// The budget and what the program uses of it, in bytes, as read at `at`.
#[derive(Clone, Copy)]
struct Reading {
    at: Instant,
    budget: u64,
    used: u64,
}

struct Budget {
    source: Source,
    cap: Option<u64>,
    /// Whether the render device traces rays, which raises the reserve.
    rays: bool,
    /// Whether the cap was learned from a refusal on a card that reports no
    /// budget (`learned_budget`), so that each later refusal sets it again.
    learned: bool,
    last: Option<Reading>,
    /// The bytes of the textures made since `last` was read.
    since: u64,
    /// The images the main world added that the renderer has not made yet,
    /// with their bytes and when they were added (`note_pending`).
    pending: HashMap<AssetId<Image>, (u64, Instant)>,
}

impl Budget {
    fn read(&self) -> Option<(u64, u64)> {
        let (budget, used) = match &self.source {
            #[cfg(any(windows, target_os = "linux"))]
            Source::Vulkan {
                instance, physical, ..
            } => vulkan_budget(instance, *physical)?,
            // A budget of 0 is a driver that reports nothing, not a full card.
            #[cfg(windows)]
            Source::Dxgi { vendor, device } => crate::report_perf::video_memory(*vendor, *device)?
                .budget
                .filter(|&(budget, _)| budget > 0)?,
            Source::Allocator(device) => (
                u64::MAX,
                device.generate_allocator_report()?.total_allocated_bytes,
            ),
            #[cfg(feature = "probes")]
            Source::Fixed(budget) => (*budget, TEST_USED.load(Ordering::Relaxed)),
        };
        Some((self.cap.map_or(budget, |cap| budget.min(cap)), used))
    }

    /// A reading at most `READ_EVERY` old (`READ_ALLOCATOR_EVERY` for wgpu's
    /// own count).
    fn reading(&mut self) -> Option<Reading> {
        let every = match self.source {
            Source::Allocator(_) => READ_ALLOCATOR_EVERY,
            _ => READ_EVERY,
        };
        if self.last.is_none_or(|last| last.at.elapsed() >= every) {
            self.last = self.read().map(|(budget, used)| Reading {
                at: Instant::now(),
                budget,
                used,
            });
            self.since = 0;
        }
        self.last
    }

    /// The usable limit of a reading: the budget less the reserve.
    fn usable(&self, reading: Reading) -> u64 {
        reading
            .budget
            .saturating_sub(reserve(reading.budget, self.rays))
    }

    /// Whether `bytes` more fit under the usable limit. A yes counts the
    /// bytes as used until the next reading. A no makes the next ask read
    /// the budget again, once the reading is `READ_AGAIN_AFTER_NO` old, so
    /// that memory freed meanwhile, such as the textures of an area the party
    /// left, counts soon. The images the main world added but the renderer
    /// has not made yet are not counted here, as each of them is asked about
    /// in turn.
    fn room(&mut self, bytes: u64) -> bool {
        let Some(reading) = self.reading() else {
            return true;
        };
        let fits = reading.used + self.since + bytes <= self.usable(reading);
        if fits {
            self.since += bytes;
        } else if reading.at.elapsed() >= READ_AGAIN_AFTER_NO {
            self.last = None;
        }
        fits
    }
}

static BUDGET: Mutex<Option<Budget>> = Mutex::new(None);

/// The use that `Source::Fixed` reports, for the probes.
#[cfg(feature = "probes")]
static TEST_USED: AtomicU64 = AtomicU64::new(0);

/// The main world's frame, counted by `track`.
static FRAME: AtomicU64 = AtomicU64::new(0);
/// The frame of the last refusal by the driver, plus one (0 for none).
static REFUSED_AT: AtomicU64 = AtomicU64::new(0);
static PRESSURE: AtomicU8 = AtomicU8::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static HEADROOM: AtomicU64 = AtomicU64::new(u64::MAX);
static USABLE: AtomicU64 = AtomicU64::new(u64::MAX);
/// The bytes of the textures in the dormant pool (`note_dormant`).
static DORMANT: AtomicU64 = AtomicU64::new(0);
static RESERVE: AtomicU64 = AtomicU64::new(0);
static TRIM: AtomicBool = AtomicBool::new(false);
static REFUSALS: AtomicU64 = AtomicU64::new(0);
static EVICTIONS: AtomicU64 = AtomicU64::new(0);
static PROMOTED: AtomicU64 = AtomicU64::new(0);

/// The render device of a run whose card reports no budget, and whether it
/// traces rays. The first refusal by the driver sets a budget from it
/// (`learned_budget`).
static UNMEASURED: Mutex<Option<(wgpu::Device, bool)>> = Mutex::new(None);

/// The least memory wgpu must have allocated for a refusal to set a learned
/// budget. A refusal with less in use is taken as one allocation that is too
/// large for the card, not as a full card.
const LEARN_FLOOR: u64 = 512 * MIB;

/// A budget for a card that reports none, learned from a refusal. The memory
/// that wgpu had allocated when the driver refused is taken as the card's
/// budget, and wgpu's own count is read as the use from then on. Textures
/// are then made smaller before the driver refuses them, and reduced
/// textures are made whole again only while the count leaves room for them.
/// `None` when wgpu keeps no count on this backend, or had less than
/// `LEARN_FLOOR` allocated.
fn learned_budget(device: &wgpu::Device, rays: bool) -> Option<Budget> {
    let allocated = device.generate_allocator_report()?.total_allocated_bytes;
    (allocated >= LEARN_FLOOR).then(|| Budget {
        source: Source::Allocator(device.clone()),
        cap: Some(allocated),
        rays,
        learned: true,
        last: None,
        since: 0,
        pending: HashMap::new(),
    })
}

/// A texture the renderer made smaller than its image.
#[derive(Clone, Copy, Debug)]
pub struct Reduced {
    pub id: AssetId<Image>,
    /// The size the texture was made at.
    pub size: UVec2,
    /// The bytes of the image's data as made.
    pub bytes: u64,
    /// The bytes of the image's whole data, before any level was left out.
    pub full_bytes: u64,
    /// How many of the image's largest mip levels were left out.
    pub dropped: u32,
}

/// The textures reduced since the main world last asked (`take_reduced`).
static REDUCED: Mutex<Vec<Reduced>> = Mutex::new(Vec::new());

/// The images whose next texture the main world waits for (`watch_made`),
/// and the ones among them that the renderer has made a texture for since
/// the main world last asked (`take_made`).
struct Remade {
    watched: Vec<AssetId<Image>>,
    made: Vec<AssetId<Image>>,
}

static REMADE: Mutex<Remade> = Mutex::new(Remade {
    watched: Vec::new(),
    made: Vec::new(),
});

fn remade() -> std::sync::MutexGuard<'static, Remade> {
    REMADE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lock() -> std::sync::MutexGuard<'static, Option<Budget>> {
    BUDGET.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The check the renderer asks before it makes a texture from an image
/// (`bevy::render::texture::set_texture_room`).
fn room(bytes: u64) -> bool {
    lock().as_mut().is_none_or(|budget| budget.room(bytes))
}

/// Told by the renderer when it made the texture of an image
/// (`bevy::render::texture::TextureEvents`).
fn made(event: bevy::render::texture::TextureMade) {
    if let Some(budget) = lock().as_mut() {
        budget.pending.remove(&event.id);
    }
    {
        let mut remade = remade();
        if let Some(at) = remade.watched.iter().position(|id| *id == event.id) {
            remade.watched.swap_remove(at);
            remade.made.push(event.id);
        }
    }
    if event.dropped > 0 {
        REDUCED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Reduced {
                id: event.id,
                size: UVec2::new(event.size.width, event.size.height),
                bytes: event.bytes,
                full_bytes: event.asked_bytes,
                dropped: event.dropped,
            });
    }
}

/// Told by the renderer when a texture did not fit: the main world frees
/// what the player cannot see at once, instead of after its cooldown.
fn not_fitted() {
    TRIM.store(true, Ordering::Relaxed);
}

/// Notes that the driver refused an allocation, so that the pressure is
/// `Emergency` for the next `EMERGENCY_FRAMES` frames and the budget is read
/// again at once. On a card that reports no budget, the first refusal sets
/// a learned budget (`learned_budget`), and each later one sets its cap
/// again. The renderer calls it for every refusal it catches, and the render
/// error handler for one that reached the program (`crash`).
pub fn record_refusal() {
    REFUSALS.fetch_add(1, Ordering::Relaxed);
    REFUSED_AT.store(FRAME.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
    TRIM.store(true, Ordering::Relaxed);
    let mut guard = lock();
    if let Some(budget) = guard.as_mut() {
        if budget.learned
            && let Source::Allocator(device) = &budget.source
            && let Some(report) = device.generate_allocator_report()
        {
            budget.cap = Some(report.total_allocated_bytes.max(LEARN_FLOOR));
        }
        budget.last = None;
        return;
    }
    let learned = UNMEASURED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .and_then(|(device, rays)| learned_budget(device, *rays));
    if let Some(budget) = learned {
        info!(
            target: "video_memory",
            "the driver refused an allocation with {} MiB in use, so that is the video memory budget from now on",
            budget.cap.unwrap_or(0) / MIB
        );
        *guard = Some(budget);
        bevy::render::texture::set_texture_room(Some(room));
    }
}

/// The main world's frame of the last refusal, or 0 when there was none.
pub fn last_refusal_frame() -> u64 {
    REFUSED_AT.load(Ordering::Relaxed)
}

/// The main world's frame, as `track` counts it.
pub fn frame() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Whether this run has a video memory budget to keep to. Without one, the
/// streaming caches keep their own byte limits, as before.
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// The pressure as `track` last worked it out.
pub fn pressure() -> Pressure {
    Pressure::from_u8(PRESSURE.load(Ordering::Relaxed))
}

/// The bytes left under the usable limit, as `track` last worked it out,
/// with the images that wait for the renderer counted as used.
pub fn headroom() -> u64 {
    HEADROOM.load(Ordering::Relaxed)
}

/// The usable limit in bytes: the budget less the reserve. `None` without a
/// budget.
pub fn usable_limit() -> Option<u64> {
    active().then(|| USABLE.load(Ordering::Relaxed))
}

/// Whether background staging may add a texture of `bytes`: the pressure is
/// `Normal`, and the texture leaves at least the margin of `Tight` free. A
/// run without a budget always may.
pub fn can_stage_texture(bytes: u64) -> bool {
    if !active() {
        return true;
    }
    let (enter, _) = margins(USABLE.load(Ordering::Relaxed));
    pressure() == Pressure::Normal && headroom() >= bytes.saturating_add(enter)
}

/// Notes the bytes of the textures in the dormant pool, for `fits_hidden`.
pub fn note_dormant(bytes: usize) {
    DORMANT.store(bytes as u64, Ordering::Relaxed);
}

/// Whether the scene of a cell that nobody sees may take `bytes` on the
/// graphics card: the pressure is `Normal`, and the scene leaves at least the
/// room at which the pressure goes back to `Normal`. The dormant textures
/// count as room, because they are dropped first when memory runs short. A run
/// without a budget looks only at the pressure.
pub fn fits_hidden(bytes: u64) -> bool {
    let room = || headroom().saturating_add(DORMANT.load(Ordering::Relaxed));
    let fits = |usable| room() >= bytes.saturating_add(margins(usable).1);
    pressure() == Pressure::Normal && usable_limit().is_none_or(fits)
}

/// The bytes the dormant texture pool may keep, out of the `wanted` bytes
/// its tier allows: half the room left under `Normal`, and nothing under
/// any pressure. A run without a budget keeps `wanted`.
pub fn dormant_allowance(wanted: usize) -> usize {
    if !active() {
        return wanted;
    }
    if pressure() != Pressure::Normal {
        return 0;
    }
    wanted.min(usize::try_from(headroom() / 2).unwrap_or(usize::MAX))
}

/// Notes an image the main world added, so that its bytes count as used
/// until the renderer makes its texture.
pub fn note_pending(id: AssetId<Image>, bytes: usize) {
    if let Some(budget) = lock().as_mut() {
        budget.pending.insert(id, (bytes as u64, Instant::now()));
    }
}

/// Notes the image `id` as waiting for the renderer (`note_pending`) when
/// the renderer has not taken its data yet. An image the main world keeps
/// its pixels of is not counted, as its data stays after its texture is made.
pub fn note_pending_image(images: &Assets<Image>, id: AssetId<Image>) {
    let Some(image) = images.get(id) else {
        return;
    };
    let Some(data) = image.data.as_ref() else {
        return;
    };
    if !image
        .asset_usage
        .contains(bevy::asset::RenderAssetUsages::MAIN_WORLD)
    {
        note_pending(id, data.len());
    }
}

/// Whether a texture did not fit or the driver refused an allocation since
/// the last call. The main world then frees what it can at once.
pub fn take_trim_request() -> bool {
    TRIM.swap(false, Ordering::Relaxed)
}

/// The textures the renderer reduced since the last call.
pub fn take_reduced() -> Vec<Reduced> {
    std::mem::take(&mut *REDUCED.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Asks to be told (`take_made`) when the renderer has made the next
/// texture of the image `id`, after the main world replaced the image.
pub fn watch_made(id: AssetId<Image>) {
    let mut remade = remade();
    if !remade.watched.contains(&id) {
        remade.watched.push(id);
    }
}

/// Replaces the image that `handle` names for every area, such as the
/// ground's surfaces. A material that was prepared before still samples the
/// old texture, so the materials that bind it are prepared again once the
/// renderer has made the new one (`watch_made`).
pub fn replace_shared(images: &mut Assets<Image>, handle: &Handle<Image>, image: Image) {
    let _ = images.insert(handle, image);
    watch_made(handle.id());
}

/// The watched images (`watch_made`) that the renderer made a new texture
/// for since the last call. An image for which `exists` returns false stops
/// being watched, so that an image removed before its texture was made does
/// not stay on the list.
pub fn take_made(exists: impl Fn(AssetId<Image>) -> bool) -> Vec<AssetId<Image>> {
    let mut remade = remade();
    remade.watched.retain(|id| exists(*id));
    std::mem::take(&mut remade.made)
}

/// Counts cells and caches freed because of the pressure.
pub fn note_eviction() {
    EVICTIONS.fetch_add(1, Ordering::Relaxed);
}

/// Counts a reduced texture made again at a larger size.
pub fn note_promoted() {
    PROMOTED.fetch_add(1, Ordering::Relaxed);
}

/// How long an image may wait for the renderer before its bytes stop
/// counting. An image that is never prepared, such as one removed before
/// the render world saw it, would otherwise count for ever.
const PENDING_FOR: Duration = Duration::from_secs(5);

/// Works out this frame's pressure from the budget (read at most every
/// `READ_EVERY`), the textures made since, and the images that wait for the
/// renderer. Runs once a frame in the main world, first thing.
pub fn track(images: Option<Res<Assets<Image>>>, mut facts: Option<ResMut<console::DumpFacts>>) {
    let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
    let refused_at = REFUSED_AT.load(Ordering::Relaxed);
    let refused = refused_at > 0 && frame < refused_at + EMERGENCY_FRAMES;
    let previous = pressure();
    let mut guard = lock();
    let Some(budget) = guard.as_mut() else {
        drop(guard);
        let next = if refused {
            Pressure::Emergency
        } else {
            Pressure::Normal
        };
        PRESSURE.store(next as u8, Ordering::Relaxed);
        return;
    };
    budget.pending.retain(|id, (_, at)| {
        at.elapsed() < PENDING_FOR && images.as_ref().is_none_or(|images| images.contains(*id))
    });
    let pending: u64 = budget.pending.values().map(|(bytes, _)| bytes).sum();
    let Some(reading) = budget.reading() else {
        ACTIVE.store(false, Ordering::Relaxed);
        return;
    };
    let usable = budget.usable(reading);
    let used = reading.used + budget.since + pending;
    let headroom = usable.saturating_sub(used);
    let next = next_pressure(previous, headroom, usable, refused);
    ACTIVE.store(true, Ordering::Relaxed);
    USABLE.store(usable, Ordering::Relaxed);
    HEADROOM.store(headroom, Ordering::Relaxed);
    RESERVE.store(reading.budget - usable, Ordering::Relaxed);
    PRESSURE.store(next as u8, Ordering::Relaxed);
    drop(guard);
    if next != previous {
        info!(
            target: "video_memory",
            "video memory pressure {} -> {}: {} MiB used of a usable {} MiB ({} MiB waiting for the renderer)",
            previous.name(),
            next.name(),
            used / MIB,
            usable / MIB,
            pending / MIB,
        );
    }
    trace(reading, used);
    if let Some(facts) = facts.as_deref_mut().filter(|facts| facts.wanted()) {
        facts
            .0
            .insert("video_memory".into(), facts_json(reading, used));
    }
}

/// The variable that turns on one log line a second with the budget, the
/// use, the reserve and the pressure, for charts of a run.
const TRACE_VAR: &str = "KJK_VIDEO_MEMORY_TRACE";

/// Logs the budget, the use, the reserve and the pressure under the target
/// `video_memory_trace`, at most once a second, when `KJK_VIDEO_MEMORY_TRACE`
/// is set.
fn trace(reading: Reading, used: u64) {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os(TRACE_VAR).is_some());
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if !*ON {
        return;
    }
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if last.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
        return;
    }
    *last = Some(Instant::now());
    info!(
        target: "video_memory_trace",
        "budget_mib={} driver_used_mib={} used_mib={} reserve_mib={} headroom_mib={} pressure={} \
         reduced={} promoted={} refusals={} evictions={}",
        reading.budget / MIB,
        reading.used / MIB,
        used / MIB,
        RESERVE.load(Ordering::Relaxed) / MIB,
        headroom() / MIB,
        pressure().name(),
        bevy::render::texture::textures_reduced(),
        PROMOTED.load(Ordering::Relaxed),
        REFUSALS.load(Ordering::Relaxed),
        EVICTIONS.load(Ordering::Relaxed),
    );
}

fn facts_json(reading: Reading, used: u64) -> serde_json::Value {
    serde_json::json!({
        "budget_mib": reading.budget / MIB,
        "driver_used_mib": reading.used / MIB,
        "used_mib": used / MIB,
        "reserve_mib": RESERVE.load(Ordering::Relaxed) / MIB,
        "headroom_mib": headroom() / MIB,
        "pressure": pressure().name(),
        "refusals_caught": REFUSALS.load(Ordering::Relaxed),
        "textures_reduced": bevy::render::texture::textures_reduced(),
        "textures_promoted": PROMOTED.load(Ordering::Relaxed),
        "evictions": EVICTIONS.load(Ordering::Relaxed),
    })
}

/// The budget and the memory in use, in MiB, as last read. `None` when the
/// card reports no budget.
pub fn latest() -> Option<(u64, u64)> {
    let reading = lock().as_ref()?.last?;
    Some((reading.budget / MIB, reading.used / MIB))
}

/// The reserve in MiB, as last worked out (0 without a budget).
pub fn reserve_mib() -> u64 {
    RESERVE.load(Ordering::Relaxed) / MIB
}

/// The driver refusals caught since the program started.
pub fn refusals_caught() -> u64 {
    REFUSALS.load(Ordering::Relaxed)
}

/// The textures made larger again since the program started.
pub fn textures_promoted() -> u64 {
    PROMOTED.load(Ordering::Relaxed)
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

/// The cap that `KJK_VIDEO_MEMORY_MIB` sets, in bytes. It needs no render
/// device, so the shadow atlas can read it before the device is made.
pub fn cap_bytes() -> Option<u64> {
    let mib: u64 = std::env::var(CAP_VAR).ok()?.trim().parse().ok()?;
    (mib > 0).then(|| mib * MIB)
}

/// The size in bytes of a discrete card's memory, capped by
/// `KJK_VIDEO_MEMORY_MIB`. It is read from the largest device-local heap
/// that Vulkan reports, which every Vulkan driver does, and otherwise from
/// DXGI on Windows or from the kernel on Linux with an AMD card
/// (`shadows::detected_dedicated_vram_bytes_for`). `None` for a GPU that
/// shares the system's memory, and for a discrete card whose size reads
/// nowhere and no cap is set.
pub fn dedicated_vram_bytes(
    device: Option<&wgpu::Device>,
    info: &wgpu::AdapterInfo,
) -> Option<u64> {
    if info.device_type != wgpu::DeviceType::DiscreteGpu {
        return None;
    }
    #[cfg(any(windows, target_os = "linux"))]
    let heap = device.and_then(vulkan_heap_size);
    #[cfg(not(any(windows, target_os = "linux")))]
    let heap: Option<u64> = {
        let _ = device;
        None
    };
    let found = heap
        .or_else(|| crate::shadows::detected_dedicated_vram_bytes_for(info.vendor, info.device));
    match cap_bytes() {
        Some(cap) => Some(found.map_or(cap, |size| size.min(cap))),
        None => found,
    }
}

/// The size of the largest device-local heap of a Vulkan render device.
#[cfg(any(windows, target_os = "linux"))]
fn vulkan_heap_size(device: &wgpu::Device) -> Option<u64> {
    // SAFETY: the raw handles are used only within this call, while
    // `device` keeps them alive.
    let hal = unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }?;
    let shared = hal.shared_instance();
    // SAFETY: the physical device belongs to the instance, and the call is
    // core Vulkan 1.0.
    let memory = unsafe {
        shared
            .raw_instance()
            .get_physical_device_memory_properties(hal.raw_physical_device())
    };
    memory
        .memory_heaps_as_slice()
        .iter()
        .filter(|heap| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
        .map(|heap| heap.size)
        .max()
}

/// The budget and the memory in use of the largest device-local heap, as
/// Vulkan's memory budget extension reports them.
#[cfg(any(windows, target_os = "linux"))]
fn vulkan_budget(instance: &ash::Instance, physical: vk::PhysicalDevice) -> Option<(u64, u64)> {
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
    // SAFETY: the instance and the physical device belong to the render
    // device that `Source::Vulkan` keeps, and the instance's API version is
    // 1.1 or later (`vulkan_source`), so the call is loaded.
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
    // SAFETY: the raw handles are used only while `Source::Vulkan` keeps a
    // clone of `device`, which it does for the rest of the run.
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
        _device: device.clone(),
        instance: Box::new(shared.raw_instance().clone()),
        physical: hal.raw_physical_device(),
    })
}

/// Where this run reads the budget from, if anywhere. A device that shares
/// the system's memory reports no budget of its own, and some of their
/// drivers, such as lavapipe, count the whole system's memory as in use. A
/// capped run on such a device counts only what wgpu has allocated.
fn source(device: &wgpu::Device, info: &wgpu::AdapterInfo, capped: bool) -> Option<Source> {
    let allocator = || capped.then(|| Source::Allocator(device.clone()));
    if info.device_type != wgpu::DeviceType::DiscreteGpu {
        return allocator();
    }
    #[cfg(any(windows, target_os = "linux"))]
    let reported = vulkan_source(device);
    // macOS reports no Vulkan or DXGI budget for a discrete card either.
    #[cfg(not(any(windows, target_os = "linux")))]
    let reported: Option<Source> = None;
    #[cfg(windows)]
    let reported = reported.or_else(|| {
        crate::report_perf::video_memory(info.vendor, info.device)
            .and_then(|memory| memory.budget)
            .filter(|&(budget, _)| budget > 0)
            .map(|_| Source::Dxgi {
                vendor: info.vendor,
                device: info.device,
            })
    });
    reported.or_else(allocator)
}

/// The hooks the renderer calls for every texture made from an image.
const TEXTURE_EVENTS: bevy::render::texture::TextureEvents =
    bevy::render::texture::TextureEvents { made, not_fitted };

/// Reads the card's budget once the render device is made, and gives the
/// renderer its checks.
fn start(device: Res<RenderDevice>, info: Res<RenderAdapterInfo>) {
    bevy::render::renderer::set_allocation_refused(Some(record_refusal));
    bevy::render::texture::set_texture_events(Some(TEXTURE_EVENTS));
    let rays = device
        .features()
        .contains(crate::render_options::RAY_FEATURES);
    let device = device.wgpu_device().clone();
    let cap = cap_bytes();
    let Some(source) = source(&device, &info, cap.is_some()) else {
        info!(
            target: "video_memory",
            "{} reports no video memory budget, so only its driver decides whether a texture fits until it first refuses one",
            info.name
        );
        bevy::render::texture::set_texture_room(None);
        *UNMEASURED.lock().unwrap_or_else(PoisonError::into_inner) = Some((device, rays));
        return;
    };
    let mut budget = Budget {
        source,
        cap,
        rays,
        learned: false,
        last: None,
        since: 0,
        pending: HashMap::new(),
    };
    match budget.reading() {
        Some(reading) => info!(
            target: "video_memory",
            "{}: a video memory budget of {} MiB{}, {} MiB in use, and {} MiB kept free{}",
            info.name,
            reading.budget / MIB,
            if cap.is_some() { format!(" (capped by {CAP_VAR})") } else { String::new() },
            reading.used / MIB,
            reserve(reading.budget, rays) / MIB,
            if rays { " for ray tracing and buffers" } else { " for buffers" },
        ),
        None => info!(
            target: "video_memory",
            "{}: the video memory budget did not read, so only the driver decides whether a texture fits",
            info.name
        ),
    }
    *lock() = Some(budget);
    bevy::render::texture::set_texture_room(Some(room));
}

/// The frames between two tries to make the spare buffer again when the
/// driver refused it.
const SPARE_EVERY: u32 = 60;

/// Keeps the renderer's spare buffer (`RenderDevice::keep_spare`) while the
/// pressure is normal. A buffer the driver refused frees it, and it is made
/// again once the main world has freed memory. When the driver refuses the
/// spare buffer too, the next try waits `SPARE_EVERY` frames.
fn keep_spare(device: Res<RenderDevice>, mut wait: Local<u32>) {
    if *wait > 0 {
        *wait -= 1;
        return;
    }
    if pressure() != Pressure::Normal || bevy::render::renderer::has_spare() {
        return;
    }
    device.keep_spare();
    if !bevy::render::renderer::has_spare() {
        *wait = SPARE_EVERY;
    }
}

/// Makes this module the video memory authority: the renderer's checks
/// (`start`), the spare buffer (`keep_spare`) and the main world's pressure
/// (`track`).
pub struct VideoMemoryPlugin;

impl Plugin for VideoMemoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(First, track);
    }

    fn finish(&self, app: &mut App) {
        if let Some(render_app) = app.get_sub_app_mut(bevy::render::RenderApp) {
            render_app
                .add_systems(bevy::render::RenderStartup, start)
                .add_systems(
                    bevy::render::Render,
                    keep_spare.in_set(bevy::render::RenderSystems::Cleanup),
                );
        }
    }
}

/// Puts a fixed budget of `budget` bytes in place for a probe, with `rays`
/// for the reserve, until the guard is dropped. `set_test_used` sets the
/// use, and `track` works out the pressure from both.
#[cfg(feature = "probes")]
pub fn install_test_budget(budget: u64, rays: bool) -> TestBudget {
    // A refusal that an earlier probe caught would make this one start in
    // an emergency.
    REFUSED_AT.store(0, Ordering::Relaxed);
    TRIM.store(false, Ordering::Relaxed);
    let kept = lock().replace(Budget {
        source: Source::Fixed(budget),
        cap: None,
        rays,
        learned: false,
        last: None,
        since: 0,
        pending: HashMap::new(),
    });
    TestBudget { kept }
}

/// Sets the use that a test budget reports, and reads it at the next ask.
#[cfg(feature = "probes")]
pub fn set_test_used(used: u64) {
    TEST_USED.store(used, Ordering::Relaxed);
    if let Some(budget) = lock().as_mut() {
        budget.last = None;
    }
}

/// Puts the budget that was in place before `install_test_budget` back.
#[cfg(feature = "probes")]
pub struct TestBudget {
    kept: Option<Budget>,
}

#[cfg(feature = "probes")]
impl Drop for TestBudget {
    fn drop(&mut self) {
        *lock() = self.kept.take();
        for flag in [&ACTIVE, &TRIM] {
            flag.store(false, Ordering::Relaxed);
        }
        PRESSURE.store(Pressure::Normal as u8, Ordering::Relaxed);
        HEADROOM.store(u64::MAX, Ordering::Relaxed);
        USABLE.store(u64::MAX, Ordering::Relaxed);
        DORMANT.store(0, Ordering::Relaxed);
        REFUSED_AT.store(0, Ordering::Relaxed);
        take_reduced();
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

/// The probes of the one video memory authority (`kjk sim probes --only
/// "video memory authority"`). The reserve follows the budget, the pressure
/// rises and falls with the room left, staging and the dormant pool stop
/// under pressure, a refused buffer is caught, and the render error handler
/// forgives a short run of out-of-memory errors. The renderer's part of the
/// group is `game_render::vram_pressure::probes`.
#[cfg(feature = "probes")]
pub fn authority_probes() -> sim::probe::Checks {
    vec![
        ("the reserve follows the budget", reserve_probe()),
        (
            "the pressure rises and falls with the room",
            pressure_probe(),
        ),
        (
            "pressure stops staging and the dormant pool",
            allowance_probe(),
        ),
        ("a refused buffer is caught", refused_buffer_probe()),
        (
            "a refused buffer vector keeps its whole size",
            grown_buffer_probe(),
        ),
        (
            "a refused buffer takes the spare buffer's memory",
            spare_probe(),
        ),
        ("a short run of refusals is forgiven", forgive_probe()),
        (
            "a refusal sets a budget on a card without one",
            learned_probe(),
        ),
    ]
}

/// On a card that reports no budget, wgpu allocates five buffers of 128 MiB,
/// and the driver then refuses an allocation. The refusal sets a budget of
/// what wgpu had allocated, at least 640 MiB. A texture of 1 MiB then no
/// longer fits, because the reserve is taken off the budget and the five
/// buffers already use more than the rest.
#[cfg(feature = "probes")]
fn learned_probe() -> Result<String, String> {
    ProbeDevice::with(None, |probe| {
        let buffers: Vec<wgpu::Buffer> = (0..5)
            .map(|_| {
                probe.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("learned budget probe"),
                    size: 128 * MIB,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                })
            })
            .collect();
        if probe.device.generate_allocator_report().is_none() {
            return Ok(format!(
                "{}: wgpu keeps no count of its allocations on this backend, so no budget is learned",
                probe.name
            ));
        }
        let kept = lock().take();
        let kept_device = UNMEASURED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace((probe.device.clone(), false));
        record_refusal();
        let learned = lock()
            .as_ref()
            .map(|budget| (budget.learned, budget.cap.unwrap_or(0)));
        let fits = room(MIB);
        *lock() = kept;
        *UNMEASURED.lock().unwrap_or_else(PoisonError::into_inner) = kept_device;
        bevy::render::texture::set_texture_room(None);
        REFUSED_AT.store(0, Ordering::Relaxed);
        TRIM.store(false, Ordering::Relaxed);
        drop(buffers);
        sim::probe::check(
            learned.is_some_and(|(learned, cap)| learned && cap >= 640 * MIB) && !fits,
            format!(
                "{}: the budget after a refusal with five 128 MiB buffers is {}, a 1 MiB texture fits {fits}",
                probe.name,
                learned.map_or_else(
                    || "not set".to_string(),
                    |(_, cap)| format!("{} MiB", cap / MIB)
                ),
            ),
        )
    })
}

/// The reserve is 10% of the budget, at least 256 MiB (384 MiB with ray
/// tracing) and at most 768 MiB. A budget under three floors keeps 35% of
/// itself, and at least 64 MiB.
#[cfg(feature = "probes")]
fn reserve_probe() -> Result<String, String> {
    let cases = [
        (8192, false, 768),
        (4096, false, 409),
        (2048, false, 256),
        (2048, true, 384),
        (512, false, 179),
        (128, false, 64),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|&(budget, rays, wanted)| {
            let got = reserve(budget * MIB, rays) / MIB;
            (got != wanted)
                .then(|| format!("{budget} MiB (rays {rays}) kept {got} MiB, wanted {wanted}"))
        })
        .collect();
    sim::probe::check(
        wrong.is_empty(),
        format!("{} budgets checked, wrong ones {wrong:?}", cases.len()),
    )
}

/// Under a usable limit of 4 GiB, 100 MiB of room is tight, room under
/// 256 MiB stays tight, 300 MiB is normal again, no room is critical, and a
/// refusal is an emergency for 16 frames whatever the room.
#[cfg(feature = "probes")]
fn pressure_probe() -> Result<String, String> {
    use Pressure::*;
    let usable = 4096 * MIB;
    let steps = [
        (Normal, 1024, false, Normal),
        (Normal, 100, false, Tight),
        (Tight, 200, false, Tight),
        (Tight, 300, false, Normal),
        (Tight, 0, false, Critical),
        (Normal, 2048, true, Emergency),
    ];
    let wrong: Vec<String> = steps
        .iter()
        .filter_map(|&(before, room, refused, wanted)| {
            let got = next_pressure(before, room * MIB, usable, refused);
            (got != wanted).then(|| {
                format!(
                    "{} with {room} MiB (refused {refused}) went {}, wanted {}",
                    before.name(),
                    got.name(),
                    wanted.name()
                )
            })
        })
        .collect();
    sim::probe::check(
        wrong.is_empty(),
        format!("{} steps checked, wrong ones {wrong:?}", steps.len()),
    )
}

/// Under a test budget of 2 GiB (a usable limit of 1792 MiB), 1000 MiB in
/// use leaves room to stage a 64 MiB texture and lets the dormant pool keep
/// half the room. 1700 MiB in use stops both. A hidden cell must leave 256 MiB
/// of the 792 MiB free, so one of 536 MiB fits and one of 537 MiB does not.
/// With 100 MiB of dormant textures, one of 636 MiB fits. A refusal makes the
/// pressure an emergency.
#[cfg(feature = "probes")]
fn allowance_probe() -> Result<String, String> {
    let _budget = install_test_budget(2048 * MIB, false);
    let mut seen = Vec::new();
    for used in [1000, 1700] {
        set_test_used(used * MIB);
        track(None, None);
        let largest_hidden = [0, 100].map(|dormant| {
            note_dormant((dormant * MIB) as usize);
            (0..2048).rev().find(|&size| fits_hidden(size * MIB))
        });
        seen.push((
            used,
            pressure(),
            can_stage_texture(64 * MIB),
            dormant_allowance(usize::MAX) as u64 / MIB,
            largest_hidden,
        ));
    }
    record_refusal();
    track(None, None);
    let refused = pressure();
    let wanted = [
        (1000, Pressure::Normal, true, 396, [Some(536), Some(636)]),
        (1700, Pressure::Tight, false, 0, [None, None]),
    ];
    sim::probe::check(
        seen == wanted && refused == Pressure::Emergency && usable_limit() == Some(1792 * MIB),
        format!(
            "in use, pressure, may stage, dormant MiB, largest hidden cells: {seen:?} (wanted {wanted:?}), after a \
             refusal {}, usable {:?} MiB",
            refused.name(),
            usable_limit().map(|usable| usable / MIB)
        ),
    )
}

/// A device that refuses allocations past `percent` of the card's budget of
/// `budget` bytes, with `room` bytes left under that percent.
#[cfg(feature = "probes")]
struct TightDevice {
    probe: ProbeDevice,
    room: u64,
    percent: u8,
    budget: u64,
}

/// What `tight_device` found: a device, or a note on why this machine
/// cannot make one.
#[cfg(feature = "probes")]
enum Tight {
    Device(TightDevice),
    Note(String),
}

#[cfg(feature = "probes")]
impl Tight {
    /// The device, or the note that the probe returns as its result.
    fn device(self) -> Result<TightDevice, String> {
        match self {
            Tight::Device(device) => Ok(device),
            Tight::Note(note) => Err(note),
        }
    }
}

/// A device that refuses allocations past a percent of the card's budget,
/// as `refused_probe` makes it, and the room left under that percent. A
/// note is returned instead when this machine cannot make one.
#[cfg(feature = "probes")]
fn tight_device() -> Result<Tight, String> {
    tight_device_with(wgpu::MemoryHints::Performance)
}

/// `tight_device`, with wgpu's memory blocks sized by `memory_hints`.
#[cfg(feature = "probes")]
fn tight_device_with(memory_hints: wgpu::MemoryHints) -> Result<Tight, String> {
    let first = match ProbeDevice::open_with(None, memory_hints.clone()) {
        Ok(first) => first,
        Err(why) => return Ok(Tight::Note(format!("{why}, so there is nothing to see"))),
    };
    let Some((budget, used)) = probe_budget(&first) else {
        return Ok(Tight::Note(format!(
            "{} reports no Vulkan memory budget, so wgpu refuses nothing and there is nothing to see",
            first.name
        )));
    };
    drop(first);
    let percent = ((used + PROBE_HEADROOM) * 100).div_ceil(budget.max(1));
    let Some(percent) = u8::try_from(percent).ok().filter(|percent| *percent <= 100) else {
        return Ok(Tight::Note(format!(
            "{} MiB of a {} MiB budget is in use, so no percent of the budget leaves {} MiB",
            used / MIB,
            budget / MIB,
            PROBE_HEADROOM / MIB
        )));
    };
    let probe = ProbeDevice::open_with(Some(percent), memory_hints)?;
    let (budget, used) = probe_budget(&probe).ok_or("the budget no longer reads")?;
    let room = (budget / 100 * u64::from(percent)).saturating_sub(used);
    Ok(Tight::Device(TightDevice {
        probe,
        room,
        percent,
        budget,
    }))
}

/// On a device that refuses allocations past the room left, a storage
/// buffer of the room plus 64 MiB is refused and returns nothing, a buffer
/// with data of that size too, and a buffer of 1 MiB is made. No error
/// reaches the program, and every refusal is counted.
#[cfg(feature = "probes")]
fn refused_buffer_probe() -> Result<String, String> {
    use bevy::render::render_resource::{BufferDescriptor, BufferInitDescriptor, BufferUsages};
    let TightDevice {
        probe,
        room,
        percent,
        budget,
    } = match tight_device()?.device() {
        Ok(device) => device,
        Err(note) => return Ok(note),
    };
    let device = RenderDevice::new(probe.device.clone());
    let large = room + 64 * MIB;
    if large > probe.device.limits().max_buffer_size {
        return Ok(format!(
            "{}: a buffer of {} MiB is over the largest buffer the card makes, so there is nothing to see",
            probe.name,
            large / MIB
        ));
    }
    let before = REFUSALS.load(Ordering::Relaxed);
    bevy::render::renderer::set_allocation_refused(Some(record_refusal));
    let descriptor = |size| BufferDescriptor {
        label: Some("refused buffer probe"),
        size,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    };
    let refused = device.try_create_buffer(&descriptor(large)).is_none();
    let data = vec![0u8; usize::try_from(large).unwrap_or(usize::MAX)];
    let refused_with_data = device
        .try_create_buffer_with_data(&BufferInitDescriptor {
            label: Some("refused buffer probe"),
            contents: &data,
            usage: BufferUsages::STORAGE,
        })
        .is_none();
    drop(data);
    let small = device.try_create_buffer(&descriptor(MIB)).is_some();
    bevy::render::renderer::set_allocation_refused(None);
    let counted = REFUSALS.load(Ordering::Relaxed) - before;
    let errors = probe
        .errors
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    sim::probe::check(
        refused && refused_with_data && small && counted >= 2 && errors.is_empty(),
        format!(
            "{}: {} MiB of room under {percent}% of a {} MiB budget, a {} MiB buffer refused \
             {refused}, with data refused {refused_with_data}, 1 MiB made {small}, refusals \
             counted {counted}, errors that reached the program {errors:?}",
            probe.name,
            room / MIB,
            budget / MIB,
            large / MIB
        ),
    )
}

/// On a device that refuses allocations past the room left, a buffer vector
/// of 1 MiB grows to the room plus 64 MiB. The driver refuses the larger
/// buffer, and the vector's buffer is still as large as it was asked to be,
/// so that no draw or copy can reach past its end. The refusal reaches the
/// render error handler, as on an unchanged renderer.
///
/// The vector grows with `reserve` alone and never writes its data. A write
/// needs an upload buffer that the CPU can write. wgpu checks that buffer
/// against the card's small heap that the CPU can write (246 MiB on an
/// NVIDIA T4), where the percent leaves almost no room. wgpu then refuses
/// even a 1 MiB upload and loses the device. A buffer made on a lost device
/// has the size it was asked for and no memory, so with a write the probe
/// could not tell a vector that keeps its old buffer from one that grows.
/// The room is read again just before the vector grows, because the memory
/// of the device that `tight_device` opened first may be freed only after it
/// read the room.
#[cfg(feature = "probes")]
fn grown_buffer_probe() -> Result<String, String> {
    use bevy::render::render_resource::{BufferUsages, RawBufferVec};
    let TightDevice { probe, percent, .. } = match tight_device()?.device() {
        Ok(device) => device,
        Err(note) => return Ok(note),
    };
    let device = RenderDevice::new(probe.device.clone());
    let mut vector = RawBufferVec::<u32>::new(BufferUsages::STORAGE);
    vector.reserve((MIB / 4) as usize, &device);
    let first = vector.buffer().map(|buffer| buffer.size());
    let _ = probe.device.poll(wgpu::PollType::wait_indefinitely());
    let (budget, used) = probe_budget(&probe).ok_or("the budget no longer reads")?;
    let room = (budget / 100 * u64::from(percent)).saturating_sub(used);
    // The room need not be a multiple of 4 bytes, so the vector grows to the
    // whole values that fit in `large`.
    let large = room + 64 * MIB;
    let values = large / 4;
    if values * 4 > probe.device.limits().max_buffer_size {
        return Ok(format!(
            "{}: a buffer of {} MiB is over the largest buffer the card makes, so there is nothing to see",
            probe.name,
            large / MIB
        ));
    }
    vector.reserve(values as usize, &device);
    let grown = vector.buffer().map(|buffer| buffer.size());
    drop(vector);
    let _ = probe.device.poll(wgpu::PollType::wait_indefinitely());
    let errors = probe
        .errors
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    // Without the refusal, the probe would not show what a refused vector
    // keeps.
    let refused = errors
        .iter()
        .any(|error| error.starts_with("Out of Memory"));
    sim::probe::check(
        first == Some(MIB) && grown.is_some_and(|size| size >= values * 4) && refused,
        format!(
            "{}: {} MiB of room, a vector's buffer of {:?} MiB grown to {} MiB is {:?} MiB, \
             errors that reached the error handler {errors:?}",
            probe.name,
            room / MIB,
            first.map(|size| size / MIB),
            large / MIB,
            grown.map(|size| size / MIB),
        ),
    )
}

/// On a device that refuses allocations past the room left, with wgpu's
/// memory blocks no larger than 4 MiB, the renderer keeps its spare buffer of
/// 32 MiB. A buffer 16 MiB larger than the room left is then asked for at its
/// whole size. The driver refuses it at first, the spare buffer is freed,
/// and the second try makes the buffer. No error reaches the program.
#[cfg(feature = "probes")]
fn spare_probe() -> Result<String, String> {
    use bevy::render::renderer::{free_spare, has_spare};
    let small_blocks = wgpu::MemoryHints::Manual {
        suballocated_device_memory_block_size: 4 * MIB..4 * MIB,
    };
    let TightDevice { probe, percent, .. } = match tight_device_with(small_blocks)?.device() {
        Ok(device) => device,
        Err(note) => return Ok(note),
    };
    let device = RenderDevice::new(probe.device.clone());
    free_spare();
    let (_, before) = probe_budget(&probe).ok_or("the budget no longer reads")?;
    device.keep_spare();
    let (budget, with_spare) = probe_budget(&probe).ok_or("the budget no longer reads")?;
    if !has_spare() || with_spare < before + 16 * MIB {
        free_spare();
        return Ok(format!(
            "{}: the driver counts {} MiB more in use with the spare buffer, so freeing it shows nothing here",
            probe.name,
            with_spare.saturating_sub(before) / MIB
        ));
    }
    // wgpu refuses an allocation that would take the use to this limit.
    let limit = (budget / 100 * u64::from(percent)).max(with_spare);
    let size = limit - with_spare + 16 * MIB;
    let before_refusals = REFUSALS.load(Ordering::Relaxed);
    bevy::render::renderer::set_allocation_refused(Some(record_refusal));
    let buffer = device.create_buffer_freeing(&wgpu::BufferDescriptor {
        label: Some("spare buffer probe"),
        size,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    });
    bevy::render::renderer::set_allocation_refused(None);
    REFUSED_AT.store(0, Ordering::Relaxed);
    TRIM.store(false, Ordering::Relaxed);
    let refused = REFUSALS.load(Ordering::Relaxed) - before_refusals;
    let spare_left = has_spare();
    drop(buffer);
    let _ = probe.device.poll(wgpu::PollType::wait_indefinitely());
    let errors = probe
        .errors
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    sim::probe::check(
        refused == 1 && !spare_left && errors.is_empty(),
        format!(
            "{}: a {} MiB buffer refused {refused} time(s), spare buffer left {spare_left}, errors \
             that reached the program {errors:?}",
            probe.name,
            size / MIB
        ),
    )
}

/// The render error handler forgives out-of-memory errors in up to 8 frames
/// close together, and counts errors of one frame once. An error every 8th
/// frame still ends the game after the 9th, and an error every 31st frame
/// never does. Each part starts 10000 frames after the last, so that the
/// count is back at 0.
#[cfg(feature = "probes")]
fn forgive_probe() -> Result<String, String> {
    use crate::crash::{OUT_OF_MEMORY_FORGET_EVERY, OUT_OF_MEMORY_FRAMES, forgive_out_of_memory};
    let start = u64::MAX / 2;
    let errors = u64::from(OUT_OF_MEMORY_FRAMES) + 1;
    let every = |part: u64, gap: u64, count: u64| -> Vec<bool> {
        (0..count)
            .map(|error| forgive_out_of_memory(start + part * 10_000 + error * gap))
            .collect()
    };
    let in_a_row = every(0, 1, errors);
    let every_8th = every(1, 8, errors);
    let rare = every(2, OUT_OF_MEMORY_FORGET_EVERY + 1, 4 * errors);
    let same_frame = every(3, 0, 2);
    let forgiven = |run: &[bool]| run.iter().filter(|forgiven| **forgiven).count();
    let ends_after_8 =
        |run: &[bool]| forgiven(run) == OUT_OF_MEMORY_FRAMES as usize && !run[run.len() - 1];
    sim::probe::check(
        ends_after_8(&in_a_row)
            && ends_after_8(&every_8th)
            && forgiven(&rare) == rare.len()
            && forgiven(&same_frame) == 2,
        format!(
            "forgiven: {} of {errors} frames in a row, {} of {errors} errors every 8th frame, {} of \
             {} errors every {} frames, {} of 2 errors in one frame",
            forgiven(&in_a_row),
            forgiven(&every_8th),
            forgiven(&rare),
            rare.len(),
            OUT_OF_MEMORY_FORGET_EVERY + 1,
            forgiven(&same_frame)
        ),
    )
}

/// Why a probe finds no graphics card here, or none when there is one.
#[cfg(feature = "probes")]
pub fn no_card() -> Option<String> {
    ProbeDevice::open(None).err()
}

/// A graphics device for the probes, with the errors it did not catch.
#[cfg(feature = "probes")]
pub(crate) struct ProbeDevice {
    pub(crate) device: wgpu::Device,
    queue: wgpu::Queue,
    pub(crate) name: String,
    errors: std::sync::Arc<Mutex<Vec<String>>>,
}

#[cfg(feature = "probes")]
impl ProbeDevice {
    /// A device on the first Vulkan or Metal graphics card. `refuse_over`
    /// makes wgpu refuse any allocation that would take the program past
    /// that percent of the card's budget, as a card with less memory would.
    fn open(refuse_over: Option<u8>) -> Result<ProbeDevice, String> {
        ProbeDevice::open_with(refuse_over, wgpu::MemoryHints::Performance)
    }

    /// `open`, with wgpu's memory blocks sized by `memory_hints`.
    fn open_with(
        refuse_over: Option<u8>,
        memory_hints: wgpu::MemoryHints,
    ) -> Result<ProbeDevice, String> {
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
                memory_hints,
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
    /// card passes with a note, as there is nothing to make there.
    pub(crate) fn with(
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
const PROBE_HEADROOM: u64 = 512 * MIB;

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
        Source::Vulkan {
            instance, physical, ..
        } => vulkan_budget(&instance, physical),
        _ => None,
    }
}

/// Apple's GPUs report no Vulkan budget.
#[cfg(all(feature = "probes", not(any(windows, target_os = "linux"))))]
fn probe_budget(_probe: &ProbeDevice) -> Option<(u64, u64)> {
    None
}

/// A device is made that refuses any allocation past the smallest percent
/// of the card's budget that leaves `PROBE_HEADROOM` over what the program uses
/// when the probe begins. A texture larger than the room left under that
/// percent is refused by wgpu, as a full card's driver refuses it. The
/// renderer then makes it smaller, and no error reaches the program.
#[cfg(feature = "probes")]
fn refused_probe() -> Result<String, String> {
    let TightDevice {
        probe,
        room,
        percent,
        budget,
    } = match tight_device()?.device() {
        Ok(device) => device,
        Err(note) => return Ok(note),
    };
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
