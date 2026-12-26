//! The main world's part of the video memory authority
//! (`kjk_game::video_memory`).
//!
//! When the pressure rises, this module frees video memory in a fixed order,
//! from what the player cannot see to what they can:
//!
//! 1. The textures staged for the next area are dropped, and no new ones are
//!    staged (`CellUploadQueue`).
//! 2. The dormant pool of textures from areas the party left is drained
//!    (`AssetTexturePool`).
//! 3. Departing cells are torn down at once instead of a few entities a frame
//!    (`cell_streamer::tick_cell_teardown_queue`, `teardown_policy`).
//! 4. Hidden resident cells are evicted, the one used longest ago first. A
//!    hidden cell whose parts are only partly in the world is taken down by the
//!    system that places them (`parted_spawn`).
//!
//! Only when none of that is left do textures in view lose mip levels, in
//! the renderer (`bevy::render::texture::GpuImage`). Each texture the
//! renderer made smaller is noted here (`ReducedTextures`), its bytes are
//! corrected in the ledger, and it is kept out of the texture pool, so that
//! no later area receives the blurred texture as a cache hit.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use asset_odyssey::texture::TextureIr;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use kjk_game::scene::{ActiveScenes, RenderCell, TeardownPolicy};
use kjk_game::sim_host::SceneSwap;
use kjk_game::video_memory::{self, Pressure};
use kjk_game::vram_pool::{
    AssetTexturePool, CellVramLedger, ImageBuilder, StreamSlot, TexturePoolKey, TextureProvenance,
    image_key, image_vram_bytes,
};
use vfs::resolver::{LocationCacheKey, Resolver};

use crate::cell_streamer::CellUploadQueue;

/// Frames between two rounds of freeing while the pressure is only `Tight`.
/// What one round frees shows in the driver's reading only after the
/// entities are despawned and the graphics card has finished the frames
/// that drew them.
const TIGHT_ROUND_EVERY: u32 = 8;

/// One thing a round of freeing did, in the order it did it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freed {
    /// The staged textures of the next area were dropped, with their bytes.
    Staging(usize),
    /// Dormant textures were dropped, with their bytes.
    Dormant(usize),
    /// A hidden resident cell was evicted.
    HiddenCell(RenderCell),
}

/// One round of freeing under `pressure`, in the order the module's
/// documentation gives. Under `Tight`, the dormant pool keeps what leaves
/// the room to go back to `Normal`, and one hidden cell is evicted per
/// round, but only when the staged and dormant textures freed less than
/// that room. Under `Critical` and `Emergency`, every dormant texture and
/// every hidden cell goes.
pub fn free_unseen(
    pressure: Pressure,
    queue: &mut CellUploadQueue,
    pool: &mut AssetTexturePool,
    ledger: &mut CellVramLedger,
    active: &mut ActiveScenes,
) -> Vec<Freed> {
    let mut freed = Vec::new();
    if pressure == Pressure::Normal {
        return freed;
    }
    // The bytes still to free to go back to `Normal`, under `Tight`.
    let mut short = (pressure == Pressure::Tight).then(|| {
        let (_, exit) = video_memory::margins(video_memory::usable_limit().unwrap_or(0));
        usize::try_from(exit.saturating_sub(video_memory::headroom())).unwrap_or(usize::MAX)
    });
    if let Some(bytes) = queue.staged_bytes() {
        queue.cancel_active(ledger);
        freed.push(Freed::Staging(bytes));
        short = short.map(|short| short.saturating_sub(bytes));
    }
    let dormant = match short {
        Some(short) => pool.evict_dormant_to_budget(pool.dormant_bytes().saturating_sub(short)),
        None => pool.evict_all_dormant(),
    };
    if dormant > 0 {
        freed.push(Freed::Dormant(dormant));
        short = short.map(|short| short.saturating_sub(dormant));
    }
    if short == Some(0) {
        return freed;
    }
    let hidden: Vec<RenderCell> = ledger
        .unpinned_oldest_first()
        .into_iter()
        .map(RenderCell)
        .filter(|cell| active.is_hidden(*cell))
        .collect();
    let take = if pressure == Pressure::Tight {
        1
    } else {
        hidden.len()
    };
    for cell in hidden.into_iter().take(take) {
        if active.turn_away(cell, ledger.own_bytes(cell.slot()) as u64) {
            freed.push(Freed::HiddenCell(cell));
        }
    }
    freed
}

