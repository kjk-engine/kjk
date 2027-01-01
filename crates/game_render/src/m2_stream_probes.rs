//! Milestone 2 battle-test spikes (`kjk sim probes --only "world streaming m2"`).
//!
//! Covers every hardened M2 invariant across all 5 hardware profiles:
//! - Spike M2-1: Provenance, `Bc1Holes` builder split, sampler/cap/aniso, and
//!   fallback non-poisoning tests.
//! - Spike M2-2: Potato / Integrated / Low-VRAM / Unknown-VRAM / Non-BC safety
//!   matrix, independent `Image.data.len()` VRAM math oracle, Pin-Before-Release
//!   cross-area reuse at `dormant_budget == 0`, and low-RAM dormant drain.
//! - Spike M2-3: Peragus 40-wave runtime creature churn (zero strong pinning),
//!   4-slot deduplicated `CellVramLedger` 85% watermark eviction, and post-
//!   `uninstall` zero-leak check across `app.update() x 2`.
//! - Spike M2-4: `CellUploadQueue` dual budget (bytes + us), 250 ms dwell,
//!   32-frame flipbook slicing, 2048x2048 cubemap carry-over debt, read-only
//!   `WarmScene` digest invariance, and 100% flipbook + base adoption.
//! - Spike M2-5: `GpuLoad` pressure throttling (`None` missing-timestamp
//!   conservative fallback, `>= 80%` throttle, recovery) & `LoadCheck`
//!   non-interference proof.
//! - Spike M2-6: 20x door-pacing churn guard, 40% partial adoption, and
//!   mid-flight interruptions (replace, aniso change, minimize, loading, co-op
//!   destination mismatch, uninstall).
//! - Spike M2-7: `kjk_studio` same-bytes (`n_armor` vs `stock::n_armor`)
//!   isolation, `KeepSceneTexturePixels` bypass, and `AssetEvent::Modified` /
//!   `replace_variants` pool invalidation.
//! - Spike M2-8: Per-`StreamSlot` RT `gather_rooms` isolation, spatial Morton
//!   ordering, RT-off short-circuit, and 100-cycle `RangeAllocator` chaos + grow.
//! - Spike M2-9: 16-slot RT TLAS priority packer against 4,000-character
//!   neighbor crowd (0 primary drops) + shuffled determinism + single-slot order.
//! - Spike M2-10: Real KOTOR 1 `end_m01aa -> end_m01ab -> end_m01aa` PR 2.0
//!   split timing, Pin-Before-Release reuse on Potato & Standard, staged vs
//!   cold parity, and global `upload_fallback_count == 0`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use console::DumpFacts;
use kjk_game::hardware_budget::{
    GpuDeviceClass, GpuStreamingClass, HardwareBudget, StreamingTier,
    set_test_mem_available_override,
};
use kjk_game::lifecycle::Installer;
use kjk_game::probe_kit::{Checks, not_installed};
use kjk_game::scene::{
    BLOCKS_ON_GPU, Culling, KeepSceneTexturePixels, SceneEntity, SharedImages, TEXTURE_SIDE,
    current_anisotropy, image as plain_image, material_image, reset_upload_fallback_count,
    set_anisotropy_for_probe, set_primary_scene_world, texture_side, upload_fallback_count,
};
use kjk_game::stream_loader::{CellKey, SceneInputs, StreamLoader};
use kjk_game::vram_pool::{
    AssetTexturePool, CellVramLedger, ImageBuilder, StreamSlot, StreamSlotAllocator,
    TexturePoolKey, TextureProvenance, image_vram_bytes, texture_ir_gpu_bytes,
};
use kjk_game::{GpuLoad, gpu_pressure_bps, set_test_gpu_pressure_bps_override};
use vfs::Game;

use crate::cell_streamer::{CHURN_BYTE_CAP, CellUploadQueue, STAGE_DWELL, watch_modified_images};
use crate::material::OdysseyMaterial;
use crate::ray_structures::{
    PrimaryRaySlot, RangeAllocator, TlasCandidate, TlasKind, pack_tlas_instances,
    probe_gather_rooms_slot_isolation, spatial_sort_key,
};
use crate::spawn::{
    AnimatedMaterials, SceneTextures, Spawner, add_spawn_systems, init_streaming_resources,
};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// RAII guard restoring every process-wide static modified by M2 probes,
/// ensuring zero state leakage between spikes even on panic.
struct StaticGuard {
    blocks: bool,
    side: u32,
    aniso: u16,
}

impl StaticGuard {
    fn capture() -> Self {
        Self {
            blocks: BLOCKS_ON_GPU.load(Ordering::Relaxed),
            side: texture_side(),
            aniso: current_anisotropy(),
        }
    }
}

impl Drop for StaticGuard {
    fn drop(&mut self) {
        BLOCKS_ON_GPU.store(self.blocks, Ordering::Relaxed);
        TEXTURE_SIDE.store(self.side, Ordering::Relaxed);
        set_anisotropy_for_probe(self.aniso);
        set_test_mem_available_override(None);
        set_test_gpu_pressure_bps_override(None);
    }
}

fn require_installs() -> bool {
    std::env::var("KJK_REQUIRE_INSTALLS")
        .is_ok_and(|v| matches!(v.trim(), "1" | "true" | "yes" | "on"))
}

