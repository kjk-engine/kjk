//! Process-wide provenance-keyed texture pool (`AssetTexturePool`), render-side
//! `StreamSlot` identifiers, exact GPU texture byte estimators, and
//! deduplicated `CellVramLedger` for Milestone 2 World Streaming.
//!
//! Design invariants (hardened against `origin/main`):
//! - **Provenance-keyed, never name-only and never bare content-hash:**
//!   `TexturePoolKey` combines the lowercase texture name, VFS
//!   `LocationCacheKey` (texture + TXI), `variant`, flipbook `frame`,
//!   `ImageBuilder` (`Material` vs `Plain` for `Bc1Holes`), `blocks_on_gpu`,
//!   `fitted_side`, `clamp`, and `anisotropy`. This eliminates cross-module
//!   same-name aliasing, Studio `stock::{name}` same-bytes aliasing, and
//!   `Bc1Holes` format aliasing with zero P0 hashing cost.
//! - **Weak live index + bounded dormant LRU:** Active/runtime textures (such
//!   as Peragus creature spawns) are tracked ONLY as weak `AssetId<Image>`
//!   entries so they drop the instant their meshes despawn. Deferred despawn
//!   during `spawn_scene` keeps departing Area A's images alive while Area B
//!   spawns, giving full A->B shared-texture reuse even when `dormant_budget`
//!   is `0` (Potato / low-VRAM / integrated / unified / unknown VRAM).
//! - **No silent fallback poisoning:** 0-pixel fallback images are never
//!   registered in the pool.
//! - **Studio isolation:** Mutating an image via `SharedImages::replace*` or
//!   `AssetEvent::Modified` immediately invalidates its pool entry, and the
//!   pool is bypassed whenever `KeepSceneTexturePixels` is present.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};

use asset_odyssey::texture::{Encoding, TextureIr};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;

use crate::asset_shelf::Shelf;

/// Render-side monotonic streaming slot identifier, deliberately distinct from
/// `sim_core::CellId` (which is persistent game-state identity across saves).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct StreamSlot(pub u32);

/// Primary active scene's `StreamSlot` (default owner for runtime-spawned
/// entities that do not carry an explicit `RaySlot` / `StreamSlot`).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PrimaryStreamSlot(pub StreamSlot);

/// Allocates monotonically increasing non-zero `StreamSlot` IDs.
#[derive(Resource, Debug)]
pub struct StreamSlotAllocator {
    next: u32,
}

impl Default for StreamSlotAllocator {
    fn default() -> Self {
        Self { next: 1 }
    }
}

impl StreamSlotAllocator {
    pub fn allocate(&mut self) -> StreamSlot {
        let id = self.next.max(1);
        self.next = id.wrapping_add(1).max(1);
        StreamSlot(id)
    }
}

/// Physical source identity of a `TextureIr`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TextureProvenance {
    /// Disk/archive span identity from `vfs::Resolver::texture_cache_key`.
    Vfs {
        tex: vfs::resolver::LocationCacheKey,
        txi: Option<vfs::resolver::LocationCacheKey>,
    },
    /// Explicit synthetic provenance for tests/probes.
    Synthetic(u64),
}

/// Which `scene` upload helper created the `Image`.
/// `Bc1Holes` uploads as `Bc1RgbaUnorm` via `material_image` and as `Rgba8Unorm`
/// (with opaque black holes) via `image`, so the two builders must never alias.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageBuilder {
    Material,
    Plain,
}

/// Complete key uniquely identifying a GPU texture allocation in
/// [`AssetTexturePool`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TexturePoolKey {
    /// Lowercase texture name (prevents Studio `stock::{name}` vs `{name}`
    /// aliasing even when bytes are identical).
    pub name: String,
    pub provenance: TextureProvenance,
    /// `0` for stock texture, `1` for cutout alpha-rescaled mips.
    pub variant: u8,
    /// `0` for base texture, `1..=N` for flipbook frames.
    pub frame: u16,
    pub builder: ImageBuilder,
    pub blocks_on_gpu: bool,
    pub fitted_side: u32,
    /// The size of the texture that the image is made from. One file can be
    /// loaded with its largest mip levels left out, for a body or a weapon at
    /// a lower detail level.
    pub size: (u32, u32),
    pub clamp: bool,
    pub aniso: u16,
}

/// Global mutation queue notified synchronously by `SharedImages::replace*` so
/// `AssetTexturePool` invalidates edited images immediately (even before Bevy's
/// `AssetEvent::Modified` system runs).
static MUTATED_IMAGE_ASSETS: Mutex<Vec<AssetId<Image>>> = Mutex::new(Vec::new());

/// Records that `id` was overwritten in place and must be evicted from
/// [`AssetTexturePool`].
pub fn record_mutated_image_asset(id: AssetId<Image>) {
    MUTATED_IMAGE_ASSETS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(id);
}

/// The most images whose key [`record_unpooled_image`] keeps. One area makes
/// a few hundred, and only the current area's images are ever reduced.
const UNPOOLED_KEPT: usize = 4096;