/// The teardown policy under `pressure`: departing cells are torn down at
/// once under any pressure, so that their textures are freed this frame
/// instead of over the next 50 to 100 frames.
pub fn teardown_policy(policy: TeardownPolicy, pressure: Pressure) -> TeardownPolicy {
    if pressure >= Pressure::Tight {
        TeardownPolicy::Immediate
    } else {
        policy
    }
}

/// A texture the renderer made smaller than its image.
#[derive(Clone, Copy, Debug)]
pub struct ReducedTexture {
    /// The size it was made at.
    pub size: UVec2,
    /// How many of its largest mip levels were left out.
    pub dropped: u32,
    /// The bytes the ledger counted before the texture was reduced.
    pub full_bytes: usize,
    /// The main world's frame when it was reduced last.
    pub at_frame: u64,
}

/// The textures that were made smaller, by image. The renderer reduces a
/// texture that does not fit (`video_memory::take_reduced`), and
/// `demote_largest` reduces one under critical pressure. A texture leaves
/// the list when its image is removed or made whole again.
#[derive(Resource, Default)]
pub struct ReducedTextures(pub HashMap<AssetId<Image>, ReducedTexture>);

/// The pool keys of the images that were reduced. The pool forgets a
/// reduced image, and `promote_reduced` needs its key to find its pixels
/// again. A key stays after its texture is whole again, so that the
/// texture can be reduced and made whole once more.
#[derive(Resource, Default)]
pub struct ReducedKeys(pub HashMap<AssetId<Image>, TexturePoolKey>);

/// Takes the textures the renderer reduced: corrects their bytes in the
/// ledger, keeps them out of the texture pool, and lists them.
pub fn note_reduced(
    reduced: impl IntoIterator<Item = video_memory::Reduced>,
    list: &mut ReducedTextures,
    keys: &mut ReducedKeys,
    pool: &mut AssetTexturePool,
    ledger: &mut CellVramLedger,
) {
    for texture in reduced {
        // A texture the ledger does not count, such as one made outside the
        // pool, is counted at its whole size from the renderer, so that it is
        // made whole again only when its whole size fits.
        let full_bytes = ledger
            .asset_bytes(texture.id)
            .unwrap_or(texture.full_bytes as usize);
        ledger.update_asset_bytes(texture.id, texture.bytes as usize);
        if let Some(key) = image_key(pool, texture.id) {
            keys.0.insert(texture.id, key);
        }
        pool.invalidate_asset(texture.id);
        let entry = list.0.entry(texture.id).or_insert(ReducedTexture {
            size: texture.size,
            dropped: 0,
            full_bytes,
            at_frame: 0,
        });
        entry.size = texture.size;
        entry.dropped = texture.dropped;
        entry.at_frame = video_memory::frame();
    }
}

/// Frees video memory under pressure (`free_unseen`), first thing in the
/// frame's scene work, and takes the textures the renderer reduced. A
/// texture that did not fit, or a refusal by the driver, starts a round at
/// once. Otherwise, under `Tight`, rounds are `TIGHT_ROUND_EVERY` frames
/// apart.
#[allow(clippy::too_many_arguments)]
pub(crate) fn enforce_vram_pressure(
    mut wait: Local<u32>,
    mut queue: ResMut<CellUploadQueue>,
    mut pool: ResMut<AssetTexturePool>,
    mut ledger: ResMut<CellVramLedger>,
    mut active: ResMut<ActiveScenes>,
    (mut reduced, mut keys): (ResMut<ReducedTextures>, ResMut<ReducedKeys>),
    mut images: ResMut<Assets<Image>>,
    swap: Option<Res<SceneSwap>>,
    teardown: Option<Res<crate::cell_streamer::CellTeardownQueue>>,
    mut structured: Local<Vec<kjk_game::vram_pool::StreamSlot>>,
) {
    note_reduced(
        video_memory::take_reduced(),
        &mut reduced,
        &mut keys,
        &mut pool,
        &mut ledger,
    );
    if let Some(slots) = crate::ray_structures::take_slot_bytes() {
        // A slot that had structures and has none now counts 0 bytes.
        for slot in structured.drain(..) {
            if !slots.contains_key(&slot) && ledger.slot(slot).is_some() {
                ledger.set_slot_blas_bytes(slot, 0);
            }
        }
        for (slot, bytes) in slots {
            if ledger.slot(slot).is_some() {
                ledger.set_slot_blas_bytes(slot, bytes);
            }
            structured.push(slot);
        }
    }
    if !reduced.0.is_empty() {
        reduced.0.retain(|id, _| images.contains(*id));
    }
    if keys.0.len() > reduced.0.len() {
        keys.0.retain(|id, _| images.contains(*id));
    }
    video_memory::note_dormant(pool.dormant_bytes());
    let asked = video_memory::take_trim_request();
    let pressure = video_memory::pressure();
    if pressure == Pressure::Normal && !asked {
        *wait = 0;
        return;
    }
    if *wait > 0 && !asked && pressure < Pressure::Critical {
        *wait -= 1;
        return;
    }
    *wait = TIGHT_ROUND_EVERY;
    let freed = free_unseen(
        pressure.max(Pressure::Tight),
        &mut queue,
        &mut pool,
        &mut ledger,
        &mut active,
    );
    for step in &freed {
        video_memory::note_eviction();
        info!(target: "video_memory", "under {} pressure, freed {step:?}", pressure.name());
    }
    // A texture made smaller frees its memory only when the renderer has
    // replaced it, so the next one waits `TIGHT_ROUND_EVERY` frames. No
    // texture in view is made smaller while a departing area is still torn
    // down, because its textures are freed meanwhile.
    let last_reduced = reduced.0.values().map(|entry| entry.at_frame).max();
    let settled =
        last_reduced.is_none_or(|at| video_memory::frame() >= at + u64::from(TIGHT_ROUND_EVERY));
    let departing = departing(&active, teardown.as_deref());
    if freed.is_empty()
        && settled
        && !departing
        && pressure >= Pressure::Critical
        && let Some(resolver) = swap.as_ref().and_then(|swap| swap.resolver.as_deref())
    {
        let primary = active.primary_cell().map(|cell| cell.0);
        let mut textures = Textures {
            images: &mut images,
            reduced: &mut reduced,
            keys: &mut keys,
            ledger: &mut ledger,
            resolver,
        };
        if let Some(step) = textures.demote_largest(primary, &mut pool) {
            video_memory::note_eviction();
            info!(target: "video_memory", "under {} pressure, {step}", pressure.name());
        }
    }
}

