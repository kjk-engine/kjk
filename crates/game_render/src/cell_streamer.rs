//! Time- and byte-sliced background GPU texture staging (`CellUploadQueue`)
//! for Milestone 2 World Streaming.
//!
//! Architecture (hardened post-Opus review):
//! - **Read-only on `WarmScene` (`B1`, `H8`):** Reads textures from
//!   `StreamLoader::with_warm_scene_ref(warm_id, ...)` without ever mutating
//!   or stripping CPU pixels and without taking `WarmScene` away from M1's P0
//!   commit path.
//! - **Textures + flipbook frames only (`B2`, `H7`):** Meshes, materials,
//!   cutscene stunt nodes, party composition, and pipeline prewarming remain
//!   authoritative at `spawn_scene` / `prewarm_install` so zero visual or
//!   `LoadCheck` regressions can occur.
//! - **Dual budget + carry-over debt + conservative no-timestamp fallback (`H2`):**
//!   Primary cap is render-thread upload bytes/frame (`8 MiB` idle, `2 MiB`
//!   when GPU load `>= 80%` or GPU timestamps are unavailable); secondary cap
//!   is main-thread creation time (`1500 us` idle, `500 us` throttled).
//! - **Door-pacing hysteresis & 60 s churn cap:** Waits `250 ms` after a
//!   `WarmScene` appears before staging and caps speculative bytes uploaded per
//!   rolling 60 s window at `64 MiB`.
//! - **Strict hardware & lifecycle gates (`H3`, `M7`, `M8`):** Automatically
//!   disabled on Potato, low-VRAM, integrated/unified, unknown-VRAM, non-BC,
//!   low-`MemAvailable`, Studio (`KeepSceneTexturePixels`), active `Loading`,
//!   and minimized windows.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use kjk_game::hardware_budget::{GpuStreamingClass, HardwareBudget};
use kjk_game::scene::{
    BLOCKS_ON_GPU, KeepSceneTexturePixels, SharedImages, current_anisotropy, flipbook_frame_image,
    material_image, texture_flipbook_rate, texture_side,
};
use kjk_game::stream_loader::{CellKey, StreamLoader};
use kjk_game::vram_pool::{
    AssetTexturePool, CellVramLedger, ImageBuilder, StreamSlot, StreamSlotAllocator,
    TexturePoolKey, TextureProvenance, image_vram_bytes, texture_ir_has_pixels,
};

const MIB: usize = 1024 * 1024;

/// Minimum time a `WarmScene` must sit parked before background GPU texture
/// staging begins, filtering out brief brush-pasts near a door trigger.
pub const STAGE_DWELL: Duration = Duration::from_millis(250);

/// Rolling time window for speculative GPU upload churn protection.
pub const CHURN_WINDOW: Duration = Duration::from_secs(60);

/// Maximum speculative GPU bytes uploaded across a rolling 60 s window so
/// oscillating back and forth at a door never thrashes VRAM or PCIe bandwidth.
pub const CHURN_BYTE_CAP: usize = 64 * MIB;

/// GPU pressure ratio (basis points) above which upload budgets throttle down
/// to `upload_budget_bytes_throttled` / `upload_budget_us_throttled`.
pub const GPU_THROTTLE_BPS: u32 = 8000;

/// Maximum consecutive frames skipped by carry-over overshoot debt.
const MAX_DEBT_FRAMES: u32 = 4;

/// One early-uploaded texture or flipbook frame held strongly while its
/// `warm_id` stays live.
#[derive(Clone)]
pub struct StagedTextureHandle {
    pub name: String,
    pub variant: u8,
    pub frame: u16,
    pub handle: Handle<Image>,
    pub bytes: usize,
    pub pool_key: Option<TexturePoolKey>,
    pub provenance: Option<TextureProvenance>,
    pub clamp: bool,
}

struct ActiveStage {
    warm_id: u64,
    slot: StreamSlot,
    key: CellKey,
    aniso: u16,
    blocks_on_gpu: bool,
    fitted_side: u32,
    forget_gen: u64,
    pending_names: Vec<String>,
    next_idx: usize,
    /// `0` = base texture (`frame = 0`), `1..=N` = flipbook frame `next_frame - 1`.
    next_frame: usize,
    staged: Vec<StagedTextureHandle>,
    staged_bytes: usize,
    completed: bool,
}

/// Summary counters exported to `DumpFacts` and M2 probes.
#[derive(Debug, Clone, Default)]
pub struct UploadQueueMetrics {
    pub frames_stepped: u64,
    pub throttled_frames: u64,
    pub debt_skipped_frames: u64,
    pub dwell_skipped_frames: u64,
    pub churn_capped_frames: u64,
    pub textures_uploaded: u64,
    pub textures_pool_hit: u64,
    pub oversized_deferred: u64,
    pub bytes_uploaded: u64,
    pub bytes_discarded: u64,
    pub full_adoptions: u64,
    pub partial_adoptions: u64,
    pub adoptions_reused_textures: u64,
    pub cancellations: u64,
    pub last_frame_us: u64,
    pub last_frame_bytes: usize,
    pub max_frame_us: u64,
    pub max_frame_bytes: usize,
}

/// Outcome returned when `spawn_scene` checks `CellUploadQueue` for matching
/// early-uploaded texture handles.
pub struct AdoptedStage {
    /// Strong handles kept alive until `spawn_scene` attaches them to materials.
    pub handles: Vec<StagedTextureHandle>,
    pub was_complete: bool,
    pub reused_count: usize,
}

/// Budgeted background GPU texture staging queue.
#[derive(Resource, Default)]
pub struct CellUploadQueue {
    active: Option<ActiveStage>,
    carry_debt_frames: u32,
    recent_uploads: VecDeque<(Instant, usize)>,
    recent_upload_bytes: usize,
    pub metrics: UploadQueueMetrics,
}