/// The keys of material images made outside the pool, oldest first.
#[derive(Default)]
struct UnpooledKeys {
    keys: HashMap<AssetId<Image>, TexturePoolKey>,
    order: VecDeque<AssetId<Image>>,
}

static UNPOOLED_KEYS: LazyLock<Mutex<UnpooledKeys>> = LazyLock::new(Mutex::default);

/// Records the key of the material image `id`, which `SharedImages` made or
/// handed out without the pool knowing it. A texture too large to stage is
/// made this way. When the renderer draws such an image smaller, the video
/// memory pressure system needs its key to make it whole again.
pub fn record_unpooled_image(id: AssetId<Image>, key: TexturePoolKey) {
    let mut kept = UNPOOLED_KEYS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if kept.keys.insert(id, key).is_none() {
        kept.order.push_back(id);
    }
    while kept.order.len() > UNPOOLED_KEPT {
        if let Some(oldest) = kept.order.pop_front() {
            kept.keys.remove(&oldest);
        }
    }
}

/// The key of the image `id`: the pool's when the pool knows the image, else
/// the one [`record_unpooled_image`] kept.
pub fn image_key(pool: &AssetTexturePool, id: AssetId<Image>) -> Option<TexturePoolKey> {
    pool.key_of(id).cloned().or_else(|| {
        UNPOOLED_KEYS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys
            .get(&id)
            .cloned()
    })
}

fn drain_mutated_image_assets() -> Vec<AssetId<Image>> {
    let mut guard = MUTATED_IMAGE_ASSETS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.is_empty() {
        Vec::new()
    } else {
        std::mem::take(&mut *guard)
    }
}

/// Returns `true` when `texture` has real pixel data (i.e. will NOT hit the
/// 1x1 black fallback branch in `scene::upload`).
pub fn texture_ir_has_pixels(texture: &TextureIr) -> bool {
    if texture.width == 0 || texture.height == 0 {
        return false;
    }
    if texture.faces.len() == 6 {
        texture.faces.iter().all(|f| !f.is_empty())
    } else {
        !texture.mips.is_empty() && !texture.mips[0].is_empty()
    }
}

/// Computes exact GPU texture byte size from `width`, `height`, `layers`,
/// `mip_level_count`, and `TextureFormat`.
pub fn descriptor_vram_bytes(
    width: u32,
    height: u32,
    layers: u32,
    mip_levels: u32,
    format: TextureFormat,
) -> usize {
    let layers = layers.max(1) as usize;
    let mips = mip_levels.max(1);
    let mut w = width.max(1);
    let mut h = height.max(1);
    let mut per_layer: usize = 0;

    enum Layout {
        Block4x4(usize),
        Pixel(usize),
    }

    let layout = match format {
        TextureFormat::Bc1RgbaUnorm
        | TextureFormat::Bc1RgbaUnormSrgb
        | TextureFormat::Bc4RUnorm
        | TextureFormat::Bc4RSnorm => Layout::Block4x4(8),
        TextureFormat::Bc2RgbaUnorm
        | TextureFormat::Bc2RgbaUnormSrgb
        | TextureFormat::Bc3RgbaUnorm
        | TextureFormat::Bc3RgbaUnormSrgb
        | TextureFormat::Bc5RgUnorm
        | TextureFormat::Bc5RgSnorm
        | TextureFormat::Bc6hRgbUfloat
        | TextureFormat::Bc6hRgbFloat
        | TextureFormat::Bc7RgbaUnorm
        | TextureFormat::Bc7RgbaUnormSrgb => Layout::Block4x4(16),
        TextureFormat::R8Unorm
        | TextureFormat::R8Snorm
        | TextureFormat::R8Uint
        | TextureFormat::R8Sint => Layout::Pixel(1),
        TextureFormat::Rg8Unorm
        | TextureFormat::Rg8Snorm
        | TextureFormat::Rg8Uint
        | TextureFormat::Rg8Sint
        | TextureFormat::R16Float
        | TextureFormat::R16Unorm
        | TextureFormat::R16Snorm
        | TextureFormat::R16Uint
        | TextureFormat::R16Sint
        | TextureFormat::Depth16Unorm => Layout::Pixel(2),
        TextureFormat::Rgba16Float
        | TextureFormat::Rgba16Unorm
        | TextureFormat::Rgba16Snorm
        | TextureFormat::Rgba16Uint
        | TextureFormat::Rgba16Sint
        | TextureFormat::Rg32Float
        | TextureFormat::Rg32Uint
        | TextureFormat::Rg32Sint => Layout::Pixel(8),
        TextureFormat::Rgba32Float | TextureFormat::Rgba32Uint | TextureFormat::Rgba32Sint => {
            Layout::Pixel(16)
        }
        _ => Layout::Pixel(4),
    };

    for _ in 0..mips {
        let level_bytes = match layout {
            Layout::Block4x4(block_bytes) => {
                let bx = (w as usize).div_ceil(4);
                let by = (h as usize).div_ceil(4);
                bx.saturating_mul(by).saturating_mul(block_bytes)
            }
            Layout::Pixel(bpp) => (w as usize).saturating_mul(h as usize).saturating_mul(bpp),
        };
        per_layer = per_layer.saturating_add(level_bytes);
        w = (w >> 1).max(1);
        h = (h >> 1).max(1);
    }

    per_layer.saturating_mul(layers)
}