/// Whether a departing area is still torn down. Its textures are freed
/// meanwhile, so no texture is made smaller or whole again until then.
fn departing(
    active: &ActiveScenes,
    teardown: Option<&crate::cell_streamer::CellTeardownQueue>,
) -> bool {
    active.has_pending_teardowns() || teardown.is_some_and(|queue| !queue.is_empty())
}

/// The frames that must pass after the last refusal or reduction before a
/// reduced texture is made whole again.
const PROMOTE_COOLDOWN_FRAMES: u64 = 30;
/// The free memory that a texture made whole again must leave, above its own
/// size, so that it is not reduced again soon after.
const PROMOTE_MARGIN: u64 = 128 << 20;
/// The texture bytes made whole again in one frame. In a frame where any
/// texture comes back, at least one comes back, even a larger one, so a
/// 21 MiB texture still comes back at one texture per frame.
const PROMOTE_BYTES_PER_FRAME: u64 = 4 << 20;
/// The most decodes of whole textures that run at once.
const WHOLE_DECODES: usize = 2;
/// The smallest side of a texture that `demote_largest` makes smaller. A
/// texture made smaller so keeps at least 256 texels on each side, as the
/// renderer's own reduction does (`SMALLEST_SIDE_UNDER_BUDGET`).
const DEMOTE_MIN_SIDE: u32 = 512;

/// What `demote_largest` and `promote_reduced` work on.
struct Textures<'a> {
    images: &'a mut Assets<Image>,
    reduced: &'a mut ReducedTextures,
    keys: &'a mut ReducedKeys,
    ledger: &'a mut CellVramLedger,
    resolver: &'a Resolver,
}

/// The decoded pixels of a texture, and the texture file and TXI file they
/// came from.
type Decoded = (Arc<TextureIr>, (LocationCacheKey, Option<LocationCacheKey>));

/// Whether `key` names a plain stock texture at the current settings. Only
/// such a texture can be made again from its file.
fn is_stock(key: &TexturePoolKey) -> bool {
    key.variant == 0
        && key.frame == 0
        && key.builder == ImageBuilder::Material
        && key.fitted_side == kjk_game::scene::texture_side()
        && key.aniso == kjk_game::scene::current_anisotropy()
}

/// The whole image of the stock texture `key`, made from its decoded pixels.
/// `None` when the pixels came from another file than the texture on the
/// card, for example after a mod was turned on.
fn image_from(key: &TexturePoolKey, (texture, (tex, txi)): Decoded) -> Option<Image> {
    if key.provenance != (TextureProvenance::Vfs { tex, txi }) {
        return None;
    }
    // The texture can be loaded without its largest mip levels, and the
    // decoded texture cache has them all.
    let size = |texture: &TextureIr| (texture.width, texture.height);
    if size(&texture) == key.size {
        return Some(kjk_game::scene::material_image(&texture));
    }
    let smaller = texture.cap_mips(key.size.0.max(key.size.1))?;
    (size(&smaller) == key.size).then(|| kjk_game::scene::material_image(&smaller))
}