impl CellUploadQueue {
    /// Cancels and discards any active staged handles immediately, releasing
    /// the slot from `CellVramLedger`.
    pub fn cancel_active(&mut self, ledger: &mut CellVramLedger) {
        if let Some(active) = self.active.take() {
            self.metrics.cancellations += 1;
            self.metrics.bytes_discarded = self
                .metrics
                .bytes_discarded
                .saturating_add(active.staged_bytes as u64);
            ledger.remove_slot(active.slot);
            drop(active.staged);
        }
        self.carry_debt_frames = 0;
    }

    /// Returns whether any texture staging is currently active or ready.
    pub fn has_active(&self) -> bool {
        self.active.is_some()
    }

    /// The bytes of the textures staged so far, while a stage is active.
    pub fn staged_bytes(&self) -> Option<usize> {
        self.active.as_ref().map(|active| active.staged_bytes)
    }

    /// Returns `(warm_id, staged_count, total_textures, completed)` for probes.
    pub fn status(&self) -> Option<(u64, usize, usize, bool)> {
        self.active.as_ref().map(|a| {
            (
                a.warm_id,
                a.staged.len(),
                a.pending_names.len(),
                a.completed,
            )
        })
    }

    /// Rolling 60 s speculative bytes uploaded.
    pub fn recent_churn_bytes(&mut self, now: Instant) -> usize {
        self.prune_churn(now);
        self.recent_upload_bytes
    }

    fn prune_churn(&mut self, now: Instant) {
        while let Some(&(at, bytes)) = self.recent_uploads.front() {
            if now.saturating_duration_since(at) > CHURN_WINDOW {
                self.recent_uploads.pop_front();
                self.recent_upload_bytes = self.recent_upload_bytes.saturating_sub(bytes);
            } else {
                break;
            }
        }
    }

    fn record_churn(&mut self, now: Instant, bytes: usize) {
        if bytes == 0 {
            return;
        }
        self.recent_uploads.push_back((now, bytes));
        self.recent_upload_bytes = self.recent_upload_bytes.saturating_add(bytes);
    }

    /// Adopts any staged handles matching the arriving scene's textures (full
    /// OR partial staging!). Any handle whose provenance, clamp, anisotropy,
    /// `BLOCKS_ON_GPU`, or `fitted_side` no longer matches is safely skipped.
    /// Always clears the active stage and releases its temporary ledger slot
    /// (the caller's new primary slot records all adopted assets).
    pub fn adopt_for_scene(
        &mut self,
        textures: &BTreeMap<String, asset_odyssey::texture::TextureIr>,
        shared: &SharedImages,
        ledger: &mut CellVramLedger,
    ) -> Option<AdoptedStage> {
        let active = self.active.take()?;
        ledger.remove_slot(active.slot);
        self.carry_debt_frames = 0;

        let cur_aniso = current_anisotropy();
        let cur_blocks = BLOCKS_ON_GPU.load(Ordering::Relaxed);
        let cur_side = texture_side();
        let cur_forget = kjk_game::viewer::forget_generation();

        if active.aniso != cur_aniso
            || active.blocks_on_gpu != cur_blocks
            || active.fitted_side != cur_side
            || active.forget_gen != cur_forget
        {
            self.metrics.cancellations += 1;
            self.metrics.bytes_discarded = self
                .metrics
                .bytes_discarded
                .saturating_add(active.staged_bytes as u64);
            return None;
        }

        let mut adopted = Vec::with_capacity(active.staged.len());
        let mut discarded_bytes = 0usize;
        for entry in active.staged {
            let Some(tex) = textures.get(&entry.name) else {
                discarded_bytes = discarded_bytes.saturating_add(entry.bytes);
                continue;
            };
            let live_prov = shared.provenance_of(&entry.name);
            let prov_matches = match (&entry.provenance, &live_prov) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            };
            if !prov_matches || tex.facts.clamp != entry.clamp || !texture_ir_has_pixels(tex) {
                discarded_bytes = discarded_bytes.saturating_add(entry.bytes);
                continue;
            }
            shared.seed_handle(&entry.name, entry.variant, entry.frame, entry.handle.id());
            adopted.push(entry);
        }

        if discarded_bytes > 0 {
            self.metrics.bytes_discarded = self
                .metrics
                .bytes_discarded
                .saturating_add(discarded_bytes as u64);
        }

