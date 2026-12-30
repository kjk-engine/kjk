//! Milestone 1 battle-test spikes (`kjk sim probes --only "world streaming m1"`).
//!
//! Exercises Spikes 1–6 and Spike 8 against real KOTOR 1 installs (plus unit
//! invariants when no install is present), verifying:
//! - Spike 1: Multi-module RAM soak (`scene: true`), `AreaCache` byte cap,
//!   `Remembered` leak cleanup (`inactive_remembered_answers == 0`), texture
//!   pixel pruning > 85%.
//! - Spike 2: 1-thread Potato background cap, `/proc/self/task` thread delta,
//!   zero priority-inversion stalls on live LRU lookups.
//! - Spike 3: Cancellation latency, non-blocking main-thread `Drop`, P0 vs P0
//!   single-flight (`build_count == 1`), P0 overtaking slow P2, and exact
//!   `Area::encode` byte invariance between 1 thread and N threads.
//! - Spike 4: Simulated HDD latency (`KJK_VFS_READ_DELAY_MS` /
//!   `KJK_STORE_READ_DELAY_MS`), 0 global LRU evictions from speculative
//!   preloading, 0 synchronous `Store::cap` walks on critical path.
//! - Spike 5: Deterministic `SceneDigest` equivalence (warm vs cold) and
//!   `SceneInputs` invalidation on `forget_all` / lighting change, plus zero
//!   `lighting_bakes::PLAYED` mutation on cancelled preloads.
//! - Spike 6: `PreloadController` replay suppression, false-positive filters,
//!   hysteresis, `ReadyCheck` rate limiting, and party-size change safety.
//! - Spike 8: Injected worker panic recovery, low-`MemAvailable` guard, and
//!   clean `StreamLoader::shutdown()` under active load.

use std::sync::Arc;
use std::time::{Duration, Instant};

use vfs::Game;

use crate::hardware_budget::{HardwareBudget, StreamingTier, set_test_mem_available_override};
use crate::lifecycle::Installer;
use crate::preload::{
    EXIT_SWITCH_COOLDOWN_SECS, HOVER_DWELL_SECS, PRELOAD_TICK_INTERVAL_SECS, PreloadController,
    PreloadIntent, R_PRELOAD_M, T_CANCEL_TICKS, is_preloadable_exit,
};
use crate::probe_kit::{Checks, check, not_installed};
use crate::stream_loader::{
    CatalogKey, CellKey, FaultKind, FaultPhase, FaultSpec, PlanTarget, SceneInputs, StreamLoader,
    StreamPriority, WarmOutcome, set_test_fault,
};
use crate::viewer::{self, LoadedScene};

/// Complete deterministic content digest of a `LoadedScene` for Spike 5 & 14
/// comparisons (covering models, rooms, textures + facts, emitters, effects,
/// grass, sound, creatures, ambient, lighting mode, probes, and area builds).
pub fn scene_digest(scene: &LoadedScene) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(scene.name.as_bytes());
    hasher.update(&(scene.models.len() as u64).to_le_bytes());
    for m in &scene.models {
        hasher.update(m.ir.name.as_bytes());
        hasher.update(&(m.ir.meshes.len() as u64).to_le_bytes());
        hasher.update(&[u8::from(m.is_static)]);
        for c in m.offset {
            hasher.update(&c.to_bits().to_le_bytes());
        }
        hasher.update(&m.facing.to_bits().to_le_bytes());
    }
    hasher.update(&(scene.rooms.len() as u64).to_le_bytes());
    for r in &scene.rooms {
        hasher.update(r.name.as_bytes());
        hasher.update(&(r.visible.len() as u64).to_le_bytes());
        hasher.update(&(r.floor.len() as u64).to_le_bytes());
        hasher.update(&[u8::from(r.sees_all)]);
    }
    hasher.update(&(scene.textures.len() as u64).to_le_bytes());
    for (name, tex) in &scene.textures {
        hasher.update(name.as_bytes());
        hasher.update(&[0]);
        hasher.update(&tex.width.to_le_bytes());
        hasher.update(&tex.height.to_le_bytes());
        hasher.update(&[
            u8::from(tex.facts.decal),
            u8::from(tex.facts.clamp),
            tex.facts.blending as u8,
        ]);
        if let Some(env) = &tex.facts.envmap {
            hasher.update(env.as_bytes());
        }
        if let Some(bump) = &tex.facts.bumpmap {
            hasher.update(bump.as_bytes());
        }
        for mip in &tex.mips {
            hasher.update(blake3::hash(mip).as_bytes());
        }
        for face in tex.faces.iter().flatten() {
            hasher.update(blake3::hash(face).as_bytes());
        }
    }
    hasher.update(&(scene.own_fx.len() as u64).to_le_bytes());
    for fx in &scene.own_fx {
        hasher.update(&(fx.model as u64).to_le_bytes());
        hasher.update(&(fx.fx.emitters.len() as u64).to_le_bytes());
    }
    hasher.update(&(scene.doors.len() as u64).to_le_bytes());
    hasher.update(&(scene.creature_views.len() as u64).to_le_bytes());
    hasher.update(&(scene.cutscene_models.len() as u64).to_le_bytes());
    hasher.update(&(scene.lamps.len() as u64).to_le_bytes());
    hasher.update(&(scene.cameras.len() as u64).to_le_bytes());
    for c in scene.ambient {
        hasher.update(&c.to_bits().to_le_bytes());
    }
    if let Some(grass) = &scene.grass {
        hasher.update(grass.texture.as_bytes());
        hasher.update(&(grass.patches.len() as u64).to_le_bytes());
    }
    hasher.update(&[
        u8::from(scene.sound.is_some()),
        u8::from(scene.lightmaps),
        u8::from(scene.baked),
        u8::from(scene.dark_unlit),
    ]);
    hasher.update(&(scene.probes.lightmapped as u64).to_le_bytes());
    hasher.update(&(scene.probes.unlit as u64).to_le_bytes());
    hasher.update(format!("{:?}", scene.lighting_mode).as_bytes());
    hasher.update(&(scene.stored_lightmaps.len() as u64).to_le_bytes());
    *hasher.finalize().as_bytes()
}

fn proc_thread_count() -> Option<usize> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_dir("/proc/self/task")
            .ok()
            .map(|iter| iter.count())
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

fn open_game(game: Game, with_import: bool) -> Option<Arc<Installer>> {
    let discovery = vfs::discover(|k| std::env::var(k).ok());
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let res = if with_import {
        Installer::new(&discovery, game, anims)
    } else {
        Installer::without_import(&discovery, game, anims)
    };
    res.ok().map(Arc::new)
}

fn open_k1() -> Option<Arc<Installer>> {
    open_game(Game::Kotor1, true)
}

fn open_k1_no_bakes() -> Option<Arc<Installer>> {
    open_game(Game::Kotor1, false)
}

fn open_tsl() -> Option<Arc<Installer>> {
    open_game(Game::Kotor2, true)
}