impl Textures<'_> {
    /// The whole image of the stock texture `key`, made from the decoded
    /// texture cache. `None` when the cache no longer has it, when it came
    /// from another file, or when the texture is not a plain stock texture
    /// at the current settings.
    fn whole_image(&self, key: &TexturePoolKey) -> Option<Image> {
        if !is_stock(key) {
            return None;
        }
        image_from(
            key,
            kjk_game::viewer::cached_texture(self.resolver, &key.name)?,
        )
    }

    /// Replaces the image `id` with `image`, and counts its new bytes.
    fn replace(&mut self, id: AssetId<Image>, image: Image) -> usize {
        let bytes = image_vram_bytes(&image);
        let _ = self.images.insert(id, image);
        self.ledger.update_asset_bytes(id, bytes);
        video_memory::note_pending(id, bytes);
        video_memory::watch_made(id);
        bytes
    }

    /// Makes the largest texture of the primary cell one mip level smaller,
    /// when nothing unseen is left to free. The renderer already makes new
    /// textures smaller when they do not fit, so this only frees memory that
    /// textures already on the card take. Returns what it did, for the log.
    fn demote_largest(
        &mut self,
        primary: Option<StreamSlot>,
        pool: &mut AssetTexturePool,
    ) -> Option<String> {
        let slot = self.ledger.slot(primary?)?;
        let mut candidates: Vec<(usize, AssetId<Image>)> = slot
            .texture_assets
            .iter()
            .filter_map(|&id| {
                let image = self.images.get(id)?;
                let size = image.texture_descriptor.size;
                // A texture the renderer already made smaller keeps its whole
                // size in the main world, so its size on the card is the one
                // that counts.
                let drawn = self
                    .reduced
                    .0
                    .get(&id)
                    .map_or(UVec2::new(size.width, size.height), |entry| entry.size);
                let fits = size.depth_or_array_layers == 1
                    && drawn.min_element() >= DEMOTE_MIN_SIDE
                    && image.texture_descriptor.mip_level_count > 1;
                fits.then(|| (self.ledger.asset_bytes(id).unwrap_or(0), id))
            })
            .collect();
        candidates.sort_unstable_by_key(|&(bytes, _)| std::cmp::Reverse(bytes));
        for (bytes, id) in candidates {
            let Some(key) = (self.keys.0.get(&id).cloned()).or_else(|| image_key(pool, id)) else {
                continue;
            };
            let dropped = self.reduced.0.get(&id).map_or(0, |entry| entry.dropped) + 1;
            let Some(image) = self
                .whole_image(&key)
                .and_then(|whole| bevy::render::texture::without_top_levels(&whole, dropped))
            else {
                continue;
            };
            let size = UVec2::new(
                image.texture_descriptor.size.width,
                image.texture_descriptor.size.height,
            );
            let full_bytes = self
                .reduced
                .0
                .get(&id)
                .map_or(bytes, |entry| entry.full_bytes);
            self.keys.0.insert(id, key.clone());
            pool.invalidate_asset(id);
            let now = self.replace(id, image);
            self.reduced.0.insert(
                id,
                ReducedTexture {
                    size,
                    dropped,
                    full_bytes,
                    at_frame: video_memory::frame(),
                },
            );
            return Some(format!(
                "made {} {dropped} mip levels smaller, from {} to {} KiB",
                key.name,
                bytes >> 10,
                now >> 10
            ));
        }
        None
    }
}

/// Decodes of reduced textures whose whole pixels were no longer in the
/// decoded texture cache. The decoded texture cache holds at most 384 MiB, so
/// it can lose the pixels of large textures long before memory on the card
/// is free again. Each decode reads the disk on a background thread, so the
/// main thread never waits on it.
#[derive(Default)]
pub(crate) struct WholeDecodes {
    running: Vec<(AssetId<Image>, Task<Option<Decoded>>)>,
    /// Pixels that are decoded and wait for room on the card.
    ready: HashMap<AssetId<Image>, Decoded>,
    /// Textures whose whole pixels cannot be read again. They stay reduced
    /// until their area loads again.
    failed: HashSet<AssetId<Image>>,
}