/// Exact GPU texture byte size of a Bevy [`Image`], computed from its
/// `texture_descriptor` so it remains accurate even after Bevy strips
/// `image.data` under `RenderAssetUsages::RENDER_WORLD`.
pub fn image_vram_bytes(image: &Image) -> usize {
    let desc = &image.texture_descriptor;
    descriptor_vram_bytes(
        desc.size.width,
        desc.size.height,
        desc.size.depth_or_array_layers,
        desc.mip_level_count,
        desc.format,
    )
}

/// Predicts the exact GPU byte size that `scene::material_image` or
/// `scene::image` will allocate for `texture` given `blocks_on_gpu` and
/// `max_side`.
pub fn texture_ir_gpu_bytes(
    texture: &TextureIr,
    builder: ImageBuilder,
    blocks_on_gpu: bool,
    max_side: u32,
) -> usize {
    if !texture_ir_has_pixels(texture) {
        return 4;
    }
    let mut w = texture.width;
    let mut h = texture.height;
    let mut mips = texture.mips.len().max(1) as u32;
    let max_side = max_side.max(1);
    while w > max_side || h > max_side {
        if mips > 1 {
            w = (w >> 1).max(1);
            h = (h >> 1).max(1);
            mips -= 1;
        } else {
            // `TextureIr::within` decodes and downscales to fit `max_side`.
            let scale = (w.max(h) as f64) / (max_side as f64);
            w = ((w as f64 / scale).floor() as u32).max(1);
            h = ((h as f64 / scale).floor() as u32).max(1);
            break;
        }
    }
    let decoded_to_rgba8 = (builder == ImageBuilder::Plain
        && texture.encoding == Encoding::Bc1Holes)
        || (!matches!(texture.encoding, Encoding::Rgba8 | Encoding::Rgba16Float) && !blocks_on_gpu)
        || ((texture.width > max_side || texture.height > max_side) && texture.mips.len() <= 1);
    let format = if decoded_to_rgba8 {
        TextureFormat::Rgba8Unorm
    } else {
        match texture.encoding {
            Encoding::Rgba8 => TextureFormat::Rgba8Unorm,
            Encoding::Rgba16Float => TextureFormat::Rgba16Float,
            Encoding::Bc1 | Encoding::Bc1Holes => TextureFormat::Bc1RgbaUnorm,
            Encoding::Bc3 => TextureFormat::Bc3RgbaUnorm,
            Encoding::Bc5 => TextureFormat::Bc5RgUnorm,
            Encoding::Bc7 => TextureFormat::Bc7RgbaUnorm,
        }
    };
    let layers = if texture.faces.len() == 6 { 6 } else { 1 };
    descriptor_vram_bytes(w, h, layers, mips, format)
}

/// Estimates vertex + index buffer bytes for a Bevy [`Mesh`] (advisory: Bevy's
/// `MeshAllocator` keeps slab buffers allocated when individual meshes drop).
pub fn mesh_vram_bytes(mesh: &Mesh) -> usize {
    let mut bytes = 0usize;
    for (_, values) in mesh.attributes() {
        bytes = bytes.saturating_add(values.get_bytes().len());
    }
    if let Some(indices) = mesh.indices() {
        bytes = bytes.saturating_add(match indices {
            bevy::mesh::Indices::U16(v) => v.len().saturating_mul(2),
            bevy::mesh::Indices::U32(v) => v.len().saturating_mul(4),
        });
    }
    bytes
}

struct DormantEntry {
    handle: Handle<Image>,
    bytes: usize,
    seq: u64,
}

/// Process-wide texture pool:
/// - **Weak live index** (`live`) for zero-cost deduplication across active
///   transitions (including Potato PCs with 0 dormant budget, and zero strong
///   pinning of runtime Peragus creature spawns).
/// - **Bounded dormant LRU** (`dormant`) holding strong handles ONLY for
///   departing static scene textures when `effective_dormant_pool_bytes > 0`.
#[derive(Resource)]
pub struct AssetTexturePool {
    live: HashMap<TexturePoolKey, (AssetId<Image>, usize)>,
    by_asset: HashMap<AssetId<Image>, TexturePoolKey>,
    dormant: HashMap<TexturePoolKey, DormantEntry>,
    dormant_order: BTreeMap<u64, TexturePoolKey>,
    dormant_bytes: usize,
    next_seq: u64,
    forget_generation: u64,
    /// See [`AssetTexturePool::aside`].
    is_aside: bool,
    pub hits: u64,
    pub live_hits: u64,
    pub dormant_hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub invalidations: u64,
    pub bypassed: u64,
}