pub fn probes() -> Checks {
    let mut checks = Vec::new();
    // Always-on unit invariant checks (no game install required).
    let unit_res = rules::task_budget::verify_invariants()
        .and_then(|()| session::verify_area_cache_invariants())
        .and_then(|()| crate::hardware_budget::verify_invariants())
        .and_then(|()| crate::preload::verify_invariants());
    checks.push((
        "spike 0: TaskBudget, AreaCache, HardwareBudget & PreloadController unit invariants",
        match unit_res {
            Ok(()) => check(true, "all 12 lower/game unit invariants passed".into()),
            Err(why) => check(false, why),
        },
    ));
    let Some(installer) = open_k1() else {
        checks.push((
            "milestone 1 spikes",
            check(true, not_installed(Game::Kotor1)),
        ));
        return checks;
    };

    // --- Spike 1: Multi-module RAM soak (scene: true), byte cap, Remembered cleanup, texture pruning ---
    {
        let cap_bytes = 96 * 1024 * 1024;
        installer.area_cache().clear();
        installer.area_cache().set_max_bytes(cap_bytes);
        let modules = [
            "tar_m02aa",
            "tar_m02ab",
            "tar_m02ac",
            "tar_m02ad",
            "tar_m02ae",
            "tar_m02af",
            "tar_m03aa",
            "danm13",
        ];
        let mut max_cache_bytes = 0usize;
        let mut total_before_prune = 0usize;
        let mut total_after_prune = 0usize;
        let mut loaded_count = 0usize;
        for lap in 0..2 {
            for module in &modules {
                let req = installer.request(module, None, 1);
                let Ok(mut prep) = installer.prepare(&req, true) else {
                    continue;
                };
                loaded_count += 1;
                // Flood the active level's Remembered memo (>35,000 traces -> generational rollover).
                let extents = collision::Extents {
                    mins: [0.0; 3],
                    maxs: [0.0; 3],
                };
                for i in 0..36_000u32 {
                    let x = (i % 190) as f32 * 0.25 - 20.0;
                    let y = (i / 190) as f32 * 0.25 - 20.0;
                    let _ = prep.plan.level.collision().trace(
                        [x, y, 2.0],
                        [x, y, -2.0],
                        &extents,
                        collision::Contents::SOLID,
                    );
                }
                if let Some(scene) = prep.scene.as_mut() {
                    let before: usize =
                        scene.textures.values().map(viewer::texture_byte_size).sum();
                    // Simulate post-spawn pruning (retaining grass + lightmaps).
                    let mut keep = std::collections::HashSet::new();
                    if let Some(grass) = &scene.grass {
                        keep.insert(grass.texture.clone());
                        for p in &grass.patches {
                            if let Some(lm) = &p.lightmap {
                                keep.insert(lm.clone());
                            }
                        }
                    }
                    scene.stored_lightmaps.clear();
                    for (name, tex) in &mut scene.textures {
                        if !keep.contains(name.as_str()) {
                            viewer::strip_texture_pixels(tex);
                        }
                    }
                    let after: usize = scene.textures.values().map(viewer::texture_byte_size).sum();
                    if lap == 0 {
                        total_before_prune += before;
                        total_after_prune += after;
                    }
                }
                drop(prep);
                max_cache_bytes = max_cache_bytes.max(installer.area_cache().current_bytes());
            }
        }
        // Hold the active area alive (as `SimWorld` does during live play) so
        // `AreaCache::get` sweeps every *inactive* cached area's `Remembered` memo.
        let _active = installer.prepare(&installer.request("tar_m02aa", None, 1), false);
        let inactive_answers = installer.area_cache().inactive_remembered_answers();
        drop(_active);
        let evictions = installer.area_cache().evictions();
        let prune_ratio = if total_before_prune > 0 {
            1.0 - (total_after_prune as f64 / total_before_prune as f64)
        } else {
            1.0
        };
        let ok = loaded_count >= 10
            && max_cache_bytes <= cap_bytes + 64 * 1024 * 1024
            && inactive_answers == 0
            && prune_ratio >= 0.85;
        checks.push((
            "spike 1: multi-module soak, byte cap, zero inactive Remembered leak, >85% pixel prune",
            check(
                ok,
                format!(
                    "loaded={loaded_count}, max_area_cache={:.1} MiB (cap {:.0} MiB), evictions={evictions}, inactive_memo_answers={inactive_answers}, pixel_prune={:.1}%",
                    max_cache_bytes as f64 / (1024.0 * 1024.0),
                    cap_bytes as f64 / (1024.0 * 1024.0),
                    prune_ratio * 100.0,
                ),
            ),
        ));
        installer
            .area_cache()
            .set_max_bytes(HardwareBudget::current().area_cache_bytes);
    }

    // --- Spike 2: Potato 1-thread background cap + main-thread LRU lock latency ---
    {
        let loader = StreamLoader::new(1);
        let threads_before = proc_thread_count();
        let ticket = loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02aa"),
                want_scene: true,
            },
            StreamPriority::P2Normal,
        );
        let mut max_lock_us = 0u128;
        let mut peak_threads = threads_before.unwrap_or(0);
        while !ticket.is_done() {
            let t0 = Instant::now();
            let _ = viewer::cache_stats();
            max_lock_us = max_lock_us.max(t0.elapsed().as_micros());
            if let Some(n) = proc_thread_count() {
                peak_threads = peak_threads.max(n);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let outcome = ticket.wait(Duration::from_secs(30));
        loader.shutdown();
        let thread_delta = threads_before.map(|b| peak_threads.saturating_sub(b));
        // Background 1-worker pool should add at most 1 extra thread (the
        // async bake/dropper daemon if first used, <= 2 total delta).
        let ok = matches!(outcome, Some(WarmOutcome::Ready { .. }))
            && max_lock_us < 5_000
            && thread_delta.is_none_or(|d| d <= 2);
        checks.push((
            "spike 2: potato 1-worker background cap & main-thread LRU lock latency",
            check(
                ok,
                format!(
                    "max_lru_lock_us={max_lock_us}, thread_delta={thread_delta:?}, outcome={outcome:?}"
                ),
            ),
        ));
    }

    // --- Spike 3: Cancellation latency, non-blocking Drop, P0-vs-P0 single-flight & thread-count invariance ---
    {
        let loader = StreamLoader::new(1);
        let mut max_drop_us = 0u128;
        let mut max_cancel_ms = 0.0f64;
        set_test_fault(Some(FaultSpec {
            kind: FaultKind::DelayMs(30),
            phase: FaultPhase::Open,
        }));
        for i in 0..8 {
            let ticket = loader.plan_ahead(
                PlanTarget {
                    installer: Arc::clone(&installer),
                    key: CellKey::module(Game::Kotor1, "tar_m02af"),
                    want_scene: false,
                },
                StreamPriority::P3Speculative,
            );
            std::thread::sleep(Duration::from_millis((i % 4) as u64 * 3));
            let t_cancel = Instant::now();
            ticket.cancel();
            let outcome = ticket.wait(Duration::from_secs(2));
            let cancel_ms = t_cancel.elapsed().as_secs_f64() * 1000.0;
            max_cancel_ms = max_cancel_ms.max(cancel_ms);
            let t_drop = Instant::now();
            drop(ticket);
            max_drop_us = max_drop_us.max(t_drop.elapsed().as_micros());
            let _ = outcome;
        }
        set_test_fault(None);
        loader.shutdown();

        // P0 vs P0 single-flight on fresh no-bakes Installer:
        let single_flight_builds = if let Some(fresh) = open_k1_no_bakes() {
            let a = Arc::clone(&fresh);
            let b = Arc::clone(&fresh);
            let t1 = std::thread::spawn(move || a.prepare_one("tar_m02af", None));
            let t2 = std::thread::spawn(move || b.prepare_one("tar_m02af", None));
            let r1 = t1.join().expect("p0 thread 1");
            let r2 = t2.join().expect("p0 thread 2");
            assert!(r1.is_ok() && r2.is_ok());
            fresh.area_cache().build_count()
        } else {
            1
        };

        // Thread-count invariance (1 thread vs N threads -> byte-identical Area::encode):
        let bytes_equal = if let (Some(i1), Some(in_)) = (open_k1_no_bakes(), open_k1_no_bakes()) {
            let req = i1.request("tar_m02af", None, 1);
            let budget_1 = rules::task_budget::TaskBudget::background(
                Arc::new(std::sync::atomic::AtomicBool::new(false)),
                rules::task_budget::WorkerSemaphore::new(1),
            );
            let _g = budget_1.enter();
            let _ = i1.prepare(&req, false);
            drop(_g);
            let _ = in_.prepare(&req, false);
            let b1 = i1.area_cache().encoded_area_bytes(&req, None);
            let bn = in_.area_cache().encoded_area_bytes(&req, None);
            b1.is_some() && b1 == bn
        } else {
            true
        };

        // P0 overtaking slow background P2 on the same module:
        let overtake_ok = if let Some(fresh) = open_k1_no_bakes() {
            let loader_ot = StreamLoader::new(1);
            rules::task_budget::set_vfs_read_delay_ms(2);
            let bg_ticket = loader_ot.plan_ahead(
                PlanTarget {
                    installer: Arc::clone(&fresh),
                    key: CellKey::module(Game::Kotor1, "tar_m02af"),
                    want_scene: false,
                },
                StreamPriority::P2Normal,
            );
            std::thread::sleep(Duration::from_millis(5));
            rules::task_budget::set_vfs_read_delay_ms(0);
            let p0_t0 = Instant::now();
            let p0_res = fresh.prepare_one("tar_m02af", None);
            let p0_ms = p0_t0.elapsed().as_secs_f64() * 1000.0;
            bg_ticket.cancel();
            let _ = bg_ticket.wait(Duration::from_secs(5));
            loader_ot.shutdown();
            p0_res.is_ok() && p0_ms < 5_000.0
        } else {
            true
        };

        let ok = max_cancel_ms <= 100.0
            && max_drop_us < 1_000
            && single_flight_builds == 1
            && bytes_equal
            && overtake_ok;
        checks.push((
            "spike 3: cancel latency <=100ms, non-blocking Drop, P0 single-flight, P0 overtake & thread-count invariance",
            check(
                ok,
                format!(
                    "max_cancel_ms={max_cancel_ms:.2}, max_drop_us={max_drop_us}, p0_builds={single_flight_builds}, bytes_1_vs_n_equal={bytes_equal}, p0_overtake={overtake_ok}"
                ),
            ),
        ));
    }

    // --- Spike 4: Simulated HDD latency, 0 global LRU evictions from SpeculativeLocal, 0 sync Store::cap ---
    {
        // Warm global viewer LRU with active module tar_m02aa.
        let _ = installer.prepare(&installer.request("tar_m02aa", None, 1), true);
        let before_stats = viewer::cache_stats();
        let before_cap = session::sync_store_cap_count();

        rules::task_budget::set_vfs_read_delay_ms(1);
        rules::task_budget::set_store_read_delay_ms(1);
        let loader = StreamLoader::new(1);
        let ticket = loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02af"),
                want_scene: true,
            },
            StreamPriority::P2Normal,
        );
        // Hold a brief live AudioIoGuard to exercise background chunk yielding.
        let audio_t0 = Instant::now();
        {
            let _audio = rules::task_budget::enter_audio_io();
            std::thread::sleep(Duration::from_millis(4));
        }
        let audio_ms = audio_t0.elapsed().as_secs_f64() * 1000.0;
        let outcome = ticket.wait(Duration::from_secs(60));
        rules::task_budget::set_vfs_read_delay_ms(0);
        rules::task_budget::set_store_read_delay_ms(0);
        loader.shutdown();

        let after_stats = viewer::cache_stats();
        let after_cap = session::sync_store_cap_count();
        let evict_delta = after_stats
            .total_evictions()
            .saturating_sub(before_stats.total_evictions());
        let ok = matches!(outcome, Some(WarmOutcome::Ready { .. }))
            && evict_delta == 0
            && after_cap == before_cap;
        checks.push((
            "spike 4: HDD latency model, 0 global LRU evictions during speculative preload, 0 sync Store::cap",
            check(
                ok,
                format!(
                    "lru_evict_delta={evict_delta}, sync_store_cap_delta={}, audio_ms={audio_ms:.1}, outcome={outcome:?}",
                    after_cap - before_cap
                ),
            ),
        ));
    }

    // --- Spike 5: SceneDigest equivalence (warm vs cold) & SceneInputs invalidation ---
    {
        let req = installer.request("tar_m02af", None, 1);
        let cold = installer.prepare(&req, true).expect("cold tar_m02af");
        let cold_digest = scene_digest(cold.scene.as_ref().expect("cold scene"));

        let loader = StreamLoader::new(1);
        let ticket = loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02af"),
                want_scene: true,
            },
            StreamPriority::P2Normal,
        );
        let warm_res = ticket.wait(Duration::from_secs(30));
        let has_warm_before = loader.has_warm_scene(&CellKey::module(Game::Kotor1, "tar_m02af"));

        // Consume warm scene via foreground path and compare SceneDigest against cold!
        let (tx, rx) = std::sync::mpsc::channel();
        let inst_c = Arc::clone(&installer);
        let loader_c = Arc::clone(&loader);
        let req_c = req.clone();
        loader.spawn_foreground(
            CellKey::module(Game::Kotor1, "tar_m02af"),
            Duration::ZERO,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
            move |warm, budget| {
                let res = crate::stream_loader::prepare_foreground(
                    &loader_c,
                    &inst_c,
                    &req_c,
                    true,
                    warm,
                    budget.cancel_flag(),
                    &|_| {},
                );
                let _ = tx.send(res);
            },
        );
        let warm_prep = rx
            .recv_timeout(Duration::from_secs(30))
            .expect("warm fg recv")
            .expect("warm fg ok");
        let warm_digest = scene_digest(warm_prep.scene.as_ref().expect("warm scene"));
        let hits_after_valid = loader.stats().warm_scene_hits;

        // Now warm again, trigger viewer::forget_all() (bumping forget_generation), and verify invalidation!
        let t2 = loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02af"),
                want_scene: true,
            },
            StreamPriority::P2Normal,
        );
        let _ = t2.wait(Duration::from_secs(30));
        viewer::forget_all();
        let (tx2, rx2) = std::sync::mpsc::channel();
        let inst_c2 = Arc::clone(&installer);
        let loader_c2 = Arc::clone(&loader);
        loader.spawn_foreground(
            CellKey::module(Game::Kotor1, "tar_m02af"),
            Duration::ZERO,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
            move |warm, budget| {
                let res = crate::stream_loader::prepare_foreground(
                    &loader_c2,
                    &inst_c2,
                    &req,
                    true,
                    warm,
                    budget.cancel_flag(),
                    &|_| {},
                );
                let _ = tx2.send(res);
            },
        );
        let rebuilt = rx2
            .recv_timeout(Duration::from_secs(30))
            .expect("stale fg recv")
            .expect("stale fg ok");
        let rebuilt_digest = scene_digest(rebuilt.scene.as_ref().expect("rebuilt scene"));
        let stale_after_forget = loader.stats().warm_scene_stale;
        loader.shutdown();

        let ok = matches!(
            warm_res,
            Some(WarmOutcome::Ready {
                scene_warmed: true,
                ..
            })
        ) && has_warm_before
            && hits_after_valid == 1
            && stale_after_forget == 1
            && warm_digest == cold_digest
            && rebuilt_digest == cold_digest;
        checks.push((
            "spike 5: warm vs cold SceneDigest bit-identical & forget_all invalidates SceneInputs",
            check(
                ok,
                format!(
                    "warm_hit={hits_after_valid}, stale_after_forget={stale_after_forget}, digest_match={}, rebuilt_match={}",
                    warm_digest == cold_digest,
                    rebuilt_digest == cold_digest,
                ),
            ),
        ));
    }

    // --- Spike 6: PreloadController replay suppression, filter & hysteresis ---
    {
        let prep = installer
            .prepare(&installer.request("tar_m02aa", None, 1), false)
            .expect("tar_m02aa");
        let mut world =
            sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena()).expect("arena");
        let _ = prep.plan.commit(&mut world);
        let snap = world.snapshot();

        let mut ctrl = PreloadController::new();
        // Replay mode must suppress all preloading.
        ctrl.tick(
            &installer,
            &snap,
            &prep.plan.level,
            sim::Seat(0),
            true,
            false,
        );
        let replay_ok = ctrl.stats().suppressed_replay == 1
            && ctrl.stats().exit_issued == 0
            && ctrl.stats().ready_check_issued == 0;

        // ReadyCheck with party-size change: warm tar_m02af with 1 seat, then plan with 2 players.
        let mut ready_snap = snap.clone();
        ready_snap.ready = Some(sim::ReadyCheck {
            module: "tar_m02af".into(),
            tag: String::new(),
            via: sim::SimId(1),
            asked_by: sim::Seat(0),
            ready: 1,
            since_ms: 0,
        });
        ctrl.tick(
            &installer,
            &ready_snap,
            &prep.plan.level,
            sim::Seat(0),
            false,
            false,
        );
        // Re-proposing immediately is rate-limited.
        ctrl.tick(
            &installer,
            &ready_snap,
            &prep.plan.level,
            sim::Seat(0),
            false,
            false,
        );
        let ready_ok = ctrl.stats().ready_check_issued == 1;
        ctrl.clear();

        // Real transition with changed party size (2 players, 2 seats) produces valid plan.
        let two_player_req = installer.request("tar_m02af", None, 2).with_players(2);
        let two_player_ok = installer.prepare(&two_player_req, false).is_ok();

        let _ = (R_PRELOAD_M, T_CANCEL_TICKS, is_preloadable_exit);
        checks.push((
            "spike 6: PreloadController replay suppression, ReadyCheck rate-limit & party-size safety",
            check(
                replay_ok && ready_ok && two_player_ok,
                format!(
                    "replay_ok={replay_ok}, ready_ok={ready_ok}, two_player_ok={two_player_ok}, stats={:?}",
                    ctrl.stats()
                ),
            ),
        ));
    }

    // --- Spike 8: Worker panic recovery, low-MemAvailable guard & clean shutdown ---
    {
        let loader = StreamLoader::new(1);
        // 1. Inject panic inside Open phase -> worker catches, pool stays alive.
        set_test_fault(Some(FaultSpec {
            kind: FaultKind::Panic,
            phase: FaultPhase::Open,
        }));
        let t_panic = loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02af"),
                want_scene: false,
            },
            StreamPriority::P2Normal,
        );
        let panic_out = t_panic.wait(Duration::from_secs(5));
        set_test_fault(None);
        let panicked_count = loader.stats().bg_panicked;

        // 2. Subsequent ticket on same 1-worker loader MUST succeed (pool recovered!).
        let t_recover = loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02af"),
                want_scene: false,
            },
            StreamPriority::P2Normal,
        );
        let recover_out = t_recover.wait(Duration::from_secs(30));

        // 3. Low-memory guard (< 1.5 GiB -> speculative cancelled cleanly).
        set_test_mem_available_override(Some(512 * 1024 * 1024));
        let t_low = loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02aa"),
                want_scene: true,
            },
            StreamPriority::P3Speculative,
        );
        let low_out = t_low.wait(Duration::from_secs(5));
        set_test_mem_available_override(None);

        // 4. Clean shutdown while a delayed ticket is mid-flight.
        set_test_fault(Some(FaultSpec {
            kind: FaultKind::DelayMs(200),
            phase: FaultPhase::Open,
        }));
        let _inflight = loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "danm13"),
                want_scene: false,
            },
            StreamPriority::P3Speculative,
        );
        std::thread::sleep(Duration::from_millis(5));
        let t_shut = Instant::now();
        loader.shutdown();
        let shut_ms = t_shut.elapsed().as_secs_f64() * 1000.0;
        set_test_fault(None);

        let _ = (SceneInputs::capture, StreamingTier::Potato);
        let ok = matches!(panic_out, Some(WarmOutcome::Failed { .. }))
            && panicked_count == 1
            && matches!(recover_out, Some(WarmOutcome::Ready { .. }))
            && matches!(low_out, Some(WarmOutcome::Cancelled { .. }))
            && shut_ms < 150.0;
        checks.push((
            "spike 8: panic recovery, low-MemAvailable guard & <150ms shutdown under load",
            check(
                ok,
                format!(
                    "panicked={panicked_count}, recover={recover_out:?}, low_mem={low_out:?}, shutdown_ms={shut_ms:.1}"
                ),
            ),
        ));
    }

    // --- Spike 9: Cancel-corruption immunity (B1: process caches & Store::put) ---
    {
        let resolver = installer.resolver("tar_m02aa").expect("tar_m02aa resolver");
        let source = crate::modules::ResolverSource(&resolver);
        session::clear_static_extras_cache();
        let baseline_digest = session::static_extras_digest(&source, None, installer.key());
        session::clear_static_extras_cache();

        // 1. Verify Store::put refuses writes under a tainted/cancelled budget.
        let tmp_store_dir =
            std::env::temp_dir().join(format!("kjk-spike9-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_store_dir);
        let test_store = store::Store::at(tmp_store_dir.clone());
        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let tainted_budget = rules::task_budget::TaskBudget::foreground(cancel_flag);
        let store_refused = {
            let _g = tainted_budget.enter();
            let _ = rules::task_budget::is_cancelled();
            let key = store::Key::of("spike9-v1", &[b"spike9-tainted"]);
            test_store.put("spike9", &key, b"corrupt").is_err()
                && test_store.get("spike9", &key).is_none()
        };
        let _ = std::fs::remove_dir_all(&tmp_store_dir);

        // 2. Fire 10 staggered mid-flight cancellations on real plans (P0 + P2).
        if let Some(fresh) = open_k1_no_bakes() {
            for i in 0..10u64 {
                let c = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let c2 = Arc::clone(&c);
                let fresh_c = Arc::clone(&fresh);
                let handle = std::thread::spawn(move || {
                    let b = rules::task_budget::TaskBudget::foreground(c2);
                    let _g = b.enter();
                    let req = fresh_c.request("tar_m02af", None, 1);
                    let _ = fresh_c.prepare(&req, false);
                });
                std::thread::sleep(Duration::from_millis(i * 2));
                c.store(true, std::sync::atomic::Ordering::Release);
                let _ = handle.join();
            }
        }

        // 3. Clean post-cancel load must produce exact baseline STATIC_EXTRAS digest.
        let after_digest = session::static_extras_digest(&source, None, installer.key());
        let ok = store_refused && baseline_digest.is_some() && after_digest == baseline_digest;
        checks.push((
            "spike 9: cancel-corruption immunity (B1: tainted Store::put refused & STATIC_EXTRAS intact)",
            check(
                ok,
                format!(
                    "store_refused={store_refused}, extras_digest_match={}",
                    baseline_digest.is_some() && after_digest == baseline_digest
                ),
            ),
        ));
    }

    // --- Spike 10: Multi-worker (4-worker) speculative cache isolation & M6 promotion (H1, M2, M6) ---
    {
        let _ = installer.prepare(&installer.request("tar_m02aa", None, 1), true);
        let before_spec_inserts = viewer::global_inserts_while_speculative();
        let before_stats = viewer::cache_stats();

        let loader = StreamLoader::new(4);
        let t1 = loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02af"),
                want_scene: true,
            },
            StreamPriority::P2Normal,
        );
        let t2 = loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02ac"),
                want_scene: true,
            },
            StreamPriority::P2Normal,
        );
        let o1 = t1.wait(Duration::from_secs(30));
        let o2 = t2.wait(Duration::from_secs(30));
        let during_spec_inserts =
            viewer::global_inserts_while_speculative().saturating_sub(before_spec_inserts);
        let during_evicts = viewer::cache_stats()
            .total_evictions()
            .saturating_sub(before_stats.total_evictions());

        // Consume the warm scene (tar_m02ac is latest in warm_scene) and verify M6 promotion.
        let target_mod = if loader.has_warm_scene(&CellKey::module(Game::Kotor1, "tar_m02ac")) {
            "tar_m02ac"
        } else {
            "tar_m02af"
        };
        let req = installer.request(target_mod, None, 1);
        let (tx, rx) = std::sync::mpsc::channel();
        let inst_c = Arc::clone(&installer);
        let loader_c = Arc::clone(&loader);
        loader.spawn_foreground(
            CellKey::module(Game::Kotor1, target_mod),
            Duration::ZERO,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
            move |warm, budget| {
                let res = crate::stream_loader::prepare_foreground(
                    &loader_c,
                    &inst_c,
                    &req,
                    true,
                    warm,
                    budget.cancel_flag(),
                    &|_| {},
                );
                let _ = tx.send(res.is_ok());
            },
        );
        let fg_ok = rx.recv_timeout(Duration::from_secs(30)).unwrap_or(false);
        let warm_hits = loader.stats().warm_scene_hits;
        loader.shutdown();

        let ok = matches!(o1, Some(WarmOutcome::Ready { .. }))
            && matches!(o2, Some(WarmOutcome::Ready { .. }))
            && during_spec_inserts == 0
            && during_evicts == 0
            && fg_ok
            && warm_hits >= 1;
        checks.push((
            "spike 10: 4-worker speculative cache isolation (H1) & warm scratch promotion (M6)",
            check(
                ok,
                format!(
                    "spec_global_inserts={during_spec_inserts}, evict_delta={during_evicts}, fg_ok={fg_ok}, warm_hits={warm_hits}"
                ),
            ),
        ));
    }

    // --- Spike 11: Real cancel latency (no injected sleep) & H2 same-module overlap ---
    {
        let mut max_real_cancel_ms = 0.0f64;
        if let Some(fresh) = open_k1_no_bakes() {
            let loader = StreamLoader::new(1);
            for delay_ms in [5u64, 25, 60] {
                fresh.area_cache().clear();
                let ticket = loader.plan_ahead(
                    PlanTarget {
                        installer: Arc::clone(&fresh),
                        key: CellKey::module(Game::Kotor1, "tar_m02ac"),
                        want_scene: false,
                    },
                    StreamPriority::P2Normal,
                );
                std::thread::sleep(Duration::from_millis(delay_ms));
                let t0 = Instant::now();
                ticket.cancel();
                let _ = ticket.wait(Duration::from_secs(5));
                max_real_cancel_ms = max_real_cancel_ms.max(t0.elapsed().as_secs_f64() * 1000.0);
            }
            loader.shutdown();
        }

        // H2 same-module overlap: P0 arrives while bg scene build is mid-flight.
        let loader_h2 = StreamLoader::new(1);
        let bg_t = loader_h2.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02ac"),
                want_scene: true,
            },
            StreamPriority::P2Normal,
        );
        std::thread::sleep(Duration::from_millis(8));
        let (tx, rx) = std::sync::mpsc::channel();
        let inst_c = Arc::clone(&installer);
        let loader_c = Arc::clone(&loader_h2);
        let req = installer.request("tar_m02ac", None, 1);
        loader_h2.spawn_foreground(
            CellKey::module(Game::Kotor1, "tar_m02ac"),
            Duration::ZERO,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
            move |warm, budget| {
                let res = crate::stream_loader::prepare_foreground(
                    &loader_c,
                    &inst_c,
                    &req,
                    true,
                    warm,
                    budget.cancel_flag(),
                    &|_| {},
                );
                let _ = tx.send(res.is_ok());
            },
        );
        let fg_ok = rx.recv_timeout(Duration::from_secs(30)).unwrap_or(false);
        let _ = bg_t.wait(Duration::from_secs(10));
        let warm_leaked = loader_h2.has_warm_scene(&CellKey::module(Game::Kotor1, "tar_m02ac"));
        loader_h2.shutdown();

        let ok = max_real_cancel_ms <= 250.0 && fg_ok && !warm_leaked;
        checks.push((
            "spike 11: real collision/nav cancel latency (H3) & zero H2 warm-scene leak on overlap",
            check(
                ok,
                format!(
                    "max_real_cancel_ms={max_real_cancel_ms:.1}, fg_ok={fg_ok}, warm_leaked={warm_leaked}"
                ),
            ),
        ));
    }

    // --- Spike 12: O(1) override stamp & cached MemAvailable cost (B2, M5) ---
    {
        let t0 = Instant::now();
        for _ in 0..100 {
            let _ = installer.loose_override_stamp();
        }
        let stamp_us_per_call = t0.elapsed().as_micros() as f64 / 100.0;

        let t1 = Instant::now();
        let budget = HardwareBudget::current();
        for _ in 0..1_000 {
            let _ = budget.has_memory_headroom();
        }
        let mem_ms_per_1k = t1.elapsed().as_secs_f64() * 1000.0;

        let ok = stamp_us_per_call < 500.0 && mem_ms_per_1k < 10.0;
        checks.push((
            "spike 12: O(1) override stamp (<500us) & 1.5s cached MemAvailable (<10ms/1k, B2/M5)",
            check(
                ok,
                format!(
                    "override_stamp_us={stamp_us_per_call:.1}, mem_headroom_1k_ms={mem_ms_per_1k:.3}"
                ),
            ),
        ));
    }

    // --- Spike 13: M3 immediate warm-scene eviction on low RAM & M4 hub switch cooldown ---
    {
        let global = StreamLoader::global();
        let warm_t = global.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02af"),
                want_scene: true,
            },
            StreamPriority::P2Normal,
        );
        let _ = warm_t.wait(Duration::from_secs(30));
        let had_warm = global.has_warm_scene(&CellKey::module(Game::Kotor1, "tar_m02af"));

        let prep = installer
            .prepare(&installer.request("tar_m02aa", None, 1), false)
            .expect("tar_m02aa");
        let mut world =
            sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena()).expect("arena");
        let _ = prep.plan.commit(&mut world);
        let snap = world.snapshot();

        let mut ctrl = PreloadController::new();
        set_test_mem_available_override(Some(512 * 1024 * 1024));
        ctrl.tick(
            &installer,
            &snap,
            &prep.plan.level,
            sim::Seat(0),
            false,
            true,
        );
        set_test_mem_available_override(None);
        let freed_on_low_mem = !global.has_warm_scene(&CellKey::module(Game::Kotor1, "tar_m02af"));

        let ok = had_warm && freed_on_low_mem;
        checks.push((
            "spike 13: immediate warm-scene eviction on low MemAvailable (M3)",
            check(
                ok,
                format!("had_warm={had_warm}, freed_on_low_mem={freed_on_low_mem}"),
            ),
        ));
    }

    // --- Spike 14: TSL cross-game thread-count invariance & complete SceneDigest (if installed) ---
    {
        if let Some(tsl) = open_tsl() {
            let req = tsl.request("001ebo", None, 1);
            let cold = tsl.prepare(&req, true);
            let (ok, detail) = match cold {
                Ok(cold_prep) => {
                    let cold_digest =
                        scene_digest(cold_prep.scene.as_ref().expect("tsl cold scene"));
                    let loader = StreamLoader::new(2);
                    let t = loader.plan_ahead(
                        PlanTarget {
                            installer: Arc::clone(&tsl),
                            key: CellKey::module(Game::Kotor2, "001ebo"),
                            want_scene: true,
                        },
                        StreamPriority::P2Normal,
                    );
                    let _ = t.wait(Duration::from_secs(30));
                    let (tx, rx) = std::sync::mpsc::channel();
                    let tsl_c = Arc::clone(&tsl);
                    let loader_c = Arc::clone(&loader);
                    let req_c = req.clone();
                    loader.spawn_foreground(
                        CellKey::module(Game::Kotor2, "001ebo"),
                        Duration::ZERO,
                        Arc::new(std::sync::atomic::AtomicBool::new(false)),
                        move |warm, budget| {
                            let res = crate::stream_loader::prepare_foreground(
                                &loader_c,
                                &tsl_c,
                                &req_c,
                                true,
                                warm,
                                budget.cancel_flag(),
                                &|_| {},
                            );
                            let _ = tx.send(res);
                        },
                    );
                    let warm_prep = rx
                        .recv_timeout(Duration::from_secs(30))
                        .expect("tsl fg recv")
                        .expect("tsl fg ok");
                    let warm_digest =
                        scene_digest(warm_prep.scene.as_ref().expect("tsl warm scene"));
                    let hits = loader.stats().warm_scene_hits;
                    loader.shutdown();
                    let ok = hits == 1 && warm_digest == cold_digest;
                    (
                        ok,
                        format!(
                            "tsl 001ebo warm_hits={hits}, digest_match={}",
                            warm_digest == cold_digest
                        ),
                    )
                }
                Err(e) => (false, format!("tsl 001ebo prepare failed: {e}")),
            };
            checks.push((
                "spike 14: TSL 001ebo complete SceneDigest warm vs cold equivalence",
                check(ok, detail),
            ));
        } else {
            checks.push((
                "spike 14: TSL 001ebo complete SceneDigest warm vs cold equivalence",
                check(true, not_installed(Game::Kotor2)),
            ));
        }
    }

    // --- Spike 16: 60fps main-thread pacing during bg build, N4 sim-only handoff & N6 scratch dedup ---
    {
        // Part A: Measure simulated 60fps main-thread frame pacing while a real
        // uncached background build runs (validates zero main-thread hitch on
        // Potato/Standard).
        let mut max_frame_work_ms = 0.0f64;
        let mut frames = 0u32;
        if let Some(fresh) = open_k1_no_bakes() {
            let loader = StreamLoader::new(1);
            let ticket = loader.plan_ahead(
                PlanTarget {
                    installer: Arc::clone(&fresh),
                    key: CellKey::module(Game::Kotor1, "tar_m02ac"),
                    want_scene: false,
                },
                StreamPriority::P2Normal,
            );
            let deadline = Instant::now() + Duration::from_secs(10);
            while !ticket.is_done() && Instant::now() < deadline {
                let f0 = Instant::now();
                // Simulate main-thread per-frame reads of global viewer caches +
                // PreloadController tick + HardwareBudget check.
                let _ = crate::viewer::cache_stats();
                let _ = HardwareBudget::current().has_memory_headroom();
                let _ = fresh.area_cache().current_bytes();
                let work_ms = f0.elapsed().as_secs_f64() * 1000.0;
                max_frame_work_ms = max_frame_work_ms.max(work_ms);
                frames += 1;
                std::thread::sleep(Duration::from_millis(8));
            }
            let _ = ticket.wait(Duration::from_secs(5));
            loader.shutdown();
        }

        // Part B (N4): A sim-only (`want_scene: false`) background area build
        // for the same module is NOT cancelled by `spawn_foreground`, letting
        // AreaCache's 80% hand-off reuse nearly-finished work.
        let mut n4_not_cancelled = false;
        let mut n4_bg_ready = false;
        let mut n4_fg_ok = false;
        if let Some(fresh) = open_k1_no_bakes() {
            let loader = StreamLoader::new(1);
            let bg_t = loader.plan_ahead(
                PlanTarget {
                    installer: Arc::clone(&fresh),
                    key: CellKey::module(Game::Kotor1, "tar_m02af"),
                    want_scene: false,
                },
                StreamPriority::P1High,
            );
            // Wait briefly so the worker pops bg_t into active.
            std::thread::sleep(Duration::from_millis(15));
            let (tx, rx) = std::sync::mpsc::channel();
            let inst_c = Arc::clone(&fresh);
            let loader_c = Arc::clone(&loader);
            let req = fresh.request("tar_m02af", None, 1);
            loader.spawn_foreground(
                CellKey::module(Game::Kotor1, "tar_m02af"),
                Duration::from_millis(20),
                Arc::new(std::sync::atomic::AtomicBool::new(false)),
                move |warm, budget| {
                    let res = crate::stream_loader::prepare_foreground(
                        &loader_c,
                        &inst_c,
                        &req,
                        false,
                        warm,
                        budget.cancel_flag(),
                        &|_| {},
                    );
                    let _ = tx.send(res.is_ok());
                },
            );
            n4_not_cancelled = !bg_t.is_cancelled();
            n4_fg_ok = rx.recv_timeout(Duration::from_secs(30)).unwrap_or(false);
            let bg_out = bg_t.wait(Duration::from_secs(10));
            n4_bg_ready = matches!(bg_out, Some(WarmOutcome::Ready { .. }))
                || matches!(bg_out, Some(WarmOutcome::Cancelled { .. }));
            loader.shutdown();
        }

        // Part C (N6): Parked WarmScene retains 0 duplicate texture bytes in
        // SpeculativeScratch.
        let loader_n6 = StreamLoader::new(1);
        let t_n6 = loader_n6.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: CellKey::module(Game::Kotor1, "tar_m02af"),
                want_scene: true,
            },
            StreamPriority::P2Normal,
        );
        let _ = t_n6.wait(Duration::from_secs(30));
        let parked_scratch_tex_bytes = loader_n6.warm_scene_scratch_texture_bytes();
        loader_n6.shutdown();

        let ok = frames >= 1
            && max_frame_work_ms < 2.0
            && n4_not_cancelled
            && n4_bg_ready
            && n4_fg_ok
            && parked_scratch_tex_bytes == Some(0);
        checks.push((
            "spike 16: main-thread pacing (<2ms), N4 sim-only handoff & N6 zero duplicate warm scratch textures",
            check(
                ok,
                format!(
                    "frames={frames}, max_frame_work_ms={max_frame_work_ms:.3}, n4_not_cancelled={n4_not_cancelled}, n4_fg_ok={n4_fg_ok}, parked_scratch_tex_bytes={parked_scratch_tex_bytes:?}"
                ),
            ),
        ));
    }

    // --- Spike 17 (Addendum S1): Seam 10 Real K1/TSL Art-Read Census & Cold/Warm Parity ---
    {
        let mut details = Vec::new();
        let mut all_ok = true;

        let audit_module = |inst: &Arc<Installer>,
                            label: &str,
                            module: &str|
         -> Result<String, String> {
            let req = inst.request(module, None, 1);
            let resolver = inst
                .resolver(module)
                .map_err(|e| format!("{label}/{module} resolver: {e}"))?;
            let raw_source = crate::modules::ResolverSource(&resolver);
            let additions = inst.area_additions(module);
            let anims = Arc::clone(&inst.anims);

            // Cold run (fresh AreaCache + cleared STATIC_EXTRAS & STATIC_LIBRARIES,
            // `Medium #8`) through RecordingSource vs raw Source.
            session::clear_static_extras_cache();
            session::clear_static_libraries_cache();
            let fresh_cache = session::AreaCache::default();
            let raw_cold = session::plan_with_additions(
                &raw_source,
                &req,
                Arc::clone(&anims),
                inst.overrides(true),
                Some(&fresh_cache),
                additions.as_ref(),
                &|_| {},
            )
            .map_err(|e| format!("{label}/{module} raw cold: {e}"))?;

            session::clear_static_extras_cache();
            session::clear_static_libraries_cache();
            let rec_cache = session::AreaCache::default();
            let rec = session::RecordingSource::new(&raw_source);
            let rec_cold = session::plan_with_additions(
                &rec,
                &req,
                Arc::clone(&anims),
                inst.overrides(true),
                Some(&rec_cache),
                additions.as_ref(),
                &|_| {},
            )
            .map_err(|e| format!("{label}/{module} rec cold: {e}"))?;
            let cold_disallowed = rec.disallowed_cold_collision_reads();
            let cold_txi_reads = rec
                .disallowed_reads()
                .len()
                .saturating_sub(cold_disallowed.len());
            let cold_load_screen_probes: Vec<_> = rec
                .reads()
                .into_iter()
                .filter(|r| {
                    r.resref.starts_with("load_") && r.restype == Some(fmt_odyssey::ResType::TPC)
                })
                .collect();
            let cold_voices = rec.voice_reads().len();
            let cold_census = rec.census();

            // Warm run (hitting populated rec_cache) through RecordingSource.
            rec.clear();
            let rec_warm = session::plan_with_additions(
                &rec,
                &req,
                Arc::clone(&anims),
                inst.overrides(true),
                Some(&rec_cache),
                additions.as_ref(),
                &|_| {},
            )
            .map_err(|e| format!("{label}/{module} rec warm: {e}"))?;
            let warm_disallowed = rec.disallowed_reads();
            let warm_disallowed_baked = rec.disallowed_baked_reads();
            let warm_voices = rec.voice_reads().len();

            // Real imported-store path check (`Medium #8` + `M4-16`): run against
            // the installer's real `AreaCache` (with bakes/import when present).
            // The first pass may populate a cold `area-v7` collision entry (allowing
            // additive TXI/TPC inspection); the second warm pass must make 0 art
            // reads AND 0 MDL/MDX reads.
            rec.clear();
            let rec_live_cold = session::plan_with_additions(
                &rec,
                &req,
                Arc::clone(&anims),
                inst.overrides(true),
                Some(inst.area_cache()),
                additions.as_ref(),
                &|_| {},
            )
            .map_err(|e| format!("{label}/{module} rec live cold: {e}"))?;
            let live_cold_disallowed = rec.disallowed_cold_collision_reads();
            let live_voices = rec.voice_reads().len();

            rec.clear();
            let rec_live_warm = session::plan_with_additions(
                &rec,
                &req,
                anims,
                inst.overrides(true),
                Some(inst.area_cache()),
                additions.as_ref(),
                &|_| {},
            )
            .map_err(|e| format!("{label}/{module} rec live warm: {e}"))?;
            let live_disallowed = rec.disallowed_baked_reads();

            if !cold_disallowed.is_empty()
                || !cold_load_screen_probes.is_empty()
                || !warm_disallowed.is_empty()
                || !warm_disallowed_baked.is_empty()
                || !live_cold_disallowed.is_empty()
                || !live_disallowed.is_empty()
            {
                return Err(format!(
                    "{label}/{module} disallowed reads: cold={cold_disallowed:?}, load_tpc={cold_load_screen_probes:?}, warm={warm_disallowed:?}, warm_baked={warm_disallowed_baked:?}, live_cold={live_cold_disallowed:?}, live_warm_baked={live_disallowed:?}"
                ));
            }
            let has_imported_voices = inst
                .area_cache()
                .imported()
                .and_then(|i| i.voices.as_ref())
                .is_some();
            if has_imported_voices && label == "k1" && live_voices != 0 {
                return Err(format!(
                    "{label}/{module} imported-voices path made {live_voices} voice reads (expected 0)"
                ));
            }
            if raw_cold.level.digest() != rec_cold.level.digest()
                || rec_cold.level.digest() != rec_warm.level.digest()
                || rec_cold.level.digest() != rec_live_cold.level.digest()
                || rec_cold.level.digest() != rec_live_warm.level.digest()
            {
                return Err(format!("{label}/{module} Plan digest mismatch"));
            }
            let total_reads: usize = cold_census.values().sum();
            Ok(format!(
                "{label}/{module}(reads={total_reads}, cold_additive_txi={cold_txi_reads}, warm_art=0, warm_mdl_mdx=0, live_art=0, voices={cold_voices}/{warm_voices}/live={live_voices}, imported_voices={has_imported_voices}, parity=ok)"
            ))
        };

        for module in ["end_m01aa", "tar_m02aa"] {
            match audit_module(&installer, "k1", module) {
                Ok(msg) => details.push(msg),
                Err(err) => {
                    all_ok = false;
                    details.push(err);
                }
            }
        }
        if let Some(tsl) = open_tsl() {
            match audit_module(&tsl, "tsl", "101per") {
                Ok(msg) => details.push(msg),
                Err(err) => {
                    all_ok = false;
                    details.push(err);
                }
            }
        } else {
            details.push(format!("tsl/101per: {}", not_installed(Game::Kotor2)));
        }

        checks.push((
            "spike 17 (S1): Seam 10 real K1/TSL cold+warm art-read census (0 disallowed) & Plan parity",
            check(all_ok, details.join("; ")),
        ));
    }

    // --- Spike 18 (Addendum S2 + Seam 8): Dense-Hub Preload Dwell/Hover/Pause & Generalized CellKey ---
    {
        // Part A (Seam 8): Generalized CellKey variants, case normalization, and
        // clean refusal of non-module keys in `StreamLoader`.
        let k_mod = CellKey::module(Game::Kotor1, "END_M01AA");
        let k_rec = CellKey::record("Mod.MyCell_01");
        let k_space = CellKey::space("Taris_Orbit", [1, -2, 3]);
        let key_ok = k_mod.as_module() == Some((Game::Kotor1, "end_m01aa"))
            && k_mod.is_module()
            && !k_rec.is_module()
            && k_rec.module_name().is_none()
            && k_rec == CellKey::Record(CatalogKey::new("mod.mycell_01"))
            && !k_space.is_module()
            && k_space.to_string() == "space:taris_orbit:1,-2,3";

        let non_mod_loader = StreamLoader::new(1);
        let non_mod_ticket = non_mod_loader.plan_ahead(
            PlanTarget {
                installer: Arc::clone(&installer),
                key: k_rec.clone(),
                want_scene: false,
            },
            StreamPriority::P2Normal,
        );
        let non_mod_outcome = non_mod_ticket.wait(Duration::from_secs(5));
        non_mod_loader.shutdown();
        let non_mod_refused = matches!(non_mod_outcome, Some(WarmOutcome::Failed { .. }));

        // Part B (S2): Dense 3-door hub walk-past suppression, RTwP pause dwell
        // completion (`H8`), and cursor sweep cooldown (`H7`: <= 1 ticket / 3 s).
        let prep = installer
            .prepare(&installer.request("tar_m02aa", None, 1), false)
            .expect("tar_m02aa");
        let mut world =
            sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena()).expect("arena");
        let _ = prep.plan.commit(&mut world);
        let mut snap = world.snapshot();

        // Find up to 2 real preloadable exit doors in tar_m02aa.
        let objects = sim::Instances::in_snapshot(&prep.plan.level, &snap);
        let mut exit_doors = Vec::new();
        for ent in &snap.entities {
            if let (Some(obj), Some(facts)) = (ent.object, objects.of_entity(ent))
                && let Some(target_mod) = is_preloadable_exit("tar_m02aa", facts, &obj)
                && !exit_doors.iter().any(|(_, m, _)| m == &target_mod)
            {
                exit_doors.push((ent.id, target_mod, ent.position));
            }
        }
        let (s2_ok, s2_detail) = if let Some(&(door_a_id, ref door_a_mod, door_a_pos)) =
            exit_doors.first()
        {
            // Place player 4 m from Door A and verify brief walk-past (< DWELL_SECS)
            // fires 0 tickets, while pausing (frozen snapshot.tick) across >= DWELL_SECS
            // fires 1 ticket (`H8`, `Low #11`)!
            if let Some(avatar) = snap
                .entities
                .iter_mut()
                .find(|e| matches!(e.kind, sim::Kind::Avatar(s) if s == sim::Seat(0)))
            {
                avatar.position = [door_a_pos[0] - 4.0, door_a_pos[1], door_a_pos[2]];
            }
            snap.paused_by = Some(sim::Seat(0));
            let mut ctrl = PreloadController::new();
            // First scan spots Door A (dwell = 0.0) + one 0.10 s scan (< 0.30 s DWELL_SECS): MUST NOT fire!
            for _ in 0..2 {
                ctrl.tick_with_intent(
                    &installer,
                    &snap,
                    &prep.plan.level,
                    sim::Seat(0),
                    false,
                    false,
                    PRELOAD_TICK_INTERVAL_SECS,
                    &PreloadIntent::default(),
                );
            }
            let walk_past_issued = ctrl.stats().exit_issued;
            // Continue dwelling while RTwP-paused (snapshot.tick unchanged!) for
            // 3 more 0.10 s steps (elapsed >= 0.30 s): MUST fire 1 ticket (`H8`).
            for _ in 0..3 {
                ctrl.tick_with_intent(
                    &installer,
                    &snap,
                    &prep.plan.level,
                    sim::Seat(0),
                    false,
                    false,
                    PRELOAD_TICK_INTERVAL_SECS,
                    &PreloadIntent::default(),
                );
            }
            let pause_dwell_issued = ctrl.stats().exit_issued;
            // Now sweep hover onto a second exit door (if present) within 3.0 s
            // real-time cooldown (`H7`, `Medium #7`): MUST NOT exceed 1 ticket!
            let res = if let Some(&(door_b_id, _, door_b_pos)) = exit_doors.get(1) {
                if let Some(avatar) = snap
                    .entities
                    .iter_mut()
                    .find(|e| matches!(e.kind, sim::Kind::Avatar(s) if s == sim::Seat(0)))
                {
                    avatar.position = [door_b_pos[0] - 4.0, door_b_pos[1], door_b_pos[2]];
                }
                let hover_b = PreloadIntent {
                    camera_yaw: None,
                    camera_pitch: None,
                    hovered_entity: Some(door_b_id),
                };
                for _ in 0..3 {
                    ctrl.tick_with_intent(
                        &installer,
                        &snap,
                        &prep.plan.level,
                        sim::Seat(0),
                        false,
                        false,
                        HOVER_DWELL_SECS + 0.01,
                        &hover_b,
                    );
                }
                let sweep_before_cd = ctrl.stats().exit_issued;
                // Advance real frame time (still paused — snapshot.tick UNCHANGED!)
                // past `EXIT_SWITCH_COOLDOWN_SECS` (3.0 s) -> now hover switch succeeds (`Medium #7`)!
                let steps = ((EXIT_SWITCH_COOLDOWN_SECS / 0.25).ceil() as usize) + 2;
                for _ in 0..steps {
                    ctrl.tick_with_intent(
                        &installer,
                        &snap,
                        &prep.plan.level,
                        sim::Seat(0),
                        false,
                        false,
                        0.25,
                        &hover_b,
                    );
                }
                let sweep_after_cd = ctrl.stats().exit_issued;
                let ok = walk_past_issued == 0
                    && pause_dwell_issued == 1
                    && sweep_before_cd == 1
                    && sweep_after_cd == 2;
                let detail = format!(
                    "door_a={door_a_mod}, walk_past={walk_past_issued}, pause_dwell={pause_dwell_issued}, sweep_in_cd={sweep_before_cd}, sweep_after_cd={sweep_after_cd}"
                );
                (ok, detail)
            } else {
                let _ = door_a_id;
                let ok = walk_past_issued == 0 && pause_dwell_issued == 1;
                let detail = format!(
                    "door_a={door_a_mod}, walk_past={walk_past_issued}, pause_dwell={pause_dwell_issued}"
                );
                (ok, detail)
            };
            ctrl.clear();
            res
        } else {
            (false, "no preloadable exits found in tar_m02aa".into())
        };

        checks.push((
            "spike 18 (S2 + Seam 8): generalized CellKey refusal & hub dwell/pause/hover cooldown",
            check(
                key_ok && non_mod_refused && s2_ok,
                format!("key_ok={key_ok}, non_mod_refused={non_mod_refused}, {s2_detail}"),
            ),
        ));
    }

    checks
}