impl WholeDecodes {
    /// Moves the finished decodes to `ready` or `failed`, and forgets the
    /// textures that are no longer reduced.
    fn collect(&mut self, reduced: &ReducedTextures) {
        let mut finished = Vec::new();
        self.running
            .retain_mut(|(id, task)| match block_on(poll_once(task)) {
                Some(pixels) => {
                    finished.push((*id, pixels));
                    false
                }
                None => true,
            });
        for (id, pixels) in finished {
            if let Some(pixels) = pixels {
                self.ready.insert(id, pixels);
            } else {
                self.failed.insert(id);
            }
        }
        self.ready.retain(|id, _| reduced.0.contains_key(id));
        self.failed.retain(|id| reduced.0.contains_key(id));
    }

    /// Starts to decode the texture `name` of the image `id`, unless
    /// `WHOLE_DECODES` decodes already run or this one already runs.
    fn start(&mut self, id: AssetId<Image>, resolver: &Arc<Resolver>, name: &str) {
        if self.running.len() >= WHOLE_DECODES || self.running.iter().any(|(run, _)| *run == id) {
            return;
        }
        let resolver = Arc::clone(resolver);
        let name = name.to_owned();
        let task = AsyncComputeTaskPool::get()
            .spawn(async move { kjk_game::viewer::decoded_texture(&resolver, &name) });
        self.running.push((id, task));
    }
}

/// The room in which reduced textures may be made whole again in frame
/// `now`, when `last` was the frame of the last refusal or reduction: the
/// headroom under normal pressure, once `PROMOTE_COOLDOWN_FRAMES` frames have
/// passed. `None` while the run has no budget. On a card that reports none,
/// nothing tells whether a whole texture fits, so each texture made whole
/// was refused and reduced again, over and over.
pub fn promote_room(now: u64, last: u64) -> Option<u64> {
    (video_memory::active()
        && video_memory::pressure() == Pressure::Normal
        && now >= last + PROMOTE_COOLDOWN_FRAMES)
        .then(video_memory::headroom)
}

/// Makes reduced textures whole again when memory is free. It waits for a
/// budget, for normal pressure, for `PROMOTE_COOLDOWN_FRAMES` frames after the last
/// refusal or reduction, and for room for the whole texture plus
/// `PROMOTE_MARGIN`, because the renderer makes the whole texture before it
/// drops the reduced one. It also waits while a departing area is torn
/// down, because that area's textures would be thrown away soon after. The
/// smallest textures come back first, at most `PROMOTE_BYTES_PER_FRAME` of
/// them in a frame. When the decoded texture cache no longer has a texture's
/// pixels, a background thread decodes them again, and the texture comes
/// back in a later frame. A texture without a stock key, or whose pixels
/// could not be read again, stays reduced until its area loads again, and
/// the system does no other work while only such textures are left.
pub(crate) fn promote_reduced(
    mut reduced: ResMut<ReducedTextures>,
    mut keys: ResMut<ReducedKeys>,
    mut images: ResMut<Assets<Image>>,
    mut ledger: ResMut<CellVramLedger>,
    swap: Option<Res<SceneSwap>>,
    (active, teardown): (
        Res<ActiveScenes>,
        Option<Res<crate::cell_streamer::CellTeardownQueue>>,
    ),
    mut decodes: Local<WholeDecodes>,
) {
    if reduced.0.is_empty() {
        *decodes = WholeDecodes::default();
        return;
    }
    decodes.collect(&reduced);
    let promotable =
        |id: &AssetId<Image>| keys.0.get(id).is_some_and(is_stock) && !decodes.failed.contains(id);
    if !reduced.0.keys().any(promotable) || departing(&active, teardown.as_deref()) {
        return;
    }
    let last = reduced
        .0
        .values()
        .map(|entry| entry.at_frame)
        .max()
        .unwrap_or(0)
        .max(video_memory::last_refusal_frame());
    let Some(mut room) = promote_room(video_memory::frame(), last) else {
        return;
    };
    let Some(resolver) = swap.as_ref().and_then(|swap| swap.resolver.clone()) else {
        return;
    };
    let margin = video_memory::usable_limit()
        .map_or(PROMOTE_MARGIN, |usable| PROMOTE_MARGIN.min(usable / 4));
    let mut order: Vec<(usize, AssetId<Image>)> = reduced
        .0
        .iter()
        .filter(|(id, _)| promotable(id))
        .map(|(&id, entry)| (entry.full_bytes, id))
        .collect();
    order.sort_unstable();
    let mut textures = Textures {
        images: &mut images,
        reduced: &mut reduced,
        keys: &mut keys,
        ledger: &mut ledger,
        resolver: &resolver,
    };
    let mut uploaded = 0;
    for (full_bytes, id) in order {
        if uploaded >= PROMOTE_BYTES_PER_FRAME || room < full_bytes as u64 + margin {
            break;
        }
        let Some(key) = textures.keys.0.get(&id).cloned() else {
            continue;
        };
        let pixels = (decodes.ready.remove(&id))
            .or_else(|| kjk_game::viewer::cached_texture(&resolver, &key.name));
        let Some(pixels) = pixels else {
            decodes.start(id, &resolver, &key.name);
            continue;
        };
        let Some(image) = image_from(&key, pixels) else {
            decodes.failed.insert(id);
            continue;
        };
        let bytes = textures.replace(id, image);
        textures.reduced.0.remove(&id);
        room = room.saturating_sub(bytes as u64);
        uploaded += bytes as u64;
        video_memory::note_promoted();
        debug!(target: "video_memory", "made a reduced texture whole again, {} KiB", bytes >> 10);
    }
}