        let reused_count = adopted.len();
        if reused_count == 0 {
            return None;
        }
        if active.completed {
            self.metrics.full_adoptions += 1;
        } else {
            self.metrics.partial_adoptions += 1;
        }
        self.metrics.adoptions_reused_textures = self
            .metrics
            .adoptions_reused_textures
            .saturating_add(reused_count as u64);
        Some(AdoptedStage {
            handles: adopted,
            was_complete: active.completed,
            reused_count,
        })
    }

    /// Steps one frame of budgeted background texture staging against an
    /// explicit `StreamLoader`, `HardwareBudget`, `GpuStreamingClass`, and
    /// environment state (directly unit- and probe-testable across all 5
    /// hardware profiles).
    #[allow(clippy::too_many_arguments)]
    pub fn step_with_loader(
        &mut self,
        loader: &StreamLoader,
        budget: &HardwareBudget,
        gpu_class: &GpuStreamingClass,
        gpu_pressure_bps: Option<u32>,
        loading_active: bool,
        keep_pixels: bool,
        minimized: bool,
        images: &mut Assets<Image>,
        pool: &mut AssetTexturePool,
        ledger: &mut CellVramLedger,
        slot_alloc: &mut StreamSlotAllocator,
        now: Instant,
    ) {
        self.metrics.last_frame_us = 0;
        self.metrics.last_frame_bytes = 0;

        // Low-RAM safety check: drain dormant pool immediately and cancel any
        // speculative GPU staging when available RAM dips below floor.
        if !budget.has_memory_headroom() {
            pool.evict_all_dormant();
            self.cancel_active(ledger);
            return;
        }

        // Hard safety gates: never stage on Potato, low-VRAM, integrated/unified,
        // unknown VRAM, non-BC, Studio (`KeepSceneTexturePixels`), active
        // foreground `Loading`, or minimized window (when render world stops
        // preparing assets).
        if !gpu_class.allows_background_staging(budget) || keep_pixels {
            self.cancel_active(ledger);
            return;
        }
        if loading_active || minimized {
            return;
        }
        // With a video memory budget to keep to, nothing is staged unless
        // the authority has room to spare (`video_memory::can_stage_texture`).
        // The authority's own rounds drop a stage under pressure
        // (`vram_pressure::free_unseen`).
        if !kjk_game::video_memory::can_stage_texture(0) {
            return;
        }

        let cur_aniso = current_anisotropy();
        let cur_blocks = BLOCKS_ON_GPU.load(Ordering::Relaxed);
        let cur_side = texture_side();
        let cur_forget = kjk_game::viewer::forget_generation();

        // Inspect current parked WarmScene metadata without taking it.
        let Some((warm_id, cell_key, created)) = loader.warm_scene_info() else {
            self.cancel_active(ledger);
            return;
        };

        // Invalidate if warm_id or global upload state changed.
        if let Some(active) = self.active.as_ref()
            && (active.warm_id != warm_id
                || active.aniso != cur_aniso
                || active.blocks_on_gpu != cur_blocks
                || active.fitted_side != cur_side
                || active.forget_gen != cur_forget)
        {
            self.cancel_active(ledger);
        }

        // Wait for door-pacing dwell before starting a brand-new stage.
        if self.active.is_none() {
            if now.saturating_duration_since(created) < STAGE_DWELL {
                self.metrics.dwell_skipped_frames += 1;
                return;
            }
            // Enforce rolling 60 s churn cap before beginning a new stage.
            self.prune_churn(now);
            if self.recent_upload_bytes >= CHURN_BYTE_CAP {
                self.metrics.churn_capped_frames += 1;
                return;
            }
            let Some(names) = loader.with_warm_scene_ref(warm_id, |scene, _| {
                scene
                    .textures
                    .keys()
                    .filter(|name| scene.images.provenance_of(name).is_some())
                    .cloned()
                    .collect::<Vec<String>>()
            }) else {
                return;
            };
            let slot = slot_alloc.allocate();
            ledger.touch_slot(slot, false);
            self.active = Some(ActiveStage {
                warm_id,
                slot,
                key: cell_key,
                aniso: cur_aniso,
                blocks_on_gpu: cur_blocks,
                fitted_side: cur_side,
                forget_gen: cur_forget,
                pending_names: names,
                next_idx: 0,
                next_frame: 0,
                staged: Vec::new(),
                staged_bytes: 0,
                completed: false,
            });
        }

        // Nothing left to upload if already complete.
        if self.active.as_ref().is_some_and(|a| a.completed) {
            return;
        }

        // Carry-over overshoot debt: skip frames proportionally after an
        // oversized texture or slow slice so rolling upload rate stays smooth.
        if self.carry_debt_frames > 0 {
            self.carry_debt_frames -= 1;
            self.metrics.debt_skipped_frames += 1;
            return;
        }

        // Rolling 60 s churn cap check during active upload.
        self.prune_churn(now);
        if self.recent_upload_bytes >= CHURN_BYTE_CAP {
            self.metrics.churn_capped_frames += 1;
            return;
        }

        // Without a video memory budget, check the soft VRAM budget watermark
        // (85%): drain dormant pool first, then pause staging if still over
        // watermark.
        let soft_budget = gpu_class.effective_soft_vram_budget(budget);
        let watermark = (soft_budget as u128 * 85 / 100) as usize;
        if !kjk_game::video_memory::active() && ledger.total_tracked_vram_bytes(pool) >= watermark {
            pool.evict_all_dormant();
            if ledger.total_tracked_vram_bytes(pool) >= watermark {
                return;
            }
        }

        // Select frame budget: missing timestamps (`None`) OR pressure >= 80%
        // use conservative throttled limits (never full blast without timestamps).
        let throttled = match gpu_pressure_bps {
            None => true,
            Some(bps) => bps >= GPU_THROTTLE_BPS,
        };
        let (max_us, max_bytes) = if throttled {
            self.metrics.throttled_frames += 1;
            (
                u64::from(budget.upload_budget_us_throttled),
                budget.upload_budget_bytes_throttled,
            )
        } else {
            (
                u64::from(budget.upload_budget_us_normal),
                budget.upload_budget_bytes_normal,
            )
        };

        self.metrics.frames_stepped += 1;
        let frame_started = Instant::now();
        let mut frame_bytes = 0usize;
        let mut units_done = 0usize;

        // Upload textures / flipbook frames one atomic unit at a time while
        // holding the WarmScene lock ONLY for the single texture being built.
        loop {
            let (target_warm_id, slot, name, frame_step) = {
                let Some(active) = self.active.as_mut() else {
                    break;
                };
                if active.next_idx >= active.pending_names.len() {
                    active.completed = true;
                    break;
                }
                (
                    active.warm_id,
                    active.slot,
                    active.pending_names[active.next_idx].clone(),
                    active.next_frame,
                )
            };

            enum UnitAction {
                Uploaded(
                    Box<StagedTextureHandle>,
                    bool, /*was_hit*/
                    bool, /*more_frames*/
                ),
                Skip {
                    more_frames: bool,
                },
                DeferOversized {
                    more_frames: bool,
                },
                StopFrame,
                WarmGone,
            }

            let action = loader
                .with_warm_scene_ref(target_warm_id, |scene, _| {
                    let Some(tex) = scene.textures.get(&name) else {
                        return UnitAction::Skip { more_frames: false };
                    };
                    if !texture_ir_has_pixels(tex) {
                        return UnitAction::Skip { more_frames: false };
                    }
                    let Some(prov) = scene.images.provenance_of(&name) else {
                        return UnitAction::Skip { more_frames: false };
                    };
                    let fb_count = texture_flipbook_rate(tex).map_or(0, |(c, _)| c);
                    let frame_u16 = frame_step as u16;
                    let more_frames = frame_step < fb_count;

                    let pkey = TexturePoolKey {
                        name: name.to_ascii_lowercase(),
                        provenance: prov.clone(),
                        variant: 0,
                        frame: frame_u16,
                        builder: ImageBuilder::Material,
                        blocks_on_gpu: cur_blocks,
                        fitted_side: cur_side,
                        clamp: tex.facts.clamp,
                        aniso: cur_aniso,
                    };

                    if let Some((handle, bytes)) = pool.lookup(&pkey, images) {
                        return UnitAction::Uploaded(
                            Box::new(StagedTextureHandle {
                                name: name.clone(),
                                variant: 0,
                                frame: frame_u16,
                                handle,
                                bytes,
                                pool_key: Some(pkey),
                                provenance: Some(prov),
                                clamp: tex.facts.clamp,
                            }),
                            true,
                            more_frames,
                        );
                    }

                    // H2: Estimate GPU upload bytes BEFORE building the image
                    // so a single oversized texture (e.g. 12 MiB 2K cubemap)
                    // never exceeds `max_bytes` in a gameplay frame, and a
                    // second texture never pushes `frame_bytes` past `max_bytes`.
                    let est_bytes = if frame_step == 0 {
                        kjk_game::vram_pool::texture_ir_gpu_bytes(
                            tex,
                            ImageBuilder::Material,
                            cur_blocks,
                            cur_side,
                        )
                    } else if let Some(mips) = tex.frame_mips.get(frame_step - 1) {
                        if mips.is_empty() || mips[0].is_empty() {
                            return UnitAction::Skip { more_frames };
                        }
                        if cur_blocks
                            || matches!(
                                tex.encoding,
                                asset_odyssey::texture::Encoding::Rgba8
                                    | asset_odyssey::texture::Encoding::Rgba16Float
                            )
                        {
                            mips.iter().map(Vec::len).sum()
                        } else {
                            // Decoded RGBA8 estimate for a 2D flipbook frame.
                            let mut w = tex.width.max(1);
                            let mut h = tex.height.max(1);
                            let mut total = 0usize;
                            for _ in 0..mips.len() {
                                total = total.saturating_add((w as usize) * (h as usize) * 4);
                                w = (w / 2).max(1);
                                h = (h / 2).max(1);
                            }
                            total
                        }
                    } else {
                        return UnitAction::Skip { more_frames: false };
                    };

                    if est_bytes > max_bytes {
                        // Leave oversized assets to the synchronous load path
                        // instead of hitching a gameplay frame.
                        return UnitAction::DeferOversized { more_frames };
                    }
                    if units_done >= 1 && frame_bytes.saturating_add(est_bytes) > max_bytes {
                        // Do not exceed `max_bytes` in this frame; continue next frame.
                        return UnitAction::StopFrame;
                    }
                    // A texture the card has no room for is not staged: it
                    // would only be made smaller or refused. The room was
                    // read at the start of the frame, so the textures staged
                    // earlier in this frame count against it too.
                    if !kjk_game::video_memory::can_stage_texture(
                        frame_bytes.saturating_add(est_bytes) as u64,
                    ) {
                        return UnitAction::StopFrame;
                    }

                    let img = if frame_step == 0 {
                        material_image(tex)
                    } else if let Some(mips) = tex.frame_mips.get(frame_step - 1) {
                        if mips.is_empty() || mips[0].is_empty() {
                            return UnitAction::Skip { more_frames };
                        }
                        flipbook_frame_image(tex, mips)
                    } else {
                        return UnitAction::Skip { more_frames: false };
                    };
                    let bytes = image_vram_bytes(&img);
                    let handle = images.add(img);
                    kjk_game::video_memory::note_pending(handle.id(), bytes);
                    pool.register_live(pkey.clone(), handle.id(), bytes);
                    UnitAction::Uploaded(
                        Box::new(StagedTextureHandle {
                            name: name.clone(),
                            variant: 0,
                            frame: frame_u16,
                            handle,
                            bytes,
                            pool_key: Some(pkey),
                            provenance: Some(prov),
                            clamp: tex.facts.clamp,
                        }),
                        false,
                        more_frames,
                    )
                })
                .unwrap_or(UnitAction::WarmGone);

            match action {
                UnitAction::WarmGone => {
                    self.cancel_active(ledger);
                    break;
                }
                UnitAction::StopFrame => {
                    break;
                }
                UnitAction::DeferOversized { more_frames } => {
                    self.metrics.oversized_deferred += 1;
                    if let Some(active) = self.active.as_mut() {
                        if more_frames {
                            active.next_frame += 1;
                        } else {
                            active.next_idx += 1;
                            active.next_frame = 0;
                        }
                    }
                }
                UnitAction::Skip { more_frames } => {
                    if let Some(active) = self.active.as_mut() {
                        if more_frames {
                            active.next_frame += 1;
                        } else {
                            active.next_idx += 1;
                            active.next_frame = 0;
                        }
                    }
                }
                UnitAction::Uploaded(entry, was_hit, more_frames) => {
                    let entry = *entry;
                    let bytes = entry.bytes;
                    ledger.record_slot_texture(slot, entry.handle.id(), bytes);
                    if let Some(active) = self.active.as_mut() {
                        active.staged_bytes = active.staged_bytes.saturating_add(bytes);
                        active.staged.push(entry);
                        if more_frames {
                            active.next_frame += 1;
                        } else {
                            active.next_idx += 1;
                            active.next_frame = 0;
                        }
                    }
                    if was_hit {
                        self.metrics.textures_pool_hit += 1;
                    } else {
                        self.metrics.textures_uploaded += 1;
                        self.metrics.bytes_uploaded =
                            self.metrics.bytes_uploaded.saturating_add(bytes as u64);
                        frame_bytes = frame_bytes.saturating_add(bytes);
                        self.record_churn(now, bytes);
                    }
                    units_done += 1;
                }
            }

            let elapsed_us = frame_started.elapsed().as_micros() as u64;
            if units_done >= 1 && (elapsed_us >= max_us || frame_bytes >= max_bytes) {
                // Compute proportional carry-over debt if a single huge asset
                // overshot the byte or time budget.
                let byte_ratio = if max_bytes > 0 && frame_bytes > max_bytes {
                    ((frame_bytes - max_bytes) / max_bytes.max(1)) as u32 + 1
                } else {
                    0
                };
                let time_ratio = if max_us > 0 && elapsed_us > max_us.saturating_mul(2) {
                    ((elapsed_us - max_us) / max_us.max(1)) as u32
                } else {
                    0
                };
                let debt = byte_ratio.max(time_ratio).min(MAX_DEBT_FRAMES);
                self.carry_debt_frames = self.carry_debt_frames.max(debt);
                break;
            }
            if self.recent_upload_bytes >= CHURN_BYTE_CAP {
                self.metrics.churn_capped_frames += 1;
                break;
            }
        }

        let elapsed_us = frame_started.elapsed().as_micros() as u64;
        self.metrics.last_frame_us = elapsed_us;
        self.metrics.last_frame_bytes = frame_bytes;
        self.metrics.max_frame_us = self.metrics.max_frame_us.max(elapsed_us);
        self.metrics.max_frame_bytes = self.metrics.max_frame_bytes.max(frame_bytes);
    }

    pub fn facts_json(&self) -> serde_json::Value {
        serde_json::json!({
            "active_warm_id": self.active.as_ref().map(|a| a.warm_id),
            "active_module": self.active.as_ref().and_then(|a| a.key.module_name()),
            "active_cell": self.active.as_ref().map(|a| a.key.to_string()),
            "active_completed": self.active.as_ref().is_some_and(|a| a.completed),
            "active_staged_count": self.active.as_ref().map_or(0, |a| a.staged.len()),
            "frames_stepped": self.metrics.frames_stepped,
            "throttled_frames": self.metrics.throttled_frames,
            "debt_skipped_frames": self.metrics.debt_skipped_frames,
            "dwell_skipped_frames": self.metrics.dwell_skipped_frames,
            "churn_capped_frames": self.metrics.churn_capped_frames,
            "textures_uploaded": self.metrics.textures_uploaded,
            "textures_pool_hit": self.metrics.textures_pool_hit,
            "oversized_deferred": self.metrics.oversized_deferred,
            "bytes_uploaded": self.metrics.bytes_uploaded,
            "bytes_discarded": self.metrics.bytes_discarded,
            "full_adoptions": self.metrics.full_adoptions,
            "partial_adoptions": self.metrics.partial_adoptions,
            "adoptions_reused_textures": self.metrics.adoptions_reused_textures,
            "cancellations": self.metrics.cancellations,
            "max_frame_us": self.metrics.max_frame_us,
            "max_frame_bytes": self.metrics.max_frame_bytes,
        })
    }
}