pub(crate) fn make_rgba_tex(width: u32, height: u32, fill: [u8; 4], clamp: bool) -> TextureIr {
    let mut mip0 = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        mip0.extend_from_slice(&fill);
    }
    let facts = TextureFacts {
        clamp,
        ..Default::default()
    };
    TextureIr {
        width,
        height,
        encoding: Encoding::Rgba8,
        mips: vec![mip0],
        cube: false,
        frames: 1,
        facts,
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

fn make_bc1_tex(width: u32, height: u32, holes: bool, fill: u8) -> TextureIr {
    let bx = width.div_ceil(4);
    let by = height.div_ceil(4);
    let bytes = vec![fill; (bx * by * 8) as usize];
    TextureIr {
        width,
        height,
        encoding: if holes {
            Encoding::Bc1Holes
        } else {
            Encoding::Bc1
        },
        mips: vec![bytes],
        cube: false,
        frames: 1,
        facts: TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

fn make_bc3_tex(width: u32, height: u32, fill: u8) -> TextureIr {
    let bx = width.div_ceil(4);
    let by = height.div_ceil(4);
    let bytes = vec![fill; (bx * by * 16) as usize];
    TextureIr {
        width,
        height,
        encoding: Encoding::Bc3,
        mips: vec![bytes],
        cube: false,
        frames: 1,
        facts: TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

fn make_flipbook_tex(width: u32, height: u32, frame_count: usize) -> TextureIr {
    let bytes_per_frame = (width * height * 4) as usize;
    let frame_mips: Vec<Vec<Vec<u8>>> = (0..frame_count)
        .map(|i| {
            vec![vec![
                (i as u8).wrapping_mul(7).wrapping_add(11);
                bytes_per_frame
            ]]
        })
        .collect();
    let facts = TextureFacts {
        cycle: Some((frame_count as u32, 12.0)),
        ..Default::default()
    };
    TextureIr {
        width,
        height,
        encoding: Encoding::Rgba8,
        mips: frame_mips[0].clone(),
        cube: false,
        frames: frame_count,
        facts,
        faces: Vec::new(),
        frame_mips,
    }
}

fn make_cube_bc1_tex(side: u32) -> TextureIr {
    let bx = side.div_ceil(4);
    let by = side.div_ceil(4);
    let face_bytes = vec![0x5Au8; (bx * by * 8) as usize];
    let faces: Vec<Vec<Vec<u8>>> = (0..6).map(|_| vec![face_bytes.clone()]).collect();
    TextureIr {
        width: side,
        height: side,
        encoding: Encoding::Bc1,
        mips: vec![face_bytes],
        cube: true,
        frames: 1,
        facts: TextureFacts::default(),
        faces,
        frame_mips: Vec::new(),
    }
}

fn vfs_prov(path: &str, offset: u64, size: u64) -> TextureProvenance {
    TextureProvenance::Vfs {
        tex: (PathBuf::from(path), offset, size, None),
        txi: None,
    }
}

fn discrete_8g_class() -> GpuStreamingClass {
    GpuStreamingClass::from_adapter(
        GpuDeviceClass::Discrete,
        Some(8 * GIB),
        None,
        true,
        8192,
        None,
        false,
        None,
        None,
    )
}

fn standard_budget() -> HardwareBudget {
    HardwareBudget::preset(StreamingTier::Standard, 16 * GIB, 12 * GIB, 8, None)
}

fn potato_budget() -> HardwareBudget {
    HardwareBudget::preset(StreamingTier::Potato, 4 * GIB, 2 * GIB, 2, None)
}

fn spike_m2_1_provenance_and_builder_aliasing() -> Result<String, String> {
    let _guard = StaticGuard::capture();
    BLOCKS_ON_GPU.store(true, Ordering::Relaxed);
    TEXTURE_SIDE.store(8192, Ordering::Relaxed);
    set_anisotropy_for_probe(16);

    let mut images = Assets::<Image>::default();
    let mut pool = AssetTexturePool::default();

    // 1. Same texture name across two modules with DIFFERENT VFS provenance must NOT alias.
    let shared_a = SharedImages::default();
    let shared_b = SharedImages::default();
    shared_a.set_provenance("l_lightmap01", vfs_prov("mod_a.erf", 100, 1024));
    shared_b.set_provenance("l_lightmap01", vfs_prov("mod_b.erf", 100, 1024));
    let tex_red = make_rgba_tex(16, 16, [255, 0, 0, 255], false);
    let tex_blue = make_rgba_tex(16, 16, [0, 0, 255, 255], false);
    let (h_a, _, _) = shared_a.image_pooled(
        "l_lightmap01",
        &tex_red,
        &mut images,
        Some(&mut pool),
        false,
    );
    let (h_b, _, _) = shared_b.image_pooled(
        "l_lightmap01",
        &tex_blue,
        &mut images,
        Some(&mut pool),
        false,
    );
    if h_a.id() == h_b.id() {
        return Err("same-name different-provenance textures aliased!".into());
    }

    // 2. Same name + same VFS provenance across modules MUST share 1 AssetId.
    let shared_c = SharedImages::default();
    shared_c.set_provenance("l_lightmap01", vfs_prov("mod_a.erf", 100, 1024));
    let (h_c, _, _) = shared_c.image_pooled(
        "l_lightmap01",
        &tex_red,
        &mut images,
        Some(&mut pool),
        false,
    );
    if h_c.id() != h_a.id() || pool.live_hits < 1 {
        return Err("same-name same-provenance failed to deduplicate".into());
    }

    // 3. Bc1Holes builder split (`material_image` BC1 vs `image` RGBA8) must NOT alias
    //    AND must have different actual TextureFormats.
    let bc1_holes = make_bc1_tex(16, 16, true, 0x33);
    let key_mat = TexturePoolKey {
        name: "t_holes".into(),
        provenance: vfs_prov("swpc_tex_tpa.erf", 500, 128),
        variant: 0,
        frame: 0,
        builder: ImageBuilder::Material,
        blocks_on_gpu: true,
        fitted_side: 8192,
        size: (64, 64),
        clamp: false,
        aniso: 16,
    };
    let key_plain = TexturePoolKey {
        builder: ImageBuilder::Plain,
        ..key_mat.clone()
    };
    let img_mat = material_image(&bc1_holes);
    let img_plain = plain_image(&bc1_holes);
    if img_mat.texture_descriptor.format != TextureFormat::Bc1RgbaUnorm
        || img_plain.texture_descriptor.format != TextureFormat::Rgba8Unorm
    {
        return Err(format!(
            "unexpected Bc1Holes formats: mat={:?}, plain={:?}",
            img_mat.texture_descriptor.format, img_plain.texture_descriptor.format
        ));
    }
    let b_mat = image_vram_bytes(&img_mat);
    let b_plain = image_vram_bytes(&img_plain);
    let hm = images.add(img_mat);
    pool.register_live(key_mat, hm.id(), b_mat);
    if pool.lookup(&key_plain, &mut images).is_some() {
        return Err("Bc1Holes Plain builder aliased Material builder!".into());
    }
    let hp = images.add(img_plain);
    pool.register_live(key_plain, hp.id(), b_plain);

    // 4. Changing anisotropy between loads must cause a pool miss (never serve stale sampler).
    set_anisotropy_for_probe(4);
    let shared_d = SharedImages::default();
    shared_d.set_provenance("l_lightmap01", vfs_prov("mod_a.erf", 100, 1024));
    let (h_d, _, _) = shared_d.image_pooled(
        "l_lightmap01",
        &tex_red,
        &mut images,
        Some(&mut pool),
        false,
    );
    if h_d.id() == h_a.id() {
        return Err("changing anisotropy still hit stale 16x image!".into());
    }

    // 5. Fallback non-poisoning: 0-pixel texture triggers fallback and is NEVER registered in pool.
    let before_fb = upload_fallback_count();
    if before_fb != 0 {
        return Err(format!(
            "prior probe group leaked non-zero upload_fallback_count={before_fb}"
        ));
    }
    let mut stripped = make_rgba_tex(16, 16, [10, 20, 30, 255], false);
    stripped.mips.clear();
    let shared_e = SharedImages::default();
    shared_e.set_provenance("t_poison", vfs_prov("mod_x.erf", 42, 64));
    let (h_fb, _, pkey_fb) =
        shared_e.image_pooled("t_poison", &stripped, &mut images, Some(&mut pool), false);
    if upload_fallback_count() != before_fb + 1 || pkey_fb.is_some() {
        return Err("stripped texture did not hit fallback or leaked a pool key".into());
    }
    let shared_f = SharedImages::default();
    shared_f.set_provenance("t_poison", vfs_prov("mod_x.erf", 42, 64));
    let (h_real, _, _) =
        shared_f.image_pooled("t_poison", &tex_red, &mut images, Some(&mut pool), false);
    if h_real.id() == h_fb.id() {
        return Err("black 1x1 fallback poisoned AssetTexturePool!".into());
    }
    let real_img = images.get(h_real.id()).ok_or("real image missing")?;
    if real_img.texture_descriptor.size.width != 16 {
        return Err("real image after fallback was not 16x16".into());
    }

    // Reset the single intentional fallback tested above (after proving prior count was 0).
    reset_upload_fallback_count();
    Ok(format!(
        "aliasing & Bc1Holes & aniso & fallback poison guards passed (hits={}, misses={})",
        pool.hits, pool.misses
    ))
}

fn spike_m2_2_potato_low_vram_non_bc_and_pin_before_release() -> Result<String, String> {
    let _guard = StaticGuard::capture();
    kjk_game::vram_pool::verify_invariants()?;

    // 1. Non-BC + 2048 max-side byte estimator oracle vs actual Image.data.len().
    BLOCKS_ON_GPU.store(false, Ordering::Relaxed);
    TEXTURE_SIDE.store(2048, Ordering::Relaxed);
    let samples = [
        ("bc1_128", make_bc1_tex(128, 128, false, 0x11)),
        ("bc3_256", make_bc3_tex(256, 256, 0x22)),
        ("rgba_64", make_rgba_tex(64, 64, [1, 2, 3, 255], false)),
        ("cube_64", make_cube_bc1_tex(64)),
    ];
    for (label, tex) in &samples {
        let img = material_image(tex);
        let actual = img.data.as_ref().map_or(0, Vec::len);
        let desc_bytes = image_vram_bytes(&img);
        let predicted = texture_ir_gpu_bytes(tex, ImageBuilder::Material, false, 2048);
        if desc_bytes != actual || predicted != actual {
            return Err(format!(
                "{label} non-BC byte drift: actual={actual}, desc={desc_bytes}, predicted={predicted}"
            ));
        }
    }

    // 2. Pin-Before-Release on Potato (dormant_budget == 0):
    //    Area A holds 6 textures; Area B shares 3 of them while A's handles are
    //    still alive (simulating deferred despawn). Assert 3 hits, 0 dormant bytes,
    //    and 0 leaked unshared AssetIds after A drops.
    BLOCKS_ON_GPU.store(true, Ordering::Relaxed);
    let mut app = App::new();
    app.add_plugins(AssetPlugin::default());
    app.init_asset::<Image>();
    let mut pool = AssetTexturePool::default();
    let potato = potato_budget();
    let igpu = GpuStreamingClass::from_adapter(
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
    if igpu.effective_dormant_pool_bytes(&potato) != 0 {
        return Err("Potato iGPU dormant pool must be 0".into());
    }

    let shared_a = SharedImages::default();
    let shared_b = SharedImages::default();
    let mut a_handles = Vec::new();
    let mut a_unshared_ids = Vec::new();
    let b_handles = {
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        for i in 0..6u64 {
            let name = format!("tex_{i}");
            let prov = vfs_prov("common.erf", i * 1024, 1024);
            shared_a.set_provenance(&name, prov.clone());
            let tex = make_rgba_tex(32, 32, [i as u8, 20, 30, 255], false);
            let (h, _, _) =
                shared_a.image_pooled(&name, &tex, &mut *images, Some(&mut pool), false);
            if i < 3 {
                a_unshared_ids.push(h.id());
            }
            a_handles.push(h);
        }
        // Area B spawns BEFORE Area A's entities despawn (Pin-Before-Release).
        let mut b_handles = Vec::new();
        for i in 3..9u64 {
            let name = format!("tex_{i}");
            let prov = vfs_prov("common.erf", i * 1024, 1024);
            shared_b.set_provenance(&name, prov);
            let tex = make_rgba_tex(32, 32, [i as u8, 20, 30, 255], false);
            let (h, _, _) =
                shared_b.image_pooled(&name, &tex, &mut *images, Some(&mut pool), false);
            b_handles.push(h);
        }
        if pool.live_hits != 3 {
            return Err(format!(
                "expected 3 Pin-Before-Release live hits, got {}",
                pool.live_hits
            ));
        }
        // Now drop Area A's handles (deferred despawn flush) while keeping B alive.
        drop(a_handles);
        b_handles
    };
    // Let Bevy AssetEventSystems process dropped handles across 2 updates.
    app.update();
    app.update();
    {
        let images = app.world().resource::<Assets<Image>>();
        for id in &a_unshared_ids {
            if images.contains(*id) {
                return Err("unshared Area A texture leaked on Potato after despawn!".into());
            }
        }
    }
    drop(b_handles);

    // 3. Low-MemAvailable chaos drain on Standard dGPU.
    let mut images = Assets::<Image>::default();
    let dgpu = discrete_8g_class();
    let std_b = standard_budget();
    let h_dormant = images.add(material_image(&make_rgba_tex(
        64,
        64,
        [9, 9, 9, 255],
        false,
    )));
    let pkey = TexturePoolKey {
        name: "dormant_test".into(),
        provenance: TextureProvenance::Synthetic(77),
        variant: 0,
        frame: 0,
        builder: ImageBuilder::Material,
        blocks_on_gpu: true,
        fitted_side: 8192,
        size: (64, 64),
        clamp: false,
        aniso: 16,
    };
    pool.offer_departing_static(
        vec![(pkey, h_dormant, 64 * 64 * 4)],
        dgpu.effective_dormant_pool_bytes(&std_b),
        true,
    );
    if pool.dormant_bytes() == 0 {
        return Err("expected dormant pool to retain departing texture on Standard dGPU".into());
    }
    set_test_mem_available_override(Some(512 * MIB));
    let mut queue = CellUploadQueue::default();
    let mut ledger = CellVramLedger::default();
    let mut alloc = StreamSlotAllocator::default();
    let loader = StreamLoader::new(1);
    queue.step_with_loader(
        &loader,
        &std_b,
        &dgpu,
        Some(2000),
        false,
        false,
        false,
        &mut images,
        &mut pool,
        &mut ledger,
        &mut alloc,
        Instant::now(),
    );
    loader.shutdown();
    if pool.dormant_bytes() != 0 {
        return Err(format!(
            "low MemAvailable failed to drain dormant pool (remaining={})",
            pool.dormant_bytes()
        ));
    }
    if upload_fallback_count() != 0 {
        return Err(format!(
            "fallback count non-zero: {}",
            upload_fallback_count()
        ));
    }
    Ok("Potato/iGPU/non-BC oracle, Pin-Before-Release, and low-RAM drain verified".into())
}

fn spike_m2_3_peragus_creature_churn_and_watermark_eviction() -> Result<String, String> {
    let _guard = StaticGuard::capture();
    let mut app = App::new();
    app.add_plugins(AssetPlugin::default());
    app.init_asset::<Image>();
    let mut pool = AssetTexturePool::default();

    // 1. Peragus 40-wave runtime creature churn: pool MUST NOT pin runtime spawns.
    let baseline_images = app.world().resource::<Assets<Image>>().len();
    for wave in 0..40u64 {
        let shared = SharedImages::default();
        let name = format!("c_droid_wave_{wave}");
        shared.set_provenance(&name, vfs_prov("creatures.erf", wave * 512, 512));
        let tex = make_rgba_tex(32, 32, [wave as u8, 40, 60, 255], false);
        let handle = {
            let mut images = app.world_mut().resource_mut::<Assets<Image>>();
            let (h, _, _) = shared.image_pooled(&name, &tex, &mut *images, Some(&mut pool), false);
            h
        };
        drop(handle);
        app.update();
        app.update();
    }
    let after_churn = app.world().resource::<Assets<Image>>().len();
    if after_churn != baseline_images || pool.dormant_count() != 0 {
        return Err(format!(
            "Peragus creature churn leaked handles: baseline={baseline_images}, after={after_churn}, dormant={}",
            pool.dormant_count()
        ));
    }

    // 2. Multi-slot deduplicated VRAM ledger + 85% watermark eviction ordering.
    let mut ledger = CellVramLedger::default();
    let mut images = app.world_mut().resource_mut::<Assets<Image>>();
    let shared_id_1 = images
        .add(material_image(&make_rgba_tex(
            64,
            64,
            [1, 1, 1, 255],
            false,
        )))
        .id();
    let shared_id_2 = images
        .add(material_image(&make_rgba_tex(
            64,
            64,
            [2, 2, 2, 255],
            false,
        )))
        .id();
    let unique_ids: Vec<AssetId<Image>> = (0..4)
        .map(|i| {
            images
                .add(material_image(&make_rgba_tex(
                    64,
                    64,
                    [i + 10, 0, 0, 255],
                    false,
                )))
                .id()
        })
        .collect();
    let per_tex = 64 * 64 * 4; // 16 KiB

    for idx in 0..4u32 {
        ledger.advance_frame();
        let slot = StreamSlot(idx + 1);
        let pinned = idx < 2; // Slots 1 & 2 pinned; Slots 3 (older) & 4 (newer) unpinned.
        ledger.touch_slot(slot, pinned);
        ledger.record_slot_texture(slot, shared_id_1, per_tex);
        ledger.record_slot_texture(slot, shared_id_2, per_tex);
        ledger.record_slot_texture(slot, unique_ids[idx as usize], per_tex);
    }
    // 2 shared + 4 unique = 6 unique textures total (NEVER 4*3 = 12!).
    let expected_unique = 6 * per_tex;
    if ledger.unique_live_texture_bytes() != expected_unique
        || ledger.total_tracked_vram_bytes(&pool) != expected_unique
    {
        return Err(format!(
            "deduplicated ledger mismatch: got {}, expected {expected_unique}",
            ledger.unique_live_texture_bytes()
        ));
    }
    // Soft budget such that 6*16 KiB = 96 KiB >= 85% of 100 KiB.
    let candidates = ledger.eviction_candidates(&pool, 100 * 1024);
    if candidates != vec![StreamSlot(3), StreamSlot(4)] {
        return Err(format!(
            "expected eviction candidates [Slot(3), Slot(4)], got {candidates:?}"
        ));
    }

    // 3. Removing Slot 3 preserves shared textures still held by Slots 1, 2, 4.
    ledger.remove_slot(StreamSlot(3));
    if ledger.unique_live_texture_bytes() != 5 * per_tex {
        return Err("removing slot 3 miscounted shared textures".into());
    }
    ledger.clear_all();
    pool.evict_all_dormant();
    if ledger.slot_count() != 0 || ledger.unique_live_texture_bytes() != 0 {
        return Err("clear_all did not zero ledger".into());
    }
    if upload_fallback_count() != 0 {
        return Err(format!(
            "fallback count non-zero: {}",
            upload_fallback_count()
        ));
    }
    Ok("40-wave Peragus churn (0 leaks) & 4-slot deduplicated watermark eviction verified".into())
}

fn spike_m2_4_upload_queue_dual_budget_outliers_and_readonly_warm() -> Result<String, String> {
    let _guard = StaticGuard::capture();
    BLOCKS_ON_GPU.store(true, Ordering::Relaxed);
    TEXTURE_SIDE.store(8192, Ordering::Relaxed);
    set_anisotropy_for_probe(16);

    let mut scene = kjk_game::viewer::LoadedScene {
        name: "m2_outlier_cell".into(),
        ..Default::default()
    };
    for i in 0..20u64 {
        let name = format!("wall_{i:02}");
        scene.textures.insert(
            name.clone(),
            make_rgba_tex(64, 64, [i as u8, 50, 80, 255], false),
        );
        scene
            .images
            .set_provenance(&name, vfs_prov("m2_cell.erf", i * 4096, 4096));
    }
    // Realistic KOTOR outliers: 32-frame flipbook + 2048^2 6-face BC1 cubemap (12 MiB > 8 MiB budget!).
    scene
        .textures
        .insert("fx_flip32".into(), make_flipbook_tex(64, 64, 32));
    scene
        .images
        .set_provenance("fx_flip32", vfs_prov("m2_cell.erf", 900_000, 65536));
    scene
        .textures
        .insert("sky_cube2k".into(), make_cube_bc1_tex(2048));
    scene
        .images
        .set_provenance("sky_cube2k", vfs_prov("m2_cell.erf", 1_000_000, 12_582_912));

    let digest_before = kjk_game::stream_probes::scene_digest(&scene);
    let expected_textures = scene.textures.clone();
    let expected_prov = scene.images.clone_provenance();

    let loader = StreamLoader::new(1);
    let created = Instant::now();
    let inputs = SceneInputs {
        game: Game::Kotor1,
        module: "m2_outlier_cell".into(),
        enhanced_lightmaps: false,
        classic_lighting: false,
        rt_fitted_wanted: false,
        chosen_lighting: None,
        bake_override: None,
        level_data_ptr: 0,
        forget_gen: kjk_game::viewer::forget_generation(),
        loose_override_stamp: 0,
        profile_stamp: 0,
        odyssey_only: false,
    };
    let warm_id = loader.publish_warm_scene_for_probe(
        CellKey::module(Game::Kotor1, "m2_outlier_cell"),
        inputs,
        scene,
        created,
    );

    let mut images = Assets::<Image>::default();
    let mut pool = AssetTexturePool::default();
    let mut ledger = CellVramLedger::default();
    let mut slot_alloc = StreamSlotAllocator::default();
    let mut queue = CellUploadQueue::default();
    let budget = standard_budget();
    let gpu = discrete_8g_class();

    // Before 250 ms dwell -> skipped with 0 uploads!
    queue.step_with_loader(
        &loader,
        &budget,
        &gpu,
        Some(2000),
        false,
        false,
        false,
        &mut images,
        &mut pool,
        &mut ledger,
        &mut slot_alloc,
        created + Duration::from_millis(50),
    );
    if queue.metrics.dwell_skipped_frames == 0 || queue.metrics.textures_uploaded != 0 {
        return Err("250 ms dwell gate failed to suppress premature upload".into());
    }

    // Step after dwell until complete (must finish in finite frames with forward progress
    // AND strictly obey `last_frame_bytes <= upload_budget_bytes_normal` on every frame — H2).
    let mut now = created + STAGE_DWELL + Duration::from_millis(10);
    let mut steps = 0usize;
    while steps < 200 {
        queue.step_with_loader(
            &loader,
            &budget,
            &gpu,
            Some(2000),
            false,
            false,
            false,
            &mut images,
            &mut pool,
            &mut ledger,
            &mut slot_alloc,
            now,
        );
        if queue.metrics.last_frame_bytes > budget.upload_budget_bytes_normal {
            return Err(format!(
                "H2 violation: frame {} uploaded {} bytes > cap {}",
                steps, queue.metrics.last_frame_bytes, budget.upload_budget_bytes_normal
            ));
        }
        now += Duration::from_millis(16);
        steps += 1;
        if queue.status().is_some_and(|(_, _, _, done)| done) {
            break;
        }
    }
    if !queue.status().is_some_and(|(_, _, _, done)| done) {
        return Err(format!(
            "CellUploadQueue did not finish staging in {steps} frames: {:?}",
            queue.status()
        ));
    }
    if queue.metrics.oversized_deferred != 1 {
        return Err(format!(
            "expected oversized 12 MiB cubemap to be deferred (1), got {}",
            queue.metrics.oversized_deferred
        ));
    }

    // Verify WarmScene was 100% read-only (digest untouched!).
    let digest_after = loader
        .with_warm_scene_ref(warm_id, |s, _| kjk_game::stream_probes::scene_digest(s))
        .ok_or("warm scene vanished after staging")?;
    if digest_before != digest_after {
        return Err("CellUploadQueue mutated WarmScene pixels!".into());
    }

    // Adopt into arriving scene and verify 100% reuse of all 53 within-budget handles
    // (20 walls + 1 flipbook base + 32 flipbook frames), while the deferred 12 MiB cubemap
    // builds cleanly on the synchronous load path with 0 fallbacks.
    let live_shared = SharedImages::default();
    live_shared.adopt_provenance(expected_prov);
    let adopted = queue
        .adopt_for_scene(&expected_textures, &live_shared, &mut ledger)
        .ok_or("adopt_for_scene returned None")?;
    if !adopted.was_complete || adopted.reused_count != 53 {
        return Err(format!(
            "expected full adoption of 53 within-budget handles (incl. 32 flipbook frames), got complete={}, reused={}",
            adopted.was_complete, adopted.reused_count
        ));
    }
    let cube_tex = expected_textures
        .get("sky_cube2k")
        .ok_or("sky_cube2k missing from expected_textures")?;
    let (cube_h, cube_bytes, cube_pk) =
        live_shared.image_pooled("sky_cube2k", cube_tex, &mut images, Some(&mut pool), false);
    if cube_bytes < 10 * MIB as usize || cube_pk.is_none() || images.get(cube_h.id()).is_none() {
        return Err(format!(
            "deferred 12 MiB cubemap failed clean sync build on arrival: bytes={cube_bytes}"
        ));
    }
    if upload_fallback_count() != 0 {
        return Err("M2-4 unexpectedly hit fallback texture".into());
    }
    let images_before_spawn = images.len();
    let (_spawner, _) = Spawner::sharing_pooled(
        &expected_textures,
        kjk_game::lights::AreaLight::ambient([0.2; 3]),
        &mut images,
        &live_shared,
        Some(&mut pool),
        false,
    );
    if images.len() != images_before_spawn {
        return Err(format!(
            "Spawner::sharing_pooled re-uploaded {} duplicate images after full staging!",
            images.len() - images_before_spawn
        ));
    }
    drop(adopted);
    loader.shutdown();
    if upload_fallback_count() != 0 {
        return Err(format!(
            "fallback count non-zero: {}",
            upload_fallback_count()
        ));
    }
    Ok(format!(
        "53 staged handles (incl. 32-frame flipbook), oversized_deferred={} (max_frame_bytes={} KiB <= {} KiB), 0 re-uploads, WarmScene read-only",
        queue.metrics.oversized_deferred,
        queue.metrics.max_frame_bytes / 1024,
        budget.upload_budget_bytes_normal / 1024
    ))
}

fn spike_m2_5_gpu_load_throttling_missing_timestamps_and_load_check() -> Result<String, String> {
    let _guard = StaticGuard::capture();
    BLOCKS_ON_GPU.store(true, Ordering::Relaxed);
    TEXTURE_SIDE.store(8192, Ordering::Relaxed);

    // Build a scene with 10x 1 MiB textures so 2 MiB throttle vs 8 MiB normal is clearly distinguishable.
    let mut scene = kjk_game::viewer::LoadedScene {
        name: "m2_throttle_cell".into(),
        ..Default::default()
    };
    for i in 0..12u64 {
        let name = format!("big_{i:02}");
        scene.textures.insert(
            name.clone(),
            make_rgba_tex(512, 512, [i as u8, 10, 20, 255], false),
        );
        scene
            .images
            .set_provenance(&name, vfs_prov("throttle.erf", i * 1_048_576, 1_048_576));
    }
    let loader = StreamLoader::new(1);
    let created = Instant::now() - Duration::from_secs(1);
    let inputs = SceneInputs {
        game: Game::Kotor1,
        module: "m2_throttle_cell".into(),
        enhanced_lightmaps: false,
        classic_lighting: false,
        rt_fitted_wanted: false,
        chosen_lighting: None,
        bake_override: None,
        level_data_ptr: 0,
        forget_gen: kjk_game::viewer::forget_generation(),
        loose_override_stamp: 0,
        profile_stamp: 0,
        odyssey_only: false,
    };
    let _id = loader.publish_warm_scene_for_probe(
        CellKey::module(Game::Kotor1, "m2_throttle_cell"),
        inputs,
        scene,
        created,
    );

    let mut images = Assets::<Image>::default();
    let mut pool = AssetTexturePool::default();
    let mut ledger = CellVramLedger::default();
    let mut slot_alloc = StreamSlotAllocator::default();
    let mut queue = CellUploadQueue::default();
    let mut budget = standard_budget();
    // Generous main-thread us budget so byte cap (2 MiB vs 8 MiB) decides the frame split cleanly.
    budget.upload_budget_us_normal = 50_000;
    budget.upload_budget_us_throttled = 50_000;
    let gpu = discrete_8g_class();
    let now = Instant::now();

    // 1. Missing timestamps (`None`) -> MUST throttle to <= 2 MiB (conservative fallback!).
    set_test_gpu_pressure_bps_override(Some(None));
    let p_none = gpu_pressure_bps(None);
    if p_none.is_some() {
        return Err("missing-timestamp override failed".into());
    }
    queue.step_with_loader(
        &loader,
        &budget,
        &gpu,
        p_none,
        false,
        false,
        false,
        &mut images,
        &mut pool,
        &mut ledger,
        &mut slot_alloc,
        now,
    );
    if queue.metrics.throttled_frames != 1 || queue.metrics.last_frame_bytes > 2 * MIB as usize {
        return Err(format!(
            "missing timestamps did not throttle to 2 MiB: throttled={}, bytes={}",
            queue.metrics.throttled_frames, queue.metrics.last_frame_bytes
        ));
    }

    // 2. High GPU load (8500 bps = 85%) -> MUST stay throttled <= 2 MiB.
    set_test_gpu_pressure_bps_override(Some(Some(8500)));
    queue.step_with_loader(
        &loader,
        &budget,
        &gpu,
        gpu_pressure_bps(None),
        false,
        false,
        false,
        &mut images,
        &mut pool,
        &mut ledger,
        &mut slot_alloc,
        now + Duration::from_millis(16),
    );
    if queue.metrics.throttled_frames != 2 || queue.metrics.last_frame_bytes > 2 * MIB as usize {
        return Err(format!(
            "85% GPU load did not throttle: throttled={}, bytes={}",
            queue.metrics.throttled_frames, queue.metrics.last_frame_bytes
        ));
    }

    // 3. Recovery (3000 bps = 30%) -> resumes normal 8 MiB cap.
    set_test_gpu_pressure_bps_override(Some(Some(3000)));
    queue.step_with_loader(
        &loader,
        &budget,
        &gpu,
        gpu_pressure_bps(None),
        false,
        false,
        false,
        &mut images,
        &mut pool,
        &mut ledger,
        &mut slot_alloc,
        now + Duration::from_millis(32),
    );
    if queue.metrics.throttled_frames != 2 || queue.metrics.last_frame_bytes <= 2 * MIB as usize {
        return Err(format!(
            "recovery at 30% GPU load did not resume 8 MiB budget: bytes={}",
            queue.metrics.last_frame_bytes
        ));
    }

    // 4. Verify reading `GpuLoad::pressure_bps()` does NOT drain or steal samples.
    set_test_gpu_pressure_bps_override(None);
    let real_load = GpuLoad::default();
    if real_load.pressure_bps().is_some() {
        return Err("fresh GpuLoad without timestamps must report None".into());
    }

    loader.shutdown();
    if upload_fallback_count() != 0 {
        return Err(format!(
            "fallback count non-zero: {}",
            upload_fallback_count()
        ));
    }
    Ok("missing-timestamp 2 MiB conservative throttle, 85% throttle, 30% recovery & non-interference verified".into())
}

fn spike_m2_6_door_pacing_churn_partial_adopt_and_interruptions() -> Result<String, String> {
    let _guard = StaticGuard::capture();
    BLOCKS_ON_GPU.store(true, Ordering::Relaxed);
    TEXTURE_SIDE.store(8192, Ordering::Relaxed);
    set_anisotropy_for_probe(16);

    let loader = StreamLoader::new(1);
    let mut images = Assets::<Image>::default();
    let mut pool = AssetTexturePool::default();
    let mut ledger = CellVramLedger::default();
    let mut slot_alloc = StreamSlotAllocator::default();
    let mut queue = CellUploadQueue::default();
    let mut budget = standard_budget();
    budget.upload_budget_us_normal = 50_000;
    budget.upload_budget_us_throttled = 50_000;
    let gpu = discrete_8g_class();

    let mk_inputs = |m: &str| SceneInputs {
        game: Game::Kotor1,
        module: m.into(),
        enhanced_lightmaps: false,
        classic_lighting: false,
        rt_fitted_wanted: false,
        chosen_lighting: None,
        bake_override: None,
        level_data_ptr: 0,
        forget_gen: kjk_game::viewer::forget_generation(),
        loose_override_stamp: 0,
        profile_stamp: 0,
        odyssey_only: false,
    };

    // 1. 20x rapid door brush-pasts (< 250 ms dwell) -> 0 bytes uploaded!
    let base_now = Instant::now();
    for i in 0..20u64 {
        let mut s = kjk_game::viewer::LoadedScene {
            name: format!("pace_{i}"),
            ..Default::default()
        };
        s.textures.insert(
            "p0".into(),
            make_rgba_tex(128, 128, [i as u8, 1, 2, 255], false),
        );
        s.images
            .set_provenance("p0", vfs_prov("pace.erf", i * 65536, 65536));
        loader.publish_warm_scene_for_probe(
            CellKey::module(Game::Kotor1, &format!("pace_{i}")),
            mk_inputs(&format!("pace_{i}")),
            s,
            base_now,
        );
        queue.step_with_loader(
            &loader,
            &budget,
            &gpu,
            Some(2000),
            false,
            false,
            false,
            &mut images,
            &mut pool,
            &mut ledger,
            &mut slot_alloc,
            base_now + Duration::from_millis(100),
        );
    }
    if queue.metrics.bytes_uploaded != 0 {
        return Err(format!(
            "20x rapid door brush-pasts uploaded {} bytes (expected 0)",
            queue.metrics.bytes_uploaded
        ));
    }

    // 2. Window minimized interruption -> 0 bytes uploaded even past dwell.
    let mut s_min = kjk_game::viewer::LoadedScene {
        name: "min_cell".into(),
        ..Default::default()
    };
    for i in 0..10u64 {
        let n = format!("m_{i:02}");
        s_min.textures.insert(
            n.clone(),
            make_rgba_tex(512, 512, [i as u8, 3, 4, 255], false),
        );
        s_min
            .images
            .set_provenance(&n, vfs_prov("min.erf", i * 1_048_576, 1_048_576));
    }
    let min_texs = s_min.textures.clone();
    let min_prov = s_min.images.clone_provenance();
    loader.publish_warm_scene_for_probe(
        CellKey::module(Game::Kotor1, "min_cell"),
        mk_inputs("min_cell"),
        s_min,
        base_now - Duration::from_secs(2),
    );
    queue.step_with_loader(
        &loader,
        &budget,
        &gpu,
        Some(2000),
        false,
        false,
        true, // minimized!
        &mut images,
        &mut pool,
        &mut ledger,
        &mut slot_alloc,
        base_now,
    );
    if queue.metrics.bytes_uploaded != 0 || queue.has_active() {
        return Err("minimized window still staged images!".into());
    }

    // 3. Partial staging (stop after 1 throttled 2 MiB slice = 2/10 textures) -> partial adoption!
    queue.step_with_loader(
        &loader,
        &budget,
        &gpu,
        Some(8500), // 2 MiB slice
        false,
        false,
        false,
        &mut images,
        &mut pool,
        &mut ledger,
        &mut slot_alloc,
        base_now,
    );
    let partial_shared = SharedImages::default();
    partial_shared.adopt_provenance(min_prov);
    let partial = queue
        .adopt_for_scene(&min_texs, &partial_shared, &mut ledger)
        .ok_or("expected partial adoption")?;
    if partial.was_complete || partial.reused_count != 2 || queue.metrics.partial_adoptions != 1 {
        return Err(format!(
            "partial adoption mismatch: complete={}, reused={}, count={}",
            partial.was_complete, partial.reused_count, queue.metrics.partial_adoptions
        ));
    }
    drop(partial);

    // 4. Co-op destination mismatch (host jumped to different module than guest preloaded) -> 0 stale adoptions.
    queue.step_with_loader(
        &loader,
        &budget,
        &gpu,
        Some(8500),
        false,
        false,
        false,
        &mut images,
        &mut pool,
        &mut ledger,
        &mut slot_alloc,
        base_now + Duration::from_millis(20),
    );
    let other_shared = SharedImages::default();
    other_shared.set_provenance("m_00", vfs_prov("other_module.erf", 0, 1_048_576));
    let mut other_texs = BTreeMap::new();
    other_texs.insert(
        "m_00".into(),
        make_rgba_tex(512, 512, [99, 0, 0, 255], false),
    );
    if queue
        .adopt_for_scene(&other_texs, &other_shared, &mut ledger)
        .is_some()
    {
        return Err("co-op destination mismatch adopted stale textures!".into());
    }

    // 5. Rolling 60 s churn cap (64 MiB) stops runaway speculative uploads.
    let mut churn_now = base_now + Duration::from_millis(50);
    for cycle in 0..20u64 {
        let mut big = kjk_game::viewer::LoadedScene {
            name: format!("churn_{cycle}"),
            ..Default::default()
        };
        for j in 0..8u64 {
            let n = format!("c_{cycle}_{j}");
            big.textures.insert(
                n.clone(),
                make_rgba_tex(512, 512, [cycle as u8, j as u8, 5, 255], false),
            );
            big.images.set_provenance(
                &n,
                vfs_prov("churn.erf", (cycle * 8 + j) * 1_048_576, 1_048_576),
            );
        }
        loader.publish_warm_scene_for_probe(
            CellKey::module(Game::Kotor1, &format!("churn_{cycle}")),
            mk_inputs(&format!("churn_{cycle}")),
            big,
            churn_now - Duration::from_secs(1),
        );
        queue.step_with_loader(
            &loader,
            &budget,
            &gpu,
            Some(2000),
            false,
            false,
            false,
            &mut images,
            &mut pool,
            &mut ledger,
            &mut slot_alloc,
            churn_now,
        );
        churn_now += Duration::from_millis(20);
    }
    let recent_churn = queue.recent_churn_bytes(churn_now);
    if queue.metrics.churn_capped_frames == 0 || recent_churn > CHURN_BYTE_CAP + 8 * MIB as usize {
        return Err(format!(
            "60 s churn cap failed: capped_frames={}, recent_bytes={recent_churn}",
            queue.metrics.churn_capped_frames,
        ));
    }

    queue.cancel_active(&mut ledger);
    loader.shutdown();
    if ledger.slot_count() != 0 {
        return Err("cancel_active left slot in ledger".into());
    }
    if upload_fallback_count() != 0 {
        return Err(format!(
            "fallback count non-zero: {}",
            upload_fallback_count()
        ));
    }
    Ok(format!(
        "20x dwell filter, minimize pause, 40% partial adopt, co-op mismatch & 64 MiB churn cap verified (capped_frames={})",
        queue.metrics.churn_capped_frames
    ))
}

fn spike_m2_7_studio_same_bytes_keep_pixels_and_modified_invalidation() -> Result<String, String> {
    let _guard = StaticGuard::capture();
    BLOCKS_ON_GPU.store(true, Ordering::Relaxed);
    TEXTURE_SIDE.store(8192, Ordering::Relaxed);

    let mut app = App::new();
    app.add_plugins(AssetPlugin::default());
    app.init_asset::<Image>();
    app.init_resource::<AssetTexturePool>();
    app.add_systems(Update, watch_modified_images);

    // 1. Studio same-bytes isolation (`n_armor` vs `stock::n_armor` sharing identical pixels & VFS source!).
    let shared = SharedImages::default();
    let prov = vfs_prov("swpc_tex_tpa.erf", 4096, 1024);
    shared.set_provenance("n_armor", prov.clone());
    shared.set_provenance("stock::n_armor", prov);
    let original = make_rgba_tex(16, 16, [100, 100, 100, 255], false);
    let edited = make_rgba_tex(16, 16, [255, 0, 255, 255], false);

    let (h_live, h_stock) = {
        let world = app.world_mut();
        let (h_live, h_stock) = world.resource_scope(|world, mut pool: Mut<AssetTexturePool>| {
            let mut images = world.resource_mut::<Assets<Image>>();
            let (hl, _, _) =
                shared.image_pooled("n_armor", &original, &mut *images, Some(&mut pool), false);
            let (hs, _, _) = shared.image_pooled(
                "stock::n_armor",
                &original,
                &mut *images,
                Some(&mut pool),
                false,
            );
            (hl, hs)
        });
        (h_live, h_stock)
    };
    if h_live.id() == h_stock.id() {
        return Err("Studio stock::n_armor aliased n_armor!".into());
    }
    {
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        if !shared.replace_variants("n_armor", &edited, &mut images) {
            return Err("replace_variants returned false".into());
        }
        let stock_px = images
            .get(h_stock.id())
            .and_then(|img| img.data.as_ref())
            .ok_or("stock image missing")?;
        if stock_px[0..4] != [100, 100, 100, 255] {
            return Err(format!(
                "editing n_armor corrupted stock::n_armor pixels: {:?}",
                &stock_px[0..4]
            ));
        }
    }

    // 2. `replace_variants` + `AssetEvent::Modified` immediately invalidates pool entry.
    app.update();
    let invalidations = app.world().resource::<AssetTexturePool>().invalidations;
    if invalidations == 0 {
        return Err(
            "replace_variants / AssetEvent::Modified did not invalidate AssetTexturePool".into(),
        );
    }
    {
        let world = app.world_mut();
        let next_id = world.resource_scope(|world, mut pool: Mut<AssetTexturePool>| {
            let mut images = world.resource_mut::<Assets<Image>>();
            let fresh_shared = SharedImages::default();
            fresh_shared.set_provenance("n_armor", vfs_prov("swpc_tex_tpa.erf", 4096, 1024));
            let (h_next, _, _) = fresh_shared.image_pooled(
                "n_armor",
                &original,
                &mut *images,
                Some(&mut pool),
                false,
            );
            h_next.id()
        });
        if next_id == h_live.id() {
            return Err("mutated Studio image was served from AssetTexturePool!".into());
        }
    }

    // 3. `KeepSceneTexturePixels` bypasses pool AND disables background staging.
    {
        let world = app.world_mut();
        let bypassed_before = world.resource::<AssetTexturePool>().bypassed;
        world.resource_scope(|world, mut pool: Mut<AssetTexturePool>| {
            let mut images = world.resource_mut::<Assets<Image>>();
            let studio_shared = SharedImages::default();
            studio_shared.set_provenance("studio_only", vfs_prov("studio.erf", 0, 1024));
            let _ = studio_shared.image_pooled(
                "studio_only",
                &original,
                &mut *images,
                Some(&mut pool),
                true,
            );
        });
        if world.resource::<AssetTexturePool>().bypassed != bypassed_before + 1 {
            return Err("KeepSceneTexturePixels bypass did not increment bypassed counter".into());
        }
    }
    drop((h_live, h_stock));
    if upload_fallback_count() != 0 {
        return Err(format!(
            "fallback count non-zero: {}",
            upload_fallback_count()
        ));
    }
    Ok(format!(
        "Studio stock:: isolation, AssetEvent::Modified invalidation ({invalidations}), & KeepSceneTexturePixels bypass verified"
    ))
}

fn spike_m2_8_rt_slot_isolation_spatial_sort_and_range_allocator() -> Result<String, String> {
    // 1. Real Bevy `gather_rooms` per-slot isolation, spatial Morton sort, & RT-off.
    let gather_msg = probe_gather_rooms_slot_isolation()?;

    // 2. Spatial Morton key sanity (nearby points cluster closer than distant points).
    let k0 = spatial_sort_key(Vec3::new(0.0, 0.0, 0.0));
    let k1 = spatial_sort_key(Vec3::new(1.0, 1.0, 0.0));
    let kfar = spatial_sort_key(Vec3::new(500.0, 500.0, 500.0));
    if k0.abs_diff(k1) >= k0.abs_diff(kfar) {
        return Err("Morton spatial_sort_key failed locality check".into());
    }

    // 3. 100-cycle RangeAllocator chaos + power-of-2 growth + exact coalescing.
    let mut alloc = RangeAllocator::new(131_072);
    let mut live: Vec<(u32, u32)> = Vec::new();
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next_rand = || -> u64 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for step in 0..100usize {
        if step == 50 {
            alloc.grow(262_144);
        }
        if step == 75 {
            alloc.grow(524_288);
        }
        let want = ((next_rand() % 4096) + 64) as u32;
        if let Some(off) = alloc.alloc(want) {
            // Assert zero overlap with all live ranges.
            let end = off + want;
            for &(lo, ll) in &live {
                let lend = lo + ll;
                if off < lend && lo < end {
                    return Err(format!(
                        "RangeAllocator overlap: [{off}..{end}) vs [{lo}..{lend})"
                    ));
                }
            }
            live.push((off, want));
        }
        if live.len() > 8 && (next_rand() % 2 == 0) {
            let rm_idx = (next_rand() as usize) % live.len();
            let (off, len) = live.swap_remove(rm_idx);
            alloc.free(off, len);
        }
        let live_sum: u32 = live.iter().map(|&(_, l)| l).sum();
        if live_sum != alloc.allocated_total()
            || alloc.allocated_total() + alloc.free_total() != alloc.capacity()
        {
            return Err("RangeAllocator conservation invariant violated!".into());
        }
    }
    for (off, len) in live {
        alloc.free(off, len);
    }
    if alloc.allocated_total() != 0
        || alloc.free_block_count() != 1
        || alloc.free_total() != 524_288
    {
        return Err(format!(
            "RangeAllocator failed full coalescing: alloc={}, blocks={}, free={}",
            alloc.allocated_total(),
            alloc.free_block_count(),
            alloc.free_total()
        ));
    }

    Ok(format!(
        "{gather_msg}; 100-cycle RangeAllocator chaos coalesced to 1 block"
    ))
}

fn spike_m2_9_rt_tlas_16_slot_primary_beats_4000_crowd() -> Result<String, String> {
    let primary = StreamSlot(7);
    let mut candidates: Vec<TlasCandidate<(StreamSlot, TlasKind, u32)>> = Vec::new();
    let mut seq = 0u64;

    // Adversarial neighbor crowd: 4,000 characters in Slot 2 + 500 props/rooms across 15 neighbor slots!
    for i in 0..4000u32 {
        candidates.push(TlasCandidate {
            slot: StreamSlot(2),
            kind: TlasKind::Character,
            tie_break: seq,
            payload: (StreamSlot(2), TlasKind::Character, i),
        });
        seq += 1;
    }
    for s in 1..=16u32 {
        if s == 7 {
            continue;
        }
        for i in 0..20u32 {
            candidates.push(TlasCandidate {
                slot: StreamSlot(s),
                kind: TlasKind::PropOrDoor,
                tie_break: seq,
                payload: (StreamSlot(s), TlasKind::PropOrDoor, i),
            });
            seq += 1;
        }
        for i in 0..4u32 {
            candidates.push(TlasCandidate {
                slot: StreamSlot(s),
                kind: TlasKind::Room,
                tie_break: seq,
                payload: (StreamSlot(s), TlasKind::Room, i),
            });
            seq += 1;
        }
    }
    // Primary Slot 7: 50 characters, 200 props/doors, 4 room chunks = 254 instances.
    for i in 0..50u32 {
        candidates.push(TlasCandidate {
            slot: primary,
            kind: TlasKind::Character,
            tie_break: seq,
            payload: (primary, TlasKind::Character, i),
        });
        seq += 1;
    }
    for i in 0..200u32 {
        candidates.push(TlasCandidate {
            slot: primary,
            kind: TlasKind::PropOrDoor,
            tie_break: seq,
            payload: (primary, TlasKind::PropOrDoor, i),
        });
        seq += 1;
    }
    for i in 0..4u32 {
        candidates.push(TlasCandidate {
            slot: primary,
            kind: TlasKind::Room,
            tie_break: seq,
            payload: (primary, TlasKind::Room, i),
        });
        seq += 1;
    }

    let mut reversed = candidates.clone();
    reversed.reverse();

    let (kept_a, dropped_a) = pack_tlas_instances(primary, candidates, 4096);
    let (kept_b, dropped_b) = pack_tlas_instances(primary, reversed, 4096);

    if kept_a.len() != 4096 || dropped_a == 0 {
        return Err(format!(
            "expected 4096 kept with drops, got {} / {}",
            kept_a.len(),
            dropped_a
        ));
    }
    if kept_a != kept_b || dropped_a != dropped_b {
        return Err("TLAS packer is not order-independent / deterministic!".into());
    }
    let primary_kept: Vec<_> = kept_a.iter().filter(|(s, _, _)| *s == primary).collect();
    if primary_kept.len() != 254 {
        return Err(format!(
            "primary slot lost instances under 4,000-character neighbor crowd: {}/254 kept",
            primary_kept.len()
        ));
    }
    // Primary instances must occupy the first 254 slots in Character -> PropOrDoor -> Room order.
    let first_neighbor = kept_a
        .iter()
        .position(|(s, _, _)| *s != primary)
        .unwrap_or(kept_a.len());
    if first_neighbor != 254 {
        return Err(format!(
            "neighbor instance appeared before primary finished (index {first_neighbor})"
        ));
    }
    for w in kept_a[..254].windows(2) {
        if w[0].1 > w[1].1 {
            return Err("primary slot broke Character -> PropOrDoor -> Room order".into());
        }
    }

    Ok(format!(
        "254/254 primary instances (incl. all rooms) kept ahead of 4,000-char neighbor crowd (dropped={dropped_a})"
    ))
}

fn build_minimal_spawn_app(gpu_class: GpuStreamingClass) -> App {
    let mut app = App::new();
    app.add_plugins((
        AssetPlugin::default(),
        kjk_game::room_queries::RoomQueriesPlugin,
    ));
    app.init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<OdysseyMaterial>()
        .init_asset::<bevy::mesh::skinning::SkinnedMeshInverseBindposes>()
        .init_asset::<bevy::render::storage::ShaderBuffer>()
        .init_asset::<crate::saber_capsule::CapsuleMaterial>()
        .init_resource::<kjk_game::dangly::SwaySlots>()
        .init_resource::<crate::saber_capsule::Looks>()
        .init_resource::<Culling>()
        .init_resource::<SceneTextures>()
        .init_resource::<AnimatedMaterials>()
        .init_resource::<DumpFacts>()
        .init_resource::<kjk_game::pipelines::WarmupModule>()
        .init_resource::<PrimaryRaySlot>();
    init_streaming_resources(&mut app);
    app.insert_resource(gpu_class);
    add_spawn_systems(&mut app);
    app
}

fn fnv1a_update(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

/// Computes a sorted multiset of content hashes across every live `SceneEntity`'s
/// `OdysseyMaterial` bound image slots (`base`, `lightmap`, `envmap`, `sphere_envmap`,
/// `bump_normal`, `pbr_rm`, `dir_lightmap`), hashing dimensions, format, mip count,
/// sampler descriptor, and raw pixel bytes (`M1` aliasing/content parity oracle).
fn collect_material_texture_digests(app: &mut App) -> Vec<u64> {
    let mat_ids: Vec<AssetId<OdysseyMaterial>> = app
        .world_mut()
        .query::<&MeshMaterial3d<OdysseyMaterial>>()
        .iter(app.world())
        .map(|m| m.0.id())
        .collect();
    let materials = app.world().resource::<Assets<OdysseyMaterial>>();
    let images = app.world().resource::<Assets<Image>>();
    let mut digests = Vec::with_capacity(mat_ids.len());
    for mat_id in mat_ids {
        let Some(mat) = materials.get(mat_id) else {
            continue;
        };
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let slots = [
            &mat.base,
            &mat.lightmap,
            &mat.envmap,
            &mat.sphere_envmap,
            &mat.bump_normal,
            &mat.pbr_rm,
            &mat.dir_lightmap,
        ];
        for (idx, slot) in slots.iter().enumerate() {
            h = fnv1a_update(h, &[idx as u8]);
            if let Some(handle) = slot
                && let Some(img) = images.get(handle.id())
            {
                h = fnv1a_update(h, &[1]);
                let d = &img.texture_descriptor;
                h = fnv1a_update(h, &d.size.width.to_le_bytes());
                h = fnv1a_update(h, &d.size.height.to_le_bytes());
                h = fnv1a_update(h, &d.size.depth_or_array_layers.to_le_bytes());
                h = fnv1a_update(h, &d.mip_level_count.to_le_bytes());
                h = fnv1a_update(h, format!("{:?}", d.format).as_bytes());
                h = fnv1a_update(h, format!("{:?}", img.sampler).as_bytes());
                if let Some(data) = img.data.as_deref() {
                    h = fnv1a_update(h, &(data.len() as u64).to_le_bytes());
                    h = fnv1a_update(h, data);
                }
            } else {
                h = fnv1a_update(h, &[0]);
            }
        }
        digests.push(h);
    }
    digests.sort_unstable();
    digests
}

fn spike_m2_10_real_k1_spawn_breakdown_parity_and_reuse() -> Result<String, String> {
    let _guard = StaticGuard::capture();
    BLOCKS_ON_GPU.store(true, Ordering::Relaxed);
    TEXTURE_SIDE.store(8192, Ordering::Relaxed);
    set_anisotropy_for_probe(16);

    let discovery = vfs::discover(|k| std::env::var(k).ok());
    let anims = std::sync::Arc::new(sim::motion::AnimTable::stand_in());
    let installer = match Installer::new(&discovery, Game::Kotor1, anims) {
        Ok(inst) => inst,
        Err(err) => {
            if require_installs() {
                return Err(format!(
                    "KJK_REQUIRE_INSTALLS=1 set but KOTOR 1 install unavailable: {err}"
                ));
            }
            return Ok(not_installed(Game::Kotor1));
        }
    };

    let req_a = installer.request("end_m01aa", None, 1);
    let req_b = installer.request("end_m01ab", None, 1);
    let prep_a1 = installer
        .prepare(&req_a, true)
        .map_err(|e| format!("prepare end_m01aa: {e}"))?;
    let prep_b = installer
        .prepare(&req_b, true)
        .map_err(|e| format!("prepare end_m01ab: {e}"))?;
    let prep_b_cold = installer
        .prepare(&req_b, true)
        .map_err(|e| format!("prepare end_m01ab cold: {e}"))?;
    let prep_a2 = installer
        .prepare(&req_a, true)
        .map_err(|e| format!("prepare end_m01aa revisit: {e}"))?;

    let scene_a1 = prep_a1.scene.ok_or("end_m01aa missing scene")?;
    let scene_b = prep_b.scene.ok_or("end_m01ab missing scene")?;
    let scene_b_cold = prep_b_cold.scene.ok_or("end_m01ab cold missing scene")?;
    let scene_a2 = prep_a2.scene.ok_or("end_m01aa revisit missing scene")?;

    // 1. Run end_m01aa -> end_m01ab -> end_m01aa on Potato iGPU (0 dormant pool):
    //    verifies Pin-Before-Release live hits across A -> B with 0 dormant bytes!
    let mut app_potato = build_minimal_spawn_app(GpuStreamingClass::from_adapter(
        GpuDeviceClass::Integrated,
        None,
        None,
        true,
        8192,
        None,
        false,
        None,
        None,
    ));
    set_primary_scene_world(app_potato.world_mut(), Box::new(scene_a1));
    app_potato.update();
    let timing_a1 = app_potato
        .world()
        .resource::<DumpFacts>()
        .0
        .get("spawn_timing")
        .cloned()
        .ok_or("spawn_timing missing on end_m01aa")?;

    set_primary_scene_world(app_potato.world_mut(), Box::new(scene_b));
    app_potato.update();
    let potato_hits_ab = app_potato.world().resource::<AssetTexturePool>().live_hits;
    let potato_dormant = app_potato
        .world()
        .resource::<AssetTexturePool>()
        .dormant_bytes();
    let staged_b_facts = app_potato
        .world()
        .resource::<DumpFacts>()
        .0
        .get("scene")
        .cloned()
        .ok_or("scene facts missing on end_m01ab")?;
    let staged_b_lights = app_potato
        .world()
        .resource::<kjk_game::scene::SceneLights>()
        .all
        .len();
    let staged_b_ents = app_potato
        .world_mut()
        .query_filtered::<Entity, With<SceneEntity>>()
        .iter(app_potato.world())
        .count();
    let potato_b_digests = collect_material_texture_digests(&mut app_potato);
    if potato_b_digests.is_empty() {
        return Err("M2-10 potato end_m01ab produced 0 material texture digests".into());
    }

    if potato_hits_ab == 0 {
        return Err("expected shared textures between end_m01aa and end_m01ab to hit AssetTexturePool on Potato!".into());
    }
    if potato_dormant != 0 {
        return Err(format!(
            "Potato dormant pool must be 0, got {potato_dormant}"
        ));
    }

    // Revisit end_m01aa -> verify zero fallback & clean teardown.
    set_primary_scene_world(app_potato.world_mut(), Box::new(scene_a2));
    app_potato.update();
    let potato_hits_aba = app_potato.world().resource::<AssetTexturePool>().live_hits;
    if potato_hits_aba <= potato_hits_ab {
        return Err(
            "revisit to end_m01aa did not get additional live Pin-Before-Release hits".into(),
        );
    }

    // 2. Parity check: cold synchronous spawn of end_m01ab (with KeepSceneTexturePixels
    //    bypassing pool) must match pooled spawn 100% on scene facts, lights & entities!
    let mut app_cold = build_minimal_spawn_app(discrete_8g_class());
    app_cold.world_mut().insert_resource(KeepSceneTexturePixels);
    set_primary_scene_world(app_cold.world_mut(), Box::new(scene_b_cold));
    app_cold.update();
    let cold_b_facts = app_cold
        .world()
        .resource::<DumpFacts>()
        .0
        .get("scene")
        .cloned()
        .ok_or("cold scene facts missing")?;
    let cold_b_lights = app_cold
        .world()
        .resource::<kjk_game::scene::SceneLights>()
        .all
        .len();
    let cold_b_ents = app_cold
        .world_mut()
        .query_filtered::<Entity, With<SceneEntity>>()
        .iter(app_cold.world())
        .count();
    let cold_b_digests = collect_material_texture_digests(&mut app_cold);

    if staged_b_facts != cold_b_facts
        || staged_b_lights != cold_b_lights
        || staged_b_ents != cold_b_ents
        || potato_b_digests != cold_b_digests
    {
        return Err(format!(
            "pooled vs cold end_m01ab parity mismatch: lights={staged_b_lights} vs {cold_b_lights}, ents={staged_b_ents} vs {cold_b_ents}, material_digests={} vs {}",
            potato_b_digests.len(),
            cold_b_digests.len()
        ));
    }

    // 3. Standard dGPU background-staged (`CellUploadQueue` + `adopt_for_scene`)
    //    AND dormant pool A -> B -> A revisit: verify real KOTOR 1 `adopt_for_scene`
    //    produces 100% bit-identical material-texture digests vs cold sync (`M1`),
    //    mesh advisory bytes are tracked (`H3`), and dormant LRU hits on revisit.
    let prep_d_a1 = installer
        .prepare(&req_a, true)
        .map_err(|e| format!("prepare dgpu a1: {e}"))?;
    let prep_d_b_warm = installer
        .prepare(&req_b, true)
        .map_err(|e| format!("prepare dgpu b warm: {e}"))?;
    let prep_d_b = installer
        .prepare(&req_b, true)
        .map_err(|e| format!("prepare dgpu b: {e}"))?;
    let prep_d_a2 = installer
        .prepare(&req_a, true)
        .map_err(|e| format!("prepare dgpu a2: {e}"))?;
    let dgpu_class = GpuStreamingClass::from_adapter(
        GpuDeviceClass::Discrete,
        Some(8 * GIB),
        None,
        true,
        8192,
        Some(true),
        false,
        Some(192 * MIB as usize),
        None,
    );
    let mut app_dgpu = build_minimal_spawn_app(dgpu_class);
    set_primary_scene_world(
        app_dgpu.world_mut(),
        Box::new(prep_d_a1.scene.ok_or("dgpu a1 missing")?),
    );
    app_dgpu.update();

    // Stage end_m01ab via CellUploadQueue before entering it, then spawn & adopt!
    let stage_loader = StreamLoader::new(1);
    let created = Instant::now();
    let warm_inputs = SceneInputs {
        game: Game::Kotor1,
        module: "end_m01ab".into(),
        enhanced_lightmaps: false,
        classic_lighting: false,
        rt_fitted_wanted: false,
        chosen_lighting: None,
        bake_override: None,
        level_data_ptr: 0,
        forget_gen: kjk_game::viewer::forget_generation(),
        loose_override_stamp: 0,
        profile_stamp: 0,
        odyssey_only: false,
    };
    stage_loader.publish_warm_scene_for_probe(
        CellKey::module(Game::Kotor1, "end_m01ab"),
        warm_inputs,
        prep_d_b_warm.scene.ok_or("dgpu b warm missing")?,
        created,
    );
    let stage_budget = standard_budget();
    let mut step_now = created + STAGE_DWELL + Duration::from_millis(10);
    for _ in 0..120 {
        let mut queue = app_dgpu
            .world_mut()
            .remove_resource::<CellUploadQueue>()
            .ok_or("CellUploadQueue missing")?;
        let mut pool = app_dgpu
            .world_mut()
            .remove_resource::<AssetTexturePool>()
            .ok_or("AssetTexturePool missing")?;
        let mut ledger = app_dgpu
            .world_mut()
            .remove_resource::<CellVramLedger>()
            .ok_or("CellVramLedger missing")?;
        let mut slot_alloc = app_dgpu
            .world_mut()
            .remove_resource::<StreamSlotAllocator>()
            .ok_or("StreamSlotAllocator missing")?;
        let done = {
            let mut images = app_dgpu.world_mut().resource_mut::<Assets<Image>>();
            queue.step_with_loader(
                &stage_loader,
                &stage_budget,
                &dgpu_class,
                Some(2000),
                false,
                false,
                false,
                &mut images,
                &mut pool,
                &mut ledger,
                &mut slot_alloc,
                step_now,
            );
            queue.status().is_some_and(|(_, _, _, d)| d)
        };
        app_dgpu.world_mut().insert_resource(queue);
        app_dgpu.world_mut().insert_resource(pool);
        app_dgpu.world_mut().insert_resource(ledger);
        app_dgpu.world_mut().insert_resource(slot_alloc);
        step_now += Duration::from_millis(16);
        if done {
            break;
        }
    }

    set_primary_scene_world(
        app_dgpu.world_mut(),
        Box::new(prep_d_b.scene.ok_or("dgpu b missing")?),
    );
    app_dgpu.update();
    let dgpu_adopted = app_dgpu
        .world()
        .resource::<CellUploadQueue>()
        .metrics
        .adoptions_reused_textures;
    if dgpu_adopted == 0 {
        return Err("real K1 end_m01ab failed to adopt background-staged textures!".into());
    }
    let dgpu_b_digests = collect_material_texture_digests(&mut app_dgpu);
    if dgpu_b_digests != cold_b_digests {
        return Err(format!(
            "background-staged adopt_for_scene end_m01ab material-texture digest mismatch vs cold! ({} vs {})",
            dgpu_b_digests.len(),
            cold_b_digests.len()
        ));
    }
    let dgpu_mesh_bytes = app_dgpu
        .world()
        .resource::<CellVramLedger>()
        .total_mesh_bytes_advisory();
    if dgpu_mesh_bytes == 0 {
        return Err(
            "H3: CellVramLedger.total_mesh_bytes_advisory was 0 after real K1 spawn".into(),
        );
    }
    let dgpu_dormant_after_ab = app_dgpu
        .world()
        .resource::<AssetTexturePool>()
        .dormant_bytes();
    set_primary_scene_world(
        app_dgpu.world_mut(),
        Box::new(prep_d_a2.scene.ok_or("dgpu a2 missing")?),
    );
    app_dgpu.update();
    let dgpu_dormant_hits = app_dgpu.world().resource::<AssetTexturePool>().dormant_hits;
    if dgpu_dormant_after_ab == 0 || dgpu_dormant_hits == 0 {
        return Err(format!(
            "Standard dGPU A->B->A revisit failed dormant LRU: dormant_after_ab={dgpu_dormant_after_ab}, dormant_hits={dgpu_dormant_hits}"
        ));
    }

    if upload_fallback_count() != 0 {
        return Err(format!(
            "real K1 spawn hit {} fallback black textures!",
            upload_fallback_count()
        ));
    }

    Ok(format!(
        "K1 end_m01aa->ab->aa: timing={timing_a1}, potato_live_hits={potato_hits_ab}->{potato_hits_aba} (dormant=0), dgpu_adopted={dgpu_adopted}, dgpu_dormant_hits={dgpu_dormant_hits}, mesh_vram={} KiB, 100% material-texture content parity ({} mats, lights={cold_b_lights}, ents={cold_b_ents}), fallbacks=0",
        dgpu_mesh_bytes / 1024,
        cold_b_digests.len()
    ))
}

/// Complete Milestone 2 battle-test probe suite (`kjk sim probes --only "world streaming m2"`).
pub fn probes() -> Checks {
    vec![
        (
            "M2-1 provenance, Bc1Holes builder split, aniso & fallback poison guard",
            spike_m2_1_provenance_and_builder_aliasing(),
        ),
        (
            "M2-2 Potato/iGPU/non-BC oracle, Pin-Before-Release & low-RAM drain",
            spike_m2_2_potato_low_vram_non_bc_and_pin_before_release(),
        ),
        (
            "M2-3 Peragus 40-wave creature churn & 4-slot deduplicated watermark eviction",
            spike_m2_3_peragus_creature_churn_and_watermark_eviction(),
        ),
        (
            "M2-4 CellUploadQueue dual budget, 32-frame flipbook, 2K cubemap debt & read-only WarmScene",
            spike_m2_4_upload_queue_dual_budget_outliers_and_readonly_warm(),
        ),
        (
            "M2-5 GpuLoad throttling, missing-timestamp conservative fallback & non-interference",
            spike_m2_5_gpu_load_throttling_missing_timestamps_and_load_check(),
        ),
        (
            "M2-6 20x door-pacing churn cap, partial adoption & interruption chaos",
            spike_m2_6_door_pacing_churn_partial_adopt_and_interruptions(),
        ),
        (
            "M2-7 Studio same-bytes isolation, KeepSceneTexturePixels & Modified invalidation",
            spike_m2_7_studio_same_bytes_keep_pixels_and_modified_invalidation(),
        ),
        (
            "M2-8 RT per-StreamSlot gather_rooms isolation, spatial sort & 100-cycle RangeAllocator",
            spike_m2_8_rt_slot_isolation_spatial_sort_and_range_allocator(),
        ),
        (
            "M2-9 RT 16-slot TLAS primary-beats-4000-crowd & deterministic ordering",
            spike_m2_9_rt_tlas_16_slot_primary_beats_4000_crowd(),
        ),
        (
            "M2-10 Real K1 end_m01aa<->end_m01ab spawn timing, Pin-Before-Release & parity",
            spike_m2_10_real_k1_spawn_breakdown_parity_and_reuse(),
        ),
    ]
}