/// Prepares a scene material again once the renderer has made the new
/// texture of an image that `demote_largest` or `promote_reduced` replaced.
///
/// Bevy prepares a material's bindings once, with the texture each of its
/// images has at that moment (`kjk_game::ui_material` says more). A replaced
/// image gets a new texture, but its materials went on sampling the old one.
/// A texture made whole again so stayed blurry on screen. A texture made
/// smaller freed no memory, because the old bindings kept the old texture
/// alive. The renderer frees the old bindings when it prepares the material
/// again (`material::free_rebound`). The material waits for the new texture,
/// because a material prepared before it would bind the old texture again.
///
/// The images whose new texture was made this frame are kept in
/// `ReplacedImages`, so that every other kind of material that samples
/// images is prepared again too (`rebind_material`).
pub fn rebind_replaced(images: Res<Assets<Image>>, mut replaced: ResMut<ReplacedImages>) {
    replaced.0 = video_memory::take_made(|id| images.contains(id));
}

/// The images whose new texture the renderer made this frame, after
/// `demote_largest` or `promote_reduced` replaced them (`rebind_replaced`).
#[derive(Resource, Default)]
pub struct ReplacedImages(pub Vec<AssetId<Image>>);

/// A material that can say whether it samples one of a list of images.
pub trait SamplesImages {
    fn samples_any(&self, ids: &[AssetId<Image>]) -> bool;
}

impl SamplesImages for crate::material::OdysseyMaterial {
    fn samples_any(&self, ids: &[AssetId<Image>]) -> bool {
        crate::material::OdysseyMaterial::samples_any(self, ids)
    }
}

impl SamplesImages for crate::shell::ShellMaterial {
    fn samples_any(&self, ids: &[AssetId<Image>]) -> bool {
        self.texture
            .as_ref()
            .is_some_and(|image| ids.contains(&image.id()))
    }
}

/// Prepares again every material of kind `M` that samples an image in
/// `ReplacedImages`. Each crate with a material that samples scene images
/// adds this system for it, after `rebind_replaced`.
pub fn rebind_material<M: Asset + SamplesImages>(
    replaced: Res<ReplacedImages>,
    mut materials: ResMut<Assets<M>>,
) {
    if replaced.0.is_empty() {
        return;
    }
    let stale: Vec<_> = materials
        .iter()
        .filter(|(_, material)| material.samples_any(&replaced.0))
        .map(|(id, _)| id)
        .collect();
    debug!(
        target: "video_memory",
        "{} new textures, {} {} prepared again",
        replaced.0.len(),
        stale.len(),
        std::any::type_name::<M>()
    );
    for id in stale {
        if let Some(material) = materials.get_mut(id) {
            material.into_inner();
        }
    }
}

/// Extracts again the entities whose mesh waited for video memory and was
/// allocated this frame. Bevy read their first vertex and index while the mesh
/// had none, so without this they would stay invisible until they moved.
pub fn reextract_late_meshes(
    allocator: Option<Res<bevy::render::mesh::allocator::MeshAllocator>>,
    instances: Option<Res<bevy::pbr::RenderMeshInstances>>,
    reextract: Option<ResMut<bevy::pbr::MeshesToReextractNextFrame>>,
) {
    let (Some(allocator), Some(instances), Some(mut reextract)) = (allocator, instances, reextract)
    else {
        return;
    };
    let late = allocator.meshes_allocated_late();
    if late.is_empty() {
        return;
    }
    let bevy::pbr::RenderMeshInstances::GpuBuilding(gpu) = &*instances else {
        return;
    };
    reextract.extend(
        gpu.iter()
            .filter(|(_, instance)| late.contains(&instance.mesh_asset_id()))
            .map(|(&entity, _)| entity),
    );
}