/// Bevy `Update` system advancing [`CellUploadQueue`] against the global
/// `StreamLoader` (no-op if `StreamLoader` was never initialized).
#[allow(clippy::too_many_arguments)]
pub(crate) fn tick_cell_upload_queue(
    mut queue: ResMut<CellUploadQueue>,
    gpu_class: Res<GpuStreamingClass>,
    gpu_load: Option<Res<kjk_game::GpuLoad>>,
    loading: Option<Res<kjk_game::sim_host::Loading>>,
    keep_pixels: Option<Res<KeepSceneTexturePixels>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut images: ResMut<Assets<Image>>,
    mut pool: ResMut<AssetTexturePool>,
    mut ledger: ResMut<CellVramLedger>,
    mut slot_alloc: ResMut<StreamSlotAllocator>,
) {
    ledger.advance_frame();
    let Some(loader) = StreamLoader::try_global() else {
        return;
    };
    let budget = HardwareBudget::current();
    let loading_active = loading.is_some_and(|l| l.active);
    let minimized = windows
        .iter()
        .next()
        .is_some_and(|w| w.physical_width() == 0 || w.physical_height() == 0);
    let pressure_bps = kjk_game::gpu_pressure_bps(gpu_load.as_deref());

    queue.step_with_loader(
        loader,
        budget,
        &gpu_class,
        pressure_bps,
        loading_active,
        keep_pixels.is_some(),
        minimized,
        &mut images,
        &mut pool,
        &mut ledger,
        &mut slot_alloc,
        Instant::now(),
    );
}