impl Default for AssetTexturePool {
    fn default() -> Self {
        Self {
            live: HashMap::new(),
            by_asset: HashMap::new(),
            dormant: HashMap::new(),
            dormant_order: BTreeMap::new(),
            dormant_bytes: 0,
            next_seq: 0,
            forget_generation: crate::viewer::forget_generation(),
            is_aside: false,
            hits: 0,
            live_hits: 0,
            dormant_hits: 0,
            misses: 0,
            evictions: 0,
            invalidations: 0,
            bypassed: 0,
        }
    }
}

impl AssetTexturePool {
    /// A pool for a scene that is made on another thread. It knows only the
    /// images that are registered with it. It leaves the images that were changed
    /// in place to the game's own pool, which has to hear of each of them.
    pub fn aside() -> AssetTexturePool {
        AssetTexturePool {
            is_aside: true,
            ..Default::default()
        }
    }

    /// Takes the images that were made with a pool of [`AssetTexturePool::aside`].
    /// They are not taken when the game's files changed since that pool was made.
    pub fn take_aside(&mut self, aside: AssetTexturePool) {
        self.drain_mutations();
        if aside.forget_generation != self.forget_generation {
            return;
        }
        for (key, (id, bytes)) in aside.live {
            if self.key_of(id).is_none() {
                self.register_live(key, id, bytes);
            }
        }
    }

    /// Applies any pending in-place mutation invalidations recorded by
    /// `SharedImages::replace*` and flushes the pool if `viewer::forget_all()`
    /// advanced `forget_generation` (e.g. archive replaced in place).
    pub fn drain_mutations(&mut self) {
        if self.is_aside {
            return;
        }
        let cur_gen = crate::viewer::forget_generation();
        if cur_gen != self.forget_generation {
            self.forget_generation = cur_gen;
            self.evict_all_dormant();
            self.live.clear();
            self.by_asset.clear();
            self.invalidations += 1;
        }
        for id in drain_mutated_image_assets() {
            self.invalidate_asset(id);
        }
    }

    /// Looks up `key` in the dormant LRU (promoting it) or in the weak live
    /// index (upgrading via `Assets<Image>::get_strong_handle`).
    pub fn lookup(
        &mut self,
        key: &TexturePoolKey,
        images: &mut dyn Shelf<Image>,
    ) -> Option<(Handle<Image>, usize)> {
        self.drain_mutations();
        if let Some(entry) = self.dormant.remove(key) {
            self.dormant_order.remove(&entry.seq);
            self.dormant_bytes = self.dormant_bytes.saturating_sub(entry.bytes);
            let id = entry.handle.id();
            if let Some((old_id, _)) = self.live.insert(key.clone(), (id, entry.bytes))
                && old_id != id
            {
                self.by_asset.remove(&old_id);
            }
            self.by_asset.insert(id, key.clone());
            self.hits += 1;
            self.dormant_hits += 1;
            return Some((entry.handle, entry.bytes));
        }
        if let Some(&(id, bytes)) = self.live.get(key) {
            if let Some(handle) = images.handle_of(id) {
                self.hits += 1;
                self.live_hits += 1;
                return Some((handle, bytes));
            }
            // The GPU asset has been freed; clean up stale weak entry.
            self.live.remove(key);
            self.by_asset.remove(&id);
        }
        None
    }

    /// Registers a freshly uploaded real-pixel image in the weak live index.
    /// Callers MUST NOT register fallback 1x1 black images.
    pub fn register_live(&mut self, key: TexturePoolKey, id: AssetId<Image>, bytes: usize) {
        self.drain_mutations();
        if let Some((old_id, _)) = self.live.insert(key.clone(), (id, bytes))
            && old_id != id
        {
            self.by_asset.remove(&old_id);
        }
        self.by_asset.insert(id, key);
        self.misses += 1;
    }

    /// The key of the image `id`, when the pool knows it.
    pub fn key_of(&self, id: AssetId<Image>) -> Option<&TexturePoolKey> {
        self.by_asset.get(&id)
    }

    /// Removes any pool entry referencing `id` (called on `AssetEvent::Modified`
    /// or `SharedImages::replace*` so Studio edits never poison the pool).
    pub fn invalidate_asset(&mut self, id: AssetId<Image>) -> bool {
        let Some(key) = self.by_asset.remove(&id) else {
            return false;
        };
        let mut removed = false;
        if self.live.get(&key).is_some_and(|(lid, _)| *lid == id) {
            self.live.remove(&key);
            removed = true;
        }
        if let Some(entry) = self.dormant.get(&key)
            && entry.handle.id() == id
            && let Some(entry) = self.dormant.remove(&key)
        {
            self.dormant_order.remove(&entry.seq);
            self.dormant_bytes = self.dormant_bytes.saturating_sub(entry.bytes);
            removed = true;
        }
        if removed {
            self.invalidations += 1;
        }
        removed
    }