/// The renderer's probes of the video memory authority, in the group
/// "video memory authority" with `kjk_game::video_memory::authority_probes`.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![
        (
            "pressure frees the unseen textures first",
            free_order_probe(),
        ),
        ("a reduced texture leaves the pool", reduced_probe()),
        (
            "a reduced texture is made whole only under a budget",
            promote_probe(),
        ),
        (
            "tight pressure keeps the hidden cell when enough was freed",
            hidden_cell_probe(),
        ),
        (
            "refused ray structures turn ray queries off",
            crate::ray_structures::refused_structures_probe(),
        ),
    ]
}

/// Under a test budget of 2 GiB with 1700 MiB in use, the pressure is tight
/// and 164 MiB must be freed to go back to normal. With three dormant
/// textures of 100 MiB, the round frees two of them and keeps the hidden
/// neighbour cell. With no dormant texture, the round evicts the hidden cell.
#[cfg(feature = "probes")]
fn hidden_cell_probe() -> Result<String, String> {
    let _budget = video_memory::install_test_budget(2048 * MIB as u64, false);
    video_memory::set_test_used(1700 * MIB as u64);
    video_memory::track(None, None);
    let pressure = video_memory::pressure();
    let round = |dormant: u64| {
        let mut images = Assets::<Image>::default();
        let mut pool = AssetTexturePool::default();
        let offered = (0..dormant)
            .map(|n| (probe_key(n), images.add(Image::default()), 100 * MIB))
            .collect();
        pool.offer_departing_static(offered, 1024 * MIB, true);
        let mut ledger = CellVramLedger::default();
        let mut active = ActiveScenes::default();
        let cell = RenderCell(StreamSlot(5));
        let scene = Box::new(kjk_game::viewer::LoadedScene::default());
        active.mount_hidden(cell, None, scene, [0, 0, 0]);
        if let Some(entry) = active.entry_mut(cell) {
            entry.state = kjk_game::scene::CellRenderState::ResidentHidden;
        }
        ledger.touch_slot(cell.slot(), false);
        let freed = free_unseen(
            pressure,
            &mut CellUploadQueue::default(),
            &mut pool,
            &mut ledger,
            &mut active,
        );
        freed
            .iter()
            .any(|step| matches!(step, Freed::HiddenCell(_)))
    };
    let (with_dormant, without) = (round(3), round(0));
    sim::probe::check(
        pressure == Pressure::Tight && !with_dormant && without,
        format!(
            "pressure {} (wanted tight), hidden cell evicted with 300 MiB dormant {with_dormant} \
             (wanted false), with none {without} (wanted true)",
            pressure.name()
        ),
    )
}

/// Without a budget, no reduced texture is made whole again, however long
/// ago the last refusal was. Under a test budget of 2 GiB with 1000 MiB in
/// use, reduced textures are made whole in the 792 MiB left under the usable
/// limit, but only 30 frames after the last refusal or reduction.
#[cfg(feature = "probes")]
fn promote_probe() -> Result<String, String> {
    let without = promote_room(1000, 0);
    let _budget = video_memory::install_test_budget(2048 * MIB as u64, false);
    video_memory::set_test_used(1000 * MIB as u64);
    video_memory::track(None, None);
    let soon = promote_room(1010, 1000);
    let later = promote_room(1030, 1000);
    sim::probe::check(
        without.is_none() && soon.is_none() && later == Some(792 * MIB as u64),
        format!(
            "room without a budget {without:?}, 10 frames after a reduction {soon:?}, 30 frames \
             after {:?} MiB (wanted 792)",
            later.map(|room| room / MIB as u64)
        ),
    )
}

#[cfg(feature = "probes")]
const MIB: usize = 1024 * 1024;