/// Watches `AssetEvent<Image>` so any in-place image modification (`Modified`)
/// immediately invalidates its entry in [`AssetTexturePool`] (`B3`).
pub(crate) fn watch_modified_images(
    mut events: MessageReader<AssetEvent<Image>>,
    mut pool: ResMut<AssetTexturePool>,
) {
    pool.drain_mutations();
    for event in events.read() {
        if let AssetEvent::Modified { id } = event {
            pool.invalidate_asset(*id);
        }
    }
}

/// Aborts any in-flight or parked GPU texture staging and clears queued
/// cell teardowns on scene teardown (`M7`, `H4`).
pub(crate) fn abort_on_uninstall(world: &mut World) {
    world.resource_scope(|world, mut queue: Mut<CellUploadQueue>| {
        if let Some(mut ledger) = world.get_resource_mut::<CellVramLedger>() {
            queue.cancel_active(&mut ledger);
        } else {
            queue.active = None;
            queue.carry_debt_frames = 0;
        }
    });
    if let Some(mut teardown) = world.get_resource_mut::<CellTeardownQueue>() {
        teardown.clear_on_uninstall();
    }
    if let Some(mut dead) = world.get_resource_mut::<crate::ray_structures::DeadRaySlots>() {
        dead.0.clear();
    }
}