    /// Offers departing static scene textures to the bounded dormant LRU for
    /// fast A -> B -> A revisit reuse. When `dormant_budget == 0` or
    /// `!has_memory_headroom` (Potato / low-VRAM / integrated / low RAM), all
    /// offered handles are dropped immediately and any existing dormant entries
    /// are drained.
    pub fn offer_departing_static(
        &mut self,
        offered: Vec<(TexturePoolKey, Handle<Image>, usize)>,
        dormant_budget: usize,
        has_memory_headroom: bool,
    ) {
        self.drain_mutations();
        if dormant_budget == 0 || !has_memory_headroom {
            self.evict_all_dormant();
            drop(offered);
            return;
        }
        for (key, handle, bytes) in offered {
            if bytes == 0 || bytes > dormant_budget {
                continue;
            }
            let id = handle.id();
            if let Some(prev) = self.dormant.remove(&key) {
                self.dormant_order.remove(&prev.seq);
                self.dormant_bytes = self.dormant_bytes.saturating_sub(prev.bytes);
                if prev.handle.id() != id {
                    self.by_asset.remove(&prev.handle.id());
                }
            }
            self.next_seq = self.next_seq.wrapping_add(1);
            let seq = self.next_seq;
            if let Some((old_id, _)) = self.live.insert(key.clone(), (id, bytes))
                && old_id != id
            {
                self.by_asset.remove(&old_id);
            }
            self.by_asset.insert(id, key.clone());
            self.dormant
                .insert(key.clone(), DormantEntry { handle, bytes, seq });
            self.dormant_order.insert(seq, key);
            self.dormant_bytes = self.dormant_bytes.saturating_add(bytes);
        }
        self.evict_dormant_to_budget(dormant_budget);
    }

    /// Evicts oldest dormant handles until `dormant_bytes <= target_bytes`.
    pub fn evict_dormant_to_budget(&mut self, target_bytes: usize) -> usize {
        let mut freed = 0usize;
        while self.dormant_bytes > target_bytes {
            let Some((&seq, _)) = self.dormant_order.iter().next() else {
                break;
            };
            let Some(key) = self.dormant_order.remove(&seq) else {
                break;
            };
            if let Some(entry) = self.dormant.remove(&key) {
                self.dormant_bytes = self.dormant_bytes.saturating_sub(entry.bytes);
                freed = freed.saturating_add(entry.bytes);
                self.evictions += 1;
                // Keep weak entry in `live` until `prune_dead_live` / lookup sees
                // Bevy free it (in case an active cell still holds a handle).
                drop(entry.handle);
            }
        }
        freed
    }

    /// Drops every dormant strong handle immediately (e.g., menu teardown,
    /// `forget_all`, or low `MemAvailable`).
    pub fn evict_all_dormant(&mut self) -> usize {
        self.evict_dormant_to_budget(0)
    }

    /// Removes dead weak entries from `live` whose `AssetId` is no longer in
    /// `Assets<Image>`.
    pub fn prune_dead_live(&mut self, images: &Assets<Image>) -> usize {
        let mut removed = 0usize;
        let dead: Vec<(TexturePoolKey, AssetId<Image>)> = self
            .live
            .iter()
            .filter(|(_, (id, _))| !images.contains(*id))
            .map(|(k, (id, _))| (k.clone(), *id))
            .collect();
        for (key, id) in dead {
            self.live.remove(&key);
            self.by_asset.remove(&id);
            removed += 1;
        }
        removed
    }

    pub fn dormant_bytes(&self) -> usize {
        self.dormant_bytes
    }

    pub fn dormant_count(&self) -> usize {
        self.dormant.len()
    }

    pub fn live_index_count(&self) -> usize {
        self.live.len()
    }

    /// Bytes of dormant entries whose `AssetId` is NOT present in `excluded`.
    pub fn dormant_bytes_excluding(&self, excluded: &HashMap<AssetId<Image>, usize>) -> usize {
        self.dormant
            .values()
            .filter(|e| !excluded.contains_key(&e.handle.id()))
            .map(|e| e.bytes)
            .sum()
    }

    pub fn facts_json(&self) -> serde_json::Value {
        serde_json::json!({
            "hits": self.hits,
            "live_hits": self.live_hits,
            "dormant_hits": self.dormant_hits,
            "misses": self.misses,
            "evictions": self.evictions,
            "invalidations": self.invalidations,
            "bypassed": self.bypassed,
            "dormant_count": self.dormant.len(),
            "dormant_bytes": self.dormant_bytes,
            "live_index_count": self.live.len(),
        })
    }
}