/// A dormant pool of three 100 MiB textures, under a test budget of 2 GiB
/// (a usable limit of 1792 MiB). With 1000 MiB in use nothing is freed. With
/// 1700 MiB in use the pressure is tight, and the pool drops two textures,
/// enough to leave the 256 MiB that ends the pressure. With the whole limit
/// in use the pressure is critical, and the pool drops everything. Cells are
/// torn down at once under any pressure.
#[cfg(feature = "probes")]
fn free_order_probe() -> Result<String, String> {
    let _budget = video_memory::install_test_budget(2048 * MIB as u64, false);
    let mut images = Assets::<Image>::default();
    let mut pool = AssetTexturePool::default();
    let offered = (0..3)
        .map(|n| (probe_key(n), images.add(Image::default()), 100 * MIB))
        .collect();
    pool.offer_departing_static(offered, 1024 * MIB, true);
    let mut queue = CellUploadQueue::default();
    let mut ledger = CellVramLedger::default();
    let mut active = ActiveScenes::default();
    let mut seen = Vec::new();
    for used in [1000, 1700, 1792] {
        video_memory::set_test_used(used * MIB as u64);
        video_memory::track(None, None);
        let pressure = video_memory::pressure();
        free_unseen(pressure, &mut queue, &mut pool, &mut ledger, &mut active);
        seen.push((used, pressure, pool.dormant_bytes() / MIB));
    }
    let wanted = [
        (1000, Pressure::Normal, 300),
        (1700, Pressure::Tight, 100),
        (1792, Pressure::Critical, 0),
    ];
    let policies = [Pressure::Normal, Pressure::Tight].map(|pressure| {
        let sliced = TeardownPolicy::Sliced {
            max_entities_per_frame: 64,
            max_us_per_frame: 500,
        };
        teardown_policy(sliced, pressure) == TeardownPolicy::Immediate
    });
    sim::probe::check(
        seen == wanted && policies == [false, true],
        format!(
            "in use, pressure, dormant MiB: {seen:?} (wanted {wanted:?}), teardown at once \
             under normal and tight pressure {policies:?}"
        ),
    )
}

/// A texture the renderer made smaller is counted at its new size in the
/// ledger, leaves the texture pool so that no other cell reuses it, and
/// keeps its pool key, so that it can be made whole again. A texture that
/// the scene made outside the pool, as it makes a texture too large to
/// stage, keeps its key too, and its whole size is the one the renderer
/// reported (64 MiB), not its reduced size (16 MiB).
#[cfg(feature = "probes")]
fn reduced_probe() -> Result<String, String> {
    let mut images = Assets::<Image>::default();
    let mut pool = AssetTexturePool::default();
    let mut ledger = CellVramLedger::default();
    let id = images.add(Image::default()).id();
    pool.register_live(probe_key(7), id, 64 * MIB);
    ledger.record_slot_texture(StreamSlot(1), id, 64 * MIB);
    let shared = kjk_game::scene::SharedImages::default();
    shared.set_provenance("vram_probe_8", TextureProvenance::Synthetic(8));
    let texture = crate::m2_stream_probes::make_rgba_tex(64, 64, [9, 9, 9, 255], false);
    let unpooled = shared.image("vram_probe_8", &texture, &mut images).id();
    let mut list = ReducedTextures::default();
    let mut keys = ReducedKeys::default();
    let reduced = |id| video_memory::Reduced {
        id,
        size: UVec2::splat(2048),
        bytes: 16 * MIB as u64,
        full_bytes: 64 * MIB as u64,
        dropped: 1,
    };
    note_reduced(
        [reduced(id), reduced(unpooled)],
        &mut list,
        &mut keys,
        &mut pool,
        &mut ledger,
    );
    let counted = ledger.asset_bytes(id).map(|bytes| bytes / MIB);
    let entry = list.0.get(&id).copied();
    let in_pool = pool.key_of(id).is_some();
    let kept_key = keys.0.get(&id) == Some(&probe_key(7));
    let unpooled_key = keys.0.get(&unpooled).map(|key| key.name.clone());
    let unpooled_full = list.0.get(&unpooled).map(|entry| entry.full_bytes / MIB);
    sim::probe::check(
        counted == Some(16)
            && entry.is_some_and(|entry| entry.full_bytes == 64 * MIB && entry.dropped == 1)
            && !in_pool
            && kept_key
            && unpooled_key.as_deref() == Some("vram_probe_8")
            && unpooled_full == Some(64),
        format!(
            "ledger MiB {counted:?} (wanted 16), listed {entry:?}, still in the pool {in_pool}, \
             key kept {kept_key}, key of the texture made outside the pool {unpooled_key:?}, its \
             whole size {unpooled_full:?} MiB (wanted 64)"
        ),
    )
}

/// A pool key for the probes' synthetic texture `n`.
#[cfg(feature = "probes")]
fn probe_key(n: u64) -> TexturePoolKey {
    TexturePoolKey {
        name: format!("vram_probe_{n}"),
        provenance: TextureProvenance::Synthetic(n),
        variant: 0,
        frame: 0,
        builder: ImageBuilder::Material,
        blocks_on_gpu: true,
        fitted_side: 8192,
        size: (64, 64),
        clamp: false,
        aniso: 16,
    }
}