// ---------------------------------------------------------------------------
// Milestone 3 — Hardened CellTeardownQueue (`H4`, `H5`)
// ---------------------------------------------------------------------------

struct ActiveTeardown {
    cell: kjk_game::scene::RenderCell,
    slot: StreamSlot,
    /// Entities ordered bottom-up (leaves first, root last) so every
    /// `pop_front()` + `try_despawn()` removes one leaf in O(1) without an
    /// unbounded recursive child cascade (`H4`).
    entities: VecDeque<Entity>,
    static_handles: Vec<kjk_game::scene::CellStaticHandle>,
    immediate: bool,
}

/// Summary counters exported to `DumpFacts` and M3 teardown spikes.
#[derive(Debug, Clone, Default)]
pub struct TeardownMetrics {
    pub cells_enqueued: u64,
    pub cells_completed: u64,
    pub entities_despawned: u64,
    pub frames_sliced: u64,
    pub last_frame_entities: usize,
    pub max_frame_entities: usize,
    pub last_frame_us: u64,
    pub max_frame_us: u64,
    pub aborts_on_uninstall: u64,
}

/// Bounded, bottom-up per-cell entity teardown queue (`H4`, `H5`).
///
/// Invariants:
/// - **Frame 0 hide & prune:** Root is immediately hidden + marked
///   `DormantCell`, `SceneRoot` is stripped, `AnimatedMaterials` /
///   `ModeSwapped` for that cell are eagerly pruned, and `slot` is inserted
///   into `DeadRaySlots` so RT drops it immediately without rebuilding during
///   sliced teardown.
/// - **Bottom-up leaf order:** Descendants are collected post-order (children
///   before parents) so `max_entities_per_frame` counts true despawned entities
///   rather than 1 room root hiding 200 children.
/// - **Deferred VRAM release:** `CellVramLedger::remove_slot` and
///   `AssetTexturePool::offer_departing_static` run ONLY once every entity of
///   that cell has finished despawning, preventing VRAM under-reporting.
/// - **Synchronous `replace_previous`:** Loading-screen swaps (`immediate: true`)
///   always drain in 1 frame on every tier (preserving Potato peak VRAM).
#[derive(Resource, Default)]
pub struct CellTeardownQueue {
    queue: VecDeque<ActiveTeardown>,
    pub metrics: TeardownMetrics,
}

impl CellTeardownQueue {
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub fn pending_cells(&self) -> usize {
        self.queue.len()
    }

    pub fn pending_entities(&self) -> usize {
        self.queue.iter().map(|t| t.entities.len()).sum()
    }

    pub fn is_draining_cell(&self, cell: kjk_game::scene::RenderCell) -> bool {
        self.queue.iter().any(|t| t.cell == cell)
    }

    pub fn clear_on_uninstall(&mut self) {
        if !self.queue.is_empty() {
            self.metrics.aborts_on_uninstall += 1;
            self.queue.clear();
        }
    }

    pub fn facts_json(&self) -> serde_json::Value {
        serde_json::json!({
            "pending_cells": self.pending_cells(),
            "pending_entities": self.pending_entities(),
            "cells_enqueued": self.metrics.cells_enqueued,
            "cells_completed": self.metrics.cells_completed,
            "entities_despawned": self.metrics.entities_despawned,
            "frames_sliced": self.metrics.frames_sliced,
            "last_frame_entities": self.metrics.last_frame_entities,
            "max_frame_entities": self.metrics.max_frame_entities,
            "last_frame_us": self.metrics.last_frame_us,
            "max_frame_us": self.metrics.max_frame_us,
            "aborts_on_uninstall": self.metrics.aborts_on_uninstall,
        })
    }
}

/// Collects every entity owned by `cell` (its `root` subtree + any loose
/// `CellMember(cell)` entities) in bottom-up post-order so despawning from the
/// front removes leaves before their parents (`H4`).
fn collect_cell_entities_bottom_up(
    cell: kjk_game::scene::RenderCell,
    root: Option<Entity>,
    members: &Query<(Entity, &kjk_game::scene::CellMember)>,
    children_q: &Query<&Children>,
) -> VecDeque<Entity> {
    let mut visited = std::collections::HashSet::new();
    let mut post_order = VecDeque::new();
    let mut stack: Vec<(Entity, bool)> = Vec::new();
    if let Some(root) = root {
        stack.push((root, false));
    }
    for (entity, member) in members {
        if member.0 == cell {
            stack.push((entity, false));
        }
    }
    while let Some((entity, expanded)) = stack.pop() {
        if expanded {
            post_order.push_back(entity);
            continue;
        }
        if !visited.insert(entity) {
            continue;
        }
        stack.push((entity, true));
        if let Ok(kids) = children_q.get(entity) {
            for kid in kids.iter() {
                if !visited.contains(&kid) {
                    stack.push((kid, false));
                }
            }
        }
    }
    post_order
}