/// Per-`StreamSlot` VRAM accounting entry.
#[derive(Debug, Clone, Default)]
pub struct SlotVramEntry {
    pub slot: StreamSlot,
    pub texture_assets: BTreeSet<AssetId<Image>>,
    /// Sum of all texture bytes referenced by this slot (including shared ones).
    pub referenced_texture_bytes: usize,
    /// Prepared `AreaMaps` height-aux GPU texture bytes owned by this slot.
    pub area_map_bytes: usize,
    /// Estimated RT acceleration structure + room/prop table bytes for this slot.
    pub blas_bytes: usize,
    /// Advisory mesh vertex/index bytes added by this slot (Bevy's
    /// `MeshAllocator` retains slabs even after individual meshes drop).
    pub mesh_bytes_high_water: usize,
    /// Pinned slots (active primary scene, docked interiors, keep-alive pins)
    /// are never returned as eviction candidates.
    pub pinned: bool,
    pub last_active_frame: u64,
}

/// Deduplicated VRAM ledger across all active/staged/cooldown `StreamSlot`s.
#[derive(Resource, Default)]
pub struct CellVramLedger {
    slots: BTreeMap<StreamSlot, SlotVramEntry>,
    /// Unique live texture byte size per tracked `AssetId<Image>`.
    asset_bytes: HashMap<AssetId<Image>, usize>,
    /// Which slots currently reference each tracked `AssetId<Image>`.
    asset_owners: HashMap<AssetId<Image>, BTreeSet<StreamSlot>>,
    unique_live_texture_bytes: usize,
    frame: u64,
}

impl CellVramLedger {
    pub fn advance_frame(&mut self) -> u64 {
        self.frame = self.frame.wrapping_add(1);
        self.frame
    }

    pub fn touch_slot(&mut self, slot: StreamSlot, pinned: bool) {
        let frame = self.frame;
        let entry = self.slots.entry(slot).or_insert_with(|| SlotVramEntry {
            slot,
            ..Default::default()
        });
        entry.pinned = pinned;
        entry.last_active_frame = frame;
    }

    pub fn set_slot_pinned(&mut self, slot: StreamSlot, pinned: bool) {
        if let Some(entry) = self.slots.get_mut(&slot) {
            entry.pinned = pinned;
            if pinned {
                entry.last_active_frame = self.frame;
            }
        }
    }

    /// Records a texture `AssetId<Image>` (with exact `bytes`) as referenced by
    /// `slot`. Shared textures across multiple slots are counted once globally.
    pub fn record_slot_texture(&mut self, slot: StreamSlot, id: AssetId<Image>, bytes: usize) {
        let frame = self.frame;
        let entry = self.slots.entry(slot).or_insert_with(|| SlotVramEntry {
            slot,
            last_active_frame: frame,
            ..Default::default()
        });
        if !entry.texture_assets.insert(id) {
            return;
        }
        entry.referenced_texture_bytes = entry.referenced_texture_bytes.saturating_add(bytes);
        let owners = self.asset_owners.entry(id).or_default();
        let was_empty = owners.is_empty();
        owners.insert(slot);
        if was_empty {
            self.asset_bytes.insert(id, bytes);
            self.unique_live_texture_bytes = self.unique_live_texture_bytes.saturating_add(bytes);
        }
    }

    pub fn set_slot_area_map_bytes(&mut self, slot: StreamSlot, bytes: usize) {
        let frame = self.frame;
        let entry = self.slots.entry(slot).or_insert_with(|| SlotVramEntry {
            slot,
            last_active_frame: frame,
            ..Default::default()
        });
        entry.area_map_bytes = bytes;
    }

    pub fn set_slot_blas_bytes(&mut self, slot: StreamSlot, bytes: usize) {
        let frame = self.frame;
        let entry = self.slots.entry(slot).or_insert_with(|| SlotVramEntry {
            slot,
            last_active_frame: frame,
            ..Default::default()
        });
        entry.blas_bytes = bytes;
    }

    pub fn add_slot_mesh_bytes_advisory(&mut self, slot: StreamSlot, bytes: usize) {
        let frame = self.frame;
        let entry = self.slots.entry(slot).or_insert_with(|| SlotVramEntry {
            slot,
            last_active_frame: frame,
            ..Default::default()
        });
        entry.mesh_bytes_high_water = entry.mesh_bytes_high_water.saturating_add(bytes);
    }

    /// Removes `slot` from the ledger, releasing its unique texture attribution
    /// while preserving textures still referenced by other slots.
    pub fn remove_slot(&mut self, slot: StreamSlot) -> Option<SlotVramEntry> {
        let entry = self.slots.remove(&slot)?;
        for id in &entry.texture_assets {
            if let Some(owners) = self.asset_owners.get_mut(id) {
                owners.remove(&slot);
                if owners.is_empty() {
                    self.asset_owners.remove(id);
                    if let Some(bytes) = self.asset_bytes.remove(id) {
                        self.unique_live_texture_bytes =
                            self.unique_live_texture_bytes.saturating_sub(bytes);
                    }
                }
            }
        }
        Some(entry)
    }

    pub fn clear_all(&mut self) {
        self.slots.clear();
        self.asset_bytes.clear();
        self.asset_owners.clear();
        self.unique_live_texture_bytes = 0;
    }

    pub fn slot(&self, slot: StreamSlot) -> Option<&SlotVramEntry> {
        self.slots.get(&slot)
    }

