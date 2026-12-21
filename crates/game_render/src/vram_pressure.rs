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
//! 4. Hidden resident cells are evicted, the one used longest ago first.
//!
//! Only when none of that is left do textures in view lose mip levels, in
//! the renderer (`bevy::render::texture::GpuImage`). Each texture the
//! renderer made smaller is noted here (`ReducedTextures`), its bytes are
//! corrected in the ledger, and it is kept out of the texture pool, so that
//! no later area receives the blurred texture as a cache hit.

use std::collections::HashMap;

use bevy::prelude::*;
use kjk_game::scene::{ActiveScenes, CellRenderState, RenderCell, TeardownPolicy};
use kjk_game::video_memory::{self, Pressure};
use kjk_game::vram_pool::{AssetTexturePool, CellVramLedger};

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
/// round. Under `Critical` and `Emergency`, every dormant texture and every
/// hidden cell goes.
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
    if let Some(bytes) = queue.staged_bytes() {
        queue.cancel_active(ledger);
        freed.push(Freed::Staging(bytes));
    }
    let dormant = if pressure == Pressure::Tight {
        let (_, exit) = video_memory::margins(video_memory::usable_limit().unwrap_or(0));
        let short =
            usize::try_from(exit.saturating_sub(video_memory::headroom())).unwrap_or(usize::MAX);
        pool.evict_dormant_to_budget(pool.dormant_bytes().saturating_sub(short))
    } else {
        pool.evict_all_dormant()
    };
    if dormant > 0 {
        freed.push(Freed::Dormant(dormant));
    }
    let hidden: Vec<RenderCell> = ledger
        .unpinned_oldest_first()
        .into_iter()
        .map(RenderCell)
        .filter(|cell| {
            active.primary_cell() != Some(*cell)
                && active
                    .entry(*cell)
                    .is_some_and(|entry| entry.state == CellRenderState::ResidentHidden)
        })
        .collect();
    let take = if pressure == Pressure::Tight {
        1
    } else {
        hidden.len()
    };
    for cell in hidden.into_iter().take(take) {
        if active.evict_cell(cell, true) {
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
}

/// The textures the renderer made smaller, by image, as the main world
/// learned of them (`video_memory::take_reduced`). A texture leaves the
/// list when its image is removed or made again at full size.
#[derive(Resource, Default)]
pub struct ReducedTextures(pub HashMap<AssetId<Image>, ReducedTexture>);

/// Takes the textures the renderer reduced: corrects their bytes in the
/// ledger, keeps them out of the texture pool, and lists them.
pub fn note_reduced(
    reduced: impl IntoIterator<Item = video_memory::Reduced>,
    list: &mut ReducedTextures,
    pool: &mut AssetTexturePool,
    ledger: &mut CellVramLedger,
) {
    for texture in reduced {
        let full_bytes = ledger
            .asset_bytes(texture.id)
            .unwrap_or(texture.bytes as usize);
        ledger.update_asset_bytes(texture.id, texture.bytes as usize);
        pool.invalidate_asset(texture.id);
        let entry = list.0.entry(texture.id).or_insert(ReducedTexture {
            size: texture.size,
            dropped: 0,
            full_bytes,
        });
        entry.size = texture.size;
        entry.dropped = texture.dropped;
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
    mut reduced: ResMut<ReducedTextures>,
    images: Res<Assets<Image>>,
) {
    note_reduced(
        video_memory::take_reduced(),
        &mut reduced,
        &mut pool,
        &mut ledger,
    );
    if let Some(slots) = crate::ray_structures::take_slot_bytes() {
        for (slot, bytes) in slots {
            if ledger.slot(slot).is_some() {
                ledger.set_slot_blas_bytes(slot, bytes);
            }
        }
    }
    if !reduced.0.is_empty() {
        reduced.0.retain(|id, _| images.contains(*id));
    }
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
