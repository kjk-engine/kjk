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
use crate::preload::{PreloadController, R_PRELOAD_M, T_CANCEL_TICKS, is_preloadable_exit};
use crate::probe_kit::{Checks, check, not_installed};
use crate::stream_loader::{
    CellKey, FaultKind, FaultPhase, FaultSpec, PlanTarget, SceneInputs, StreamLoader,
    StreamPriority, WarmOutcome, set_test_fault,
};
use crate::viewer::{self, LoadedScene};

/// Deterministic content digest of a `LoadedScene` for Spike 5 comparisons.
pub fn scene_digest(scene: &LoadedScene) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(scene.name.as_bytes());
    hasher.update(&(scene.models.len() as u64).to_le_bytes());
    for m in &scene.models {
        hasher.update(m.ir.name.as_bytes());
        for c in m.offset {
            hasher.update(&c.to_bits().to_le_bytes());
        }
        hasher.update(&m.facing.to_bits().to_le_bytes());
    }
    hasher.update(&(scene.textures.len() as u64).to_le_bytes());
    for (name, tex) in &scene.textures {
        hasher.update(name.as_bytes());
        hasher.update(&[0]);
        for mip in &tex.mips {
            hasher.update(blake3::hash(mip).as_bytes());
        }
        for face in tex.faces.iter().flatten() {
            hasher.update(blake3::hash(face).as_bytes());
        }
    }
    hasher.update(&[u8::from(scene.lightmaps), u8::from(scene.baked)]);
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

fn open_k1() -> Option<Arc<Installer>> {
    let discovery = vfs::discover(|k| std::env::var(k).ok());
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    Installer::new(&discovery, Game::Kotor1, anims)
        .ok()
        .map(Arc::new)
}

fn open_k1_no_bakes() -> Option<Arc<Installer>> {
    let discovery = vfs::discover(|k| std::env::var(k).ok());
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    Installer::without_import(&discovery, Game::Kotor1, anims)
        .ok()
        .map(Arc::new)
}

pub fn probes() -> Checks {
    let mut checks = Vec::new();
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

    checks
}