    /// The bytes that `slot` alone takes, without the textures that another slot
    /// uses too.
    pub fn own_bytes(&self, slot: StreamSlot) -> usize {
        let Some(entry) = self.slots.get(&slot) else {
            return 0;
        };
        let is_shared = |id| self.asset_owners.get(id).is_some_and(|by| by.len() > 1);
        let textures = (entry.texture_assets.iter()).filter(|id| !is_shared(id));
        textures
            .filter_map(|id| self.asset_bytes.get(id))
            .sum::<usize>()
            + entry.area_map_bytes
            + entry.blas_bytes
            + entry.mesh_bytes_high_water
    }

    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub fn unique_live_texture_bytes(&self) -> usize {
        self.unique_live_texture_bytes
    }

    /// Total deduplicated tracked GPU bytes across all live slots + dormant pool
    /// (never double-counting a texture shared by two slots or present in both
    /// live and dormant indices; excludes CPU-only `stored_lightmaps`).
    pub fn total_tracked_vram_bytes(&self, pool: &AssetTexturePool) -> usize {
        let dormant_extra = pool.dormant_bytes_excluding(&self.asset_bytes);
        let area_maps: usize = self.slots.values().map(|s| s.area_map_bytes).sum();
        let blas: usize = self.slots.values().map(|s| s.blas_bytes).sum();
        self.unique_live_texture_bytes
            .saturating_add(dormant_extra)
            .saturating_add(area_maps)
            .saturating_add(blas)
    }

    /// Advisory total mesh bytes (high-water mark across tracked slots).
    pub fn total_mesh_bytes_advisory(&self) -> usize {
        self.slots.values().map(|s| s.mesh_bytes_high_water).sum()
    }

    /// Returns unpinned `StreamSlot`s in oldest-`last_active_frame` order when
    /// total tracked VRAM reaches or exceeds 85% of `soft_budget_bytes`.
    /// Never returns pinned slots.
    pub fn eviction_candidates(
        &self,
        pool: &AssetTexturePool,
        soft_budget_bytes: usize,
    ) -> Vec<StreamSlot> {
        if soft_budget_bytes == 0 {
            return Vec::new();
        }
        let total = self.total_tracked_vram_bytes(pool);
        let watermark = (soft_budget_bytes as u128 * 85 / 100) as usize;
        if total < watermark {
            return Vec::new();
        }
        self.unpinned_oldest_first()
    }

    /// The unpinned slots, the one used longest ago first. The video memory
    /// authority evicts hidden cells in this order under pressure, whatever
    /// the ledger's own watermark says (`game_render::vram_pressure`).
    pub fn unpinned_oldest_first(&self) -> Vec<StreamSlot> {
        let mut unpinned: Vec<(u64, StreamSlot)> = self
            .slots
            .values()
            .filter(|s| !s.pinned)
            .map(|s| (s.last_active_frame, s.slot))
            .collect();
        unpinned.sort_unstable();
        unpinned.into_iter().map(|(_, slot)| slot).collect()
    }

    /// Sets the bytes of a tracked texture to what the renderer made, when it
    /// made the texture smaller than its image (`video_memory::Reduced`).
    /// The slots that use the texture keep it.
    pub fn update_asset_bytes(&mut self, id: AssetId<Image>, bytes: usize) {
        let Some(old) = self.asset_bytes.get_mut(&id) else {
            return;
        };
        let was = std::mem::replace(old, bytes);
        self.unique_live_texture_bytes = self
            .unique_live_texture_bytes
            .saturating_sub(was)
            .saturating_add(bytes);
        for slot in self.asset_owners.get(&id).into_iter().flatten() {
            if let Some(entry) = self.slots.get_mut(slot) {
                entry.referenced_texture_bytes = entry
                    .referenced_texture_bytes
                    .saturating_sub(was)
                    .saturating_add(bytes);
            }
        }
    }

    /// The bytes the ledger counts for a texture, if it tracks it.
    pub fn asset_bytes(&self, id: AssetId<Image>) -> Option<usize> {
        self.asset_bytes.get(&id).copied()
    }

    pub fn facts_json(&self, pool: &AssetTexturePool) -> serde_json::Value {
        serde_json::json!({
            "slots": self.slots.len(),
            "unique_live_texture_bytes": self.unique_live_texture_bytes,
            "dormant_pool_bytes": pool.dormant_bytes(),
            "total_tracked_vram_bytes": self.total_tracked_vram_bytes(pool),
            "mesh_bytes_advisory": self.total_mesh_bytes_advisory(),
            "blas_bytes": self.slots.values().map(|s| s.blas_bytes).sum::<usize>(),
            "area_map_bytes": self.slots.values().map(|s| s.area_map_bytes).sum::<usize>(),
        })
    }
}