/// Completes a finished cell's VRAM release: removes `slot` from
/// `CellVramLedger`, removes `slot` from `DeadRaySlots`, and offers its
/// still-live static textures to `AssetTexturePool` (0 bytes on Potato /
/// low-VRAM / iGPU / Studio).
#[allow(clippy::too_many_arguments)]
fn finish_cell_vram_release(
    slot: StreamSlot,
    static_handles: Vec<kjk_game::scene::CellStaticHandle>,
    active: &kjk_game::scene::ActiveScenes,
    images: &mut Assets<Image>,
    pool: Option<&mut AssetTexturePool>,
    ledger: Option<&mut CellVramLedger>,
    gpu_class: Option<&GpuStreamingClass>,
    bypass_pool: bool,
    dead_slots: Option<&mut crate::ray_structures::DeadRaySlots>,
    reduced: Option<&crate::vram_pressure::ReducedTextures>,
) {
    if let Some(ledger) = ledger
        && slot != StreamSlot(0)
    {
        ledger.remove_slot(slot);
    }
    if let Some(dead) = dead_slots {
        dead.0.remove(&slot);
    }
    let Some(pool) = pool else {
        return;
    };
    if bypass_pool {
        return;
    }
    let budget = HardwareBudget::current();
    let dormant_budget = kjk_game::video_memory::dormant_allowance(
        gpu_class.map_or(0, |gpu| gpu.effective_dormant_pool_bytes(budget)),
    );
    let has_headroom = budget.has_memory_headroom();
    if dormant_budget > 0 && has_headroom && !static_handles.is_empty() {
        let mut live_ids: std::collections::BTreeSet<AssetId<Image>> =
            std::collections::BTreeSet::new();
        for (_, entry) in active.iter() {
            if let Some(area) = &entry.area_data {
                for (_, id, _) in &area.static_handles {
                    live_ids.insert(*id);
                }
            }
        }
        let offered = static_handles
            .into_iter()
            .filter(|(_, id, _)| !live_ids.contains(id))
            // A texture made smaller to fit stays out of the pool, so that
            // the next area that shares it makes it again at full size.
            .filter(|(_, id, _)| reduced.is_none_or(|reduced| !reduced.0.contains_key(id)))
            .filter_map(|(pk, id, bytes)| {
                let h = images.get_strong_handle(id)?;
                Some((pk, h, bytes))
            })
            .collect();
        pool.offer_departing_static(offered, dormant_budget, has_headroom);
    } else {
        pool.offer_departing_static(Vec::new(), 0, has_headroom);
    }
    pool.prune_dead_live(images);
}

/// Set once the entities of the areas that leave are asked to go
/// (`tick_cell_teardown_queue`). An area change also sweeps the loose
/// entities of the scene, so whatever spawns those for the new area runs
/// after this.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellsTornDown;