/// Pure unit invariant verification for `vram_pool` (invoked by M2 probes).
#[cfg(feature = "probes")]
pub fn verify_invariants() -> Result<(), String> {
    use crate::hardware_budget::{
        GpuDeviceClass, GpuStreamingClass, HardwareBudget, StreamingTier,
    };

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

    // 1. GpuStreamingClass safety matrix: Potato, Integrated, Virtual, Cpu,
    //    Unknown VRAM, Low VRAM, and non-BC MUST all disable background staging
    //    and force dormant pool to 0 bytes.
    let std_budget = HardwareBudget::preset(StreamingTier::Standard, 16 * GIB, 12 * GIB, 8, None);
    let potato_budget = HardwareBudget::preset(StreamingTier::Potato, 8 * GIB, 5 * GIB, 8, None);
    let high_budget = HardwareBudget::preset(StreamingTier::High, 32 * GIB, 24 * GIB, 16, None);

    let deck_igpu = GpuStreamingClass::from_adapter(
        GpuDeviceClass::Integrated,
        None,
        None,
        true,
        8192,
        None,
        false,
        None,
        None,
    );
    if deck_igpu.allows_background_staging(&std_budget)
        || deck_igpu.effective_dormant_pool_bytes(&std_budget) != 0
    {
        return Err(
            "Integrated GPU (Deck/Apple/UHD) must disable bg staging and dormant pool".into(),
        );
    }

    let unknown_vram_dgpu = GpuStreamingClass::from_adapter(
        GpuDeviceClass::Discrete,
        None,
        None,
        true,
        8192,
        None,
        false,
        None,
        None,
    );
    if unknown_vram_dgpu.allows_background_staging(&std_budget)
        || unknown_vram_dgpu.effective_dormant_pool_bytes(&std_budget) != 0
    {
        return Err(
            "Discrete GPU with unknown VRAM must disable bg staging and dormant pool".into(),
        );
    }

    let low_vram_dgpu = GpuStreamingClass::from_adapter(
        GpuDeviceClass::Discrete,
        Some(4 * GIB),
        None,
        true,
        8192,
        None,
        false,
        None,
        None,
    );
    if low_vram_dgpu.allows_background_staging(&std_budget)
        || low_vram_dgpu.effective_dormant_pool_bytes(&std_budget) != 0
    {
        return Err("4 GiB discrete GPU must disable bg staging and dormant pool".into());
    }

    let no_bc_dgpu = GpuStreamingClass::from_adapter(
        GpuDeviceClass::Discrete,
        Some(12 * GIB),
        None,
        false,
        8192,
        None,
        false,
        None,
        None,
    );
    if no_bc_dgpu.allows_background_staging(&high_budget)
        || no_bc_dgpu.effective_dormant_pool_bytes(&high_budget) != 0
    {
        return Err("Non-BC GPU must disable bg staging and dormant pool".into());
    }

    let good_dgpu = GpuStreamingClass::from_adapter(
        GpuDeviceClass::Discrete,
        Some(8 * GIB),
        None,
        true,
        8192,
        None,
        false,
        None,
        None,
    );
    if !good_dgpu.allows_background_staging(&std_budget)
        || good_dgpu.effective_dormant_pool_bytes(&std_budget) != 192 * MIB as usize
    {
        return Err(
            "8 GiB discrete GPU on Standard must allow bg staging and 192 MiB dormant pool".into(),
        );
    }
    if good_dgpu.allows_background_staging(&potato_budget)
        || good_dgpu.effective_dormant_pool_bytes(&potato_budget) != 0
    {
        return Err("Potato tier must disable bg staging even with an 8 GiB dGPU".into());
    }
    let sync_forced = GpuStreamingClass::from_adapter(
        GpuDeviceClass::Discrete,
        Some(16 * GIB),
        None,
        true,
        8192,
        None,
        true,
        None,
        None,
    );
    if sync_forced.allows_background_staging(&high_budget) {
        return Err("KJK_STREAM_UPLOAD=sync must disable bg staging".into());
    }

    // 2. Descriptor VRAM math sanity (BC1, BC3, RGBA8, Cube 6 faces, mip chains).
    let bc1_256 = descriptor_vram_bytes(256, 256, 1, 1, TextureFormat::Bc1RgbaUnorm);
    if bc1_256 != 64 * 64 * 8 {
        return Err(format!("BC1 256x256 mismatch: {bc1_256}"));
    }
    let bc3_256_cube = descriptor_vram_bytes(256, 256, 6, 1, TextureFormat::Bc3RgbaUnorm);
    if bc3_256_cube != 64 * 64 * 16 * 6 {
        return Err(format!("BC3 256x256 cube mismatch: {bc3_256_cube}"));
    }
    let rgba_16_full_mips = descriptor_vram_bytes(16, 16, 1, 5, TextureFormat::Rgba8Unorm);
    // (16*16 + 8*8 + 4*4 + 2*2 + 1*1) * 4 = (256+64+16+4+1)*4 = 341 * 4 = 1364
    if rgba_16_full_mips != 1364 {
        return Err(format!("RGBA8 16x16 5-mip mismatch: {rgba_16_full_mips}"));
    }

    Ok(())
}