/// Consumes `ActiveScenes::take_pending_teardowns()` and advances
/// [`CellTeardownQueue`] according to [`kjk_game::scene::TeardownPolicy`].
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn tick_cell_teardown_queue(
    mut commands: Commands,
    mut active: ResMut<kjk_game::scene::ActiveScenes>,
    mut queue: ResMut<CellTeardownQueue>,
    policy: Option<Res<kjk_game::scene::TeardownPolicy>>,
    (members, awake): (
        Query<(Entity, &kjk_game::scene::CellMember)>,
        Query<(Entity, &kjk_game::scene::CellMember), Without<kjk_game::scene::DormantCell>>,
    ),
    orphan_scene: Query<
        Entity,
        (
            With<kjk_game::scene::SceneEntity>,
            Without<kjk_game::scene::CellMember>,
            Without<kjk_game::scene::CellSceneRoot>,
        ),
    >,
    children_q: Query<&Children>,
    mut animated: Option<ResMut<crate::spawn::AnimatedMaterials>>,
    mut dead_slots: Option<ResMut<crate::ray_structures::DeadRaySlots>>,
    mut images: ResMut<Assets<Image>>,
    mut pool: Option<ResMut<AssetTexturePool>>,
    mut ledger: Option<ResMut<CellVramLedger>>,
    gpu_class: Option<Res<GpuStreamingClass>>,
    keep_pixels: Option<Res<KeepSceneTexturePixels>>,
    mut facts: Option<ResMut<console::DumpFacts>>,
    reduced: Option<Res<crate::vram_pressure::ReducedTextures>>,
) {
    let pending = if active.has_pending_teardowns() {
        active.bypass_change_detection().take_pending_teardowns()
    } else {
        Vec::new()
    };
    let mut had_immediate_replace = false;
    for item in pending {
        if item.immediate {
            had_immediate_replace = true;
        }
        // Frame 0: immediately hide root, tag DormantCell, strip SceneRoot.
        if let Some(root) = item.root {
            commands
                .entity(root)
                .try_insert((Visibility::Hidden, kjk_game::scene::DormantCell))
                .try_remove::<kjk_game::scene::SceneRoot>();
        }
        // Frame 0: eagerly prune cell's AnimatedMaterials & ModeSwapped so no
        // stale entries survive or get touched by a mid-teardown LightingMode switch.
        if let Some(animated) = animated.as_deref_mut() {
            animated.prune_cell(item.cell);
        }
        // Frame 0: drop slot from RT immediately so gather_rooms/props never
        // rebuild its BLASes while entities are despawned across frames (`H4`).
        if let Some(dead) = dead_slots.as_deref_mut()
            && item.slot != StreamSlot(0)
        {
            dead.0.insert(item.slot);
        }
        let entities = collect_cell_entities_bottom_up(item.cell, item.root, &members, &children_q);
        // Frame 0 (`M5`): mark EVERY member of the departing cell `DormantCell`
        // so `SceneModel`, `RayRoom`, and `Blade` queries filtered by
        // `Without<DormantCell>` skip them immediately during sliced teardown.
        // A cell that was hidden before is marked already.
        if !item.immediate {
            for (entity, _) in (awake.iter()).filter(|(_, member)| member.0 == item.cell) {
                commands
                    .entity(entity)
                    .try_insert(kjk_game::scene::DormantCell);
            }
        }
        queue.metrics.cells_enqueued += 1;
        queue.queue.push_back(ActiveTeardown {
            cell: item.cell,
            slot: item.slot,
            entities,
            static_handles: item.static_handles,
            immediate: item.immediate,
        });
    }

    // Safety net (`H1`): on an immediate primary-replace teardown, sweep any
    // unparented `SceneEntity` that lacks `CellMember` (e.g. `sever_fx`,
    // `blade_debug`) so no leftover entities survive a module change.
    if had_immediate_replace {
        for entity in &orphan_scene {
            commands.entity(entity).try_despawn();
        }
    }

    if queue.queue.is_empty() {
        queue.metrics.last_frame_entities = 0;
        queue.metrics.last_frame_us = 0;
        active.bypass_change_detection().note_draining(0);
        return;
    }

    let policy = crate::vram_pressure::teardown_policy(
        policy
            .as_deref()
            .copied()
            .unwrap_or(kjk_game::scene::TeardownPolicy::Immediate),
        kjk_game::video_memory::pressure(),
    );
    let started = Instant::now();
    let mut despawned_this_frame = 0usize;
    let mut hit_slice_cap = false;

    // Drain all `immediate` items FIRST (`M4`) so a loading-screen swap never
    // waits behind a sliced background eviction queued ahead of it.
    let mut deferred_sliced = VecDeque::new();
    while let Some(mut item) = queue.queue.pop_front() {
        if item.immediate || matches!(policy, kjk_game::scene::TeardownPolicy::Immediate) {
            let count = item.entities.len();
            for entity in item.entities.drain(..) {
                commands.entity(entity).try_despawn();
            }
            despawned_this_frame += count;
            finish_cell_vram_release(
                item.slot,
                item.static_handles,
                &active,
                &mut images,
                pool.as_deref_mut(),
                ledger.as_deref_mut(),
                gpu_class.as_deref(),
                keep_pixels.is_some(),
                dead_slots.as_deref_mut(),
                reduced.as_deref(),
            );
            queue.metrics.cells_completed += 1;
        } else {
            deferred_sliced.push_back(item);
        }
    }
    queue.queue = deferred_sliced;

    // Now spend the per-frame budget on sliced background teardowns.
    while let Some(front) = queue.queue.front_mut() {
        let (max_entities, max_us) = match policy {
            kjk_game::scene::TeardownPolicy::Sliced {
                max_entities_per_frame,
                max_us_per_frame,
            } => (max_entities_per_frame.max(1), max_us_per_frame),
            kjk_game::scene::TeardownPolicy::Immediate => (usize::MAX, u64::MAX),
        };
        while despawned_this_frame < max_entities && !front.entities.is_empty() {
            if despawned_this_frame > 0 && started.elapsed().as_micros() as u64 >= max_us {
                hit_slice_cap = true;
                break;
            }
            let Some(entity) = front.entities.pop_front() else {
                break;
            };
            commands.entity(entity).try_despawn();
            despawned_this_frame += 1;
        }
        if !front.entities.is_empty() {
            hit_slice_cap = true;
            break;
        }

        // Re-check for any late-spawned `CellMember(front.cell)` entities that
        // arrived after Frame 0 (`M6`) before completing the teardown.
        let mut late_despawned = false;
        let late = collect_cell_entities_bottom_up(front.cell, None, &members, &children_q);
        // Only enqueue late entities that weren't just queued for despawn on
        // this tick (checking membership against already-queued commands isn't
        // needed if we only re-check when `despawned_this_frame == 0`, i.e. on
        // a tick where commands from prior frames have been applied).
        if despawned_this_frame == 0 && !late.is_empty() {
            for &entity in &late {
                commands
                    .entity(entity)
                    .try_insert(kjk_game::scene::DormantCell);
            }
            front.entities = late;
            late_despawned = true;
        }
        if late_despawned {
            continue;
        }

        let done = queue.queue.pop_front().expect("front exists");
        finish_cell_vram_release(
            done.slot,
            done.static_handles,
            &active,
            &mut images,
            pool.as_deref_mut(),
            ledger.as_deref_mut(),
            gpu_class.as_deref(),
            keep_pixels.is_some(),
            dead_slots.as_deref_mut(),
            reduced.as_deref(),
        );
        queue.metrics.cells_completed += 1;
    }

    let draining = queue.pending_cells();
    active.bypass_change_detection().note_draining(draining);
    let elapsed_us = started.elapsed().as_micros() as u64;
    queue.metrics.entities_despawned += despawned_this_frame as u64;
    queue.metrics.last_frame_entities = despawned_this_frame;
    queue.metrics.max_frame_entities = queue.metrics.max_frame_entities.max(despawned_this_frame);
    queue.metrics.last_frame_us = elapsed_us;
    queue.metrics.max_frame_us = queue.metrics.max_frame_us.max(elapsed_us);
    if hit_slice_cap {
        queue.metrics.frames_sliced += 1;
    }
    if let Some(facts) = facts.as_deref_mut() {
        facts.0.insert("teardown_queue".into(), queue.facts_json());
        if let Some(pool) = pool.as_deref() {
            facts.0.insert("texture_pool".into(), pool.facts_json());
            if let Some(ledger) = ledger.as_deref() {
                facts
                    .0
                    .insert("vram_ledger".into(), ledger.facts_json(pool));
            }
        }
    }
}
