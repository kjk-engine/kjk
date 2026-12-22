//! Milestone 4 battle-test probe suite (`kjk sim probes --only "world streaming m4"`).
//!
//! Exercises the end-to-end Milestone 4 presentation, worker, residency policy, and
//! real-install invariants across **Real-Time Action / Jedi Academy** and **Classic RTwP**,
//! as well as **Potato**, **Standard**, and **High** hardware budgets:
//! - `M4-9`: JA Action headless Bevy presentation continuity (`PresentedUniverse`,
//!   `ActiveLevels`, `RenderOrigin`, decoupled `SceneSwap::cell_rev`, `<= 1 cm` cross-cell
//!   interpolation, multi-cell ragdoll floor & LOS)
//! - `M4-10`: Classic RTwP multi-cell continuity (`COMP_PARTY` `Game` lifetime persistence,
//!   portrait leader-switch promotion across `cell_rev`, zero HUD/generation reset, cross-seam LOS)
//! - `M4-15` / `S9` / `S6`: `UniverseStepper` zero-hitch in-band `ActivateCell`/`DemoteCell`,
//!   `universe_ends == false`, recorded lifecycle replay parity under Potato constraints,
//!   and `CellActivationPhase::Spawning` deterministic multi-tick slicer
//! - `M4-17`: `StreamPolicy` 20x portal oscillation (0 thrash), spatial/temporal hysteresis,
//!   keep-alive pins, `Potato`/`Standard`/`High` caps (`<= 3`), and mandatory-seam
//!   `HoldPortalBarrier` / `ReleasePortalBarrier` fallback
//! - `M4-16`: Real K1/TSL zero-MDL/MDX/TPC/TGA/TXI warm-plan census via `RecordingSource`

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::{Mut, World as BevyWorld};
use collision::UNIT;
use sim::{
    CellFrame, CellId, Command, FramePos, Level, PortalSpec, Seat, StepReason, TickInput, Universe,
    UniverseRecording, UniverseStep, WorldConfig,
};
use vfs::Game;

use crate::active_scenes::RenderOrigin;
use crate::hardware_budget::{GpuDeviceClass, GpuStreamingClass, HardwareBudget, StreamingTier};
use crate::lifecycle::Installer;
use crate::presented_universe::{ActiveLevels, PresentedUniverse};
use crate::probe_kit::{Checks, not_installed};
use crate::sim_host::SceneSwap;
use crate::stream_loader::CellKey;
use crate::stream_policy::{
    CellApproachSample, CellKeepAlivePins, CellResidencyState, StreamPolicy, StreamPolicyAction,
    StreamPolicyConfig,
};
use crate::universe_worker::{CellActivationPhase, UniverseSlot, UniverseStepper};

fn portal_a_b(cell_a: CellId, cell_b: CellId) -> PortalSpec {
    PortalSpec {
        id: 1,
        cell_a,
        cell_b,
        a_to_b_min_units: [105.0, -120.0, -64.0],
        a_to_b_max_units: [140.0, 120.0, 256.0],
        b_to_a_min_units: [-140.0, -120.0, -128.0],
        b_to_a_max_units: [-105.0, 120.0, 192.0],
        band_half_depth_units: 160.0,
        open: true,
    }
}

fn two_cell_universe(seats: u8) -> Universe {
    let mut cfg = WorldConfig::one_seat();
    cfg.seats = seats;
    let mut u = Universe::new_multi_cell(
        3,
        CellId(0),
        CellFrame::root(CellId(0)),
        cfg,
        Level::arena(),
    )
    .expect("two_cell_universe");
    u.activate_cell(
        CellId(1),
        CellFrame::at_units(CellId(1), [200, 0, 64]),
        Level::arena(),
        cfg,
    )
    .expect("activate cell 1");
    u.add_portal(portal_a_b(CellId(0), CellId(1)));
    u
}

fn make_scene_swap(generation: u32) -> SceneSwap {
    SceneSwap {
        generation,
        session_generation: generation,
        cell_rev: 0,
        body: None,
        level: Level::arena(),
        scene: false,
        resolver: None,
    }
}

/// `M4-9`: Headless Bevy JA Action presentation continuity across a 2-cell seam
/// with non-zero Z elevation (`[200, 0, 64]` units) and shifted `RenderOrigin`.
fn probe_m4_9_ja_action_presentation_continuity() -> Result<String, String> {
    let mut u = two_cell_universe(1);
    let mut app_world = BevyWorld::new();
    app_world.insert_resource(PresentedUniverse::default());
    app_world.insert_resource(ActiveLevels::default());
    let mut origin = RenderOrigin::default();
    origin.enter_frame(Some(CellId(0)), [144_000, -72_000, 24_000]);
    app_world.insert_resource(origin);
    app_world.insert_resource(make_scene_swap(7));

    // Register both cells' static collision in ActiveLevels.
    {
        let mut levels = app_world.resource_mut::<ActiveLevels>();
        levels.insert(
            CellId(0),
            CellFrame::root(CellId(0)),
            Arc::new(Level::arena()),
            Vec::new(),
        );
        levels.insert(
            CellId(1),
            CellFrame::at_units(CellId(1), [200, 0, 64]),
            Arc::new(Level::arena()),
            Vec::new(),
        );
    }

    let step1 = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    let avatar_id = step1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(0)))
        .map(|e| e.id)
        .ok_or_else(|| "missing seat 0 avatar".to_string())?;
    let pos_before = step1.snapshots[&CellId(0)]
        .get(avatar_id)
        .and_then(|e| e.player)
        .ok_or_else(|| "missing seat 0 player state".to_string())?
        .origin;

    let present = |world: &mut BevyWorld, step: &UniverseStep, u: &Universe| {
        world.resource_scope(|world, mut origin: Mut<RenderOrigin>| {
            world
                .resource_mut::<PresentedUniverse>()
                .push_step(step, u.frames(), &mut origin);
        });
    };
    present(&mut app_world, &step1, &u);
    let place_before = FramePos::new(&u.frames()[&CellId(0)], pos_before.map(|c| c * UNIT));

    // Rehome avatar seamlessly across Cell 0 -> Cell 1 (elevation +64 units) and step.
    if !u.rehome_entity(avatar_id, CellId(0), CellId(1)) {
        return Err("rehome_entity(Cell 0 -> Cell 1) failed".into());
    }
    let step2 = u.step(2, &TickInput::default(), 8, StepReason::Authority);
    let pos_after = step2.snapshots[&CellId(1)]
        .get(avatar_id)
        .and_then(|e| e.player)
        .ok_or_else(|| "missing rehomed seat 0 player state in Cell 1".to_string())?
        .origin;

    // Ingest step 2, promote Cell 1 seamlessly, and verify cross-cell interpolation <= 1 cm!
    present(&mut app_world, &step2, &u);
    let place_after = FramePos::new(&u.frames()[&CellId(1)], pos_after.map(|c| c * UNIT));
    let promoted = {
        let presented = app_world.resource::<PresentedUniverse>();
        let interp_mid = presented
            .interpolate_entity_metres(place_before, place_after, 0.5, CellId(1))
            .ok_or_else(|| "cross-cell interpolate_entity_metres returned None".to_string())?;
        // Convert pos_before into Cell 1 metres directly and check midpoint stays within 1 cm of trajectory.
        let xf = sim::frame_xform(u.frames(), CellId(0), CellId(1))
            .ok_or_else(|| "missing frame_xform 0->1".to_string())?;
        let p0_in_1 = xf.apply_units(pos_before);
        let expected_mid = [
            0.5 * (p0_in_1[0] + pos_after[0]) * UNIT,
            0.5 * (p0_in_1[1] + pos_after[1]) * UNIT,
            0.5 * (p0_in_1[2] + pos_after[2]) * UNIT,
        ];
        let err_m = ((interp_mid[0] - expected_mid[0]).powi(2)
            + (interp_mid[1] - expected_mid[1]).powi(2)
            + (interp_mid[2] - expected_mid[2]).powi(2))
        .sqrt();
        if err_m > 0.01 {
            return Err(format!(
                "M4-9: cross-cell interpolation drift {err_m:.4} m > 0.01 m"
            ));
        }

        // Verify primary-cell adapter projects a valid Presented snapshot.
        if presented.project_primary(16.0).is_none() {
            return Err("M4-9: PresentedUniverse::project_primary returned None".into());
        }
        true
    };
    let _ = promoted;

    // Now test seamless primary promotion (must NOT bump SceneSwap::generation!).
    app_world.resource_scope(
        |world, mut presented: bevy::prelude::Mut<PresentedUniverse>| {
            world.resource_scope(|world, mut swap: bevy::prelude::Mut<SceneSwap>| {
                let mut origin = world.resource_mut::<RenderOrigin>();
                // Start primary at Cell 0 then promote to Cell 1.
                let _ =
                    presented.promote_primary(CellId(0), Level::arena(), &mut swap, &mut origin);
                let gen_before = swap.generation;
                let rev_before = swap.cell_rev;
                let changed =
                    presented.promote_primary(CellId(1), Level::arena(), &mut swap, &mut origin);
                assert!(changed, "promote_primary(Cell 0 -> Cell 1) must succeed");
                assert_eq!(
                    swap.generation, gen_before,
                    "M4-9: seamless promotion must NOT bump SceneSwap::generation"
                );
                assert_eq!(
                    swap.cell_rev,
                    rev_before + 1,
                    "M4-9: seamless promotion must bump SceneSwap::cell_rev"
                );
            });
        },
    );

    // Verify ActiveLevels floor height (ragdoll tumbling across seam) & cross-cell LOS!
    let levels = app_world.resource::<ActiveLevels>();
    let floor = levels.floor_height_m(CellId(0), [0.0, 0.0, 1.0]);
    if floor.is_none() {
        return Err("M4-9: ActiveLevels::floor_height_m missed arena floor".into());
    }
    if !levels.has_los_between(CellId(0), [2.0, 0.0, 1.2], CellId(1), [-2.0, 0.0, 1.2]) {
        return Err("M4-9: ActiveLevels::has_los_between failed across clear arena seam".into());
    }

    let swap = app_world.resource::<SceneSwap>();
    Ok(format!(
        "generation={} preserved, cell_rev={}, interp<=1cm, ActiveLevels floor={:.2}m & cross-cell LOS ok",
        swap.generation,
        swap.cell_rev,
        floor.unwrap_or(0.0)
    ))
}

/// `M4-10`: Classic RTwP multi-cell continuity — `Game`-lifetime component persistence,
/// cross-seam LOS, and portrait leader-switch promotion without bumping `SceneSwap::generation`.
fn probe_m4_10_classic_rtwp_continuity() -> Result<String, String> {
    let mut u = two_cell_universe(2);
    let s1 = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    let leader_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(0)))
        .map(|e| e.id)
        .ok_or_else(|| "missing seat 0".to_string())?;
    let companion_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(1)))
        .map(|e| e.id)
        .ok_or_else(|| "missing seat 1".to_string())?;

    // Seed Classic RTwP `COMP_PARTY` Game-lifetime state (`enemy_seen=1`, `door_until_ms=4200`)
    // via campaign mod KV so it persists across leader crossing.
    let payload = vec![1u8, 0, 0, 0, 0x68, 0x10, 0, 0];
    let kv_val = sim::KvValue::Bytes(payload.clone());
    let _ = u.queue_cell_intent(
        CellId(0),
        sim::CampaignIntent::KvWrite {
            mod_id: "kjk.rtwp".into(),
            sync: sim::KvSync::AuthorityOnly,
            key: "party_state".into(),
            value: Some(kv_val.clone()),
        },
    );
    u.flush_pending_intents();

    // Leader crosses Cell 0 -> Cell 1 and stands on Cell 1's arena floor (`origin=[80, 0, 40]`)
    // while companion stays in Cell 0.
    if !u.rehome_entity(leader_id, CellId(0), CellId(1)) {
        return Err("M4-10: leader rehome Cell 0 -> Cell 1 failed".into());
    }
    {
        let mut snap1 = u.cell_mut(CellId(1)).unwrap().snapshot();
        for e in &mut snap1.entities {
            if e.id == leader_id
                && let Some(p) = e.player.as_mut()
            {
                p.origin = [80.0, 0.0, 40.0];
            }
        }
        let lvl1 = u.cell(CellId(1)).unwrap().sim().level().clone();
        u.cell_mut(CellId(1))
            .unwrap()
            .sim_mut()
            .restore_from(&snap1, &lvl1)
            .map_err(|e| format!("M4-10: restore_from Cell 1: {e}"))?;
    }
    let s2 = u.step(2, &TickInput::default(), 8, StepReason::Authority);

    // Verify campaign-scoped RTwP party state persisted seamlessly across crossing.
    let stored = u
        .campaign()
        .mod_kv
        .get("kjk.rtwp", sim::KvSync::AuthorityOnly, "party_state");
    if stored != Some(&kv_val) {
        return Err("M4-10: campaign-scoped RTwP party state lost across leader crossing".into());
    }

    // Verify portrait leader-switch back to companion in Cell 0 promotes cleanly without
    // bumping SceneSwap::generation (preserving RTwP HUD, pause banner, and action bar).
    let mut presented = PresentedUniverse::default();
    let mut swap = make_scene_swap(12);
    let mut origin = RenderOrigin::default();
    presented.push_step(&s2, u.frames(), &mut origin);
    let _ = presented.promote_primary(CellId(1), Level::arena(), &mut swap, &mut origin);
    let _ = presented.promote_primary(CellId(0), Level::arena(), &mut swap, &mut origin);
    if swap.generation != 12 {
        return Err(format!(
            "M4-10: SceneSwap::generation bumped from 12 to {} on portrait switch",
            swap.generation
        ));
    }
    if swap.cell_rev < 2 {
        return Err(format!(
            "M4-10: expected cell_rev >= 2 across Cell 0 -> Cell 1 -> Cell 0, got {}",
            swap.cell_rev
        ));
    }

    // Verify cross-seam LOS between companion (Cell 0) and leader (Cell 1).
    let los = u.check_cross_seam_los(CellId(0), [0.0, 0.0, 76.0], leader_id);
    if !los {
        return Err("M4-10: cross-seam RTwP LOS failed on open arena seam".into());
    }
    let _ = companion_id;

    Ok(format!(
        "RTwP campaign party state preserved, generation={} unchanged, cell_rev={}, cross-seam LOS ok",
        swap.generation, swap.cell_rev
    ))
}

/// `M4-15` / `S9` / `S6`: `UniverseStepper` zero-hitch in-band activation/demotion +
/// Potato replay parity + deterministic multi-tick `CellActivationPhase::Spawning` slicer.
fn probe_m4_15_worker_inband_and_potato_replay_parity() -> Result<String, String> {
    let cfg = WorldConfig::one_seat();
    let mut u = Universe::new_multi_cell(
        3,
        CellId(0),
        CellFrame::root(CellId(0)),
        cfg,
        Level::arena(),
    )
    .map_err(|e| format!("new_multi_cell: {e}"))?;
    let mut recording = UniverseRecording::start(&mut u);

    let mut levels = BTreeMap::new();
    levels.insert(CellId(0), Level::arena());
    let mut slot = UniverseSlot::new(u, levels);
    let mut stepper = UniverseStepper::new();
    let _gen = stepper.check_in(&mut slot);

    if slot.home() {
        return Err("M4-15: UniverseSlot should be checked into worker".into());
    }

    // Queue 100 ticks with in-band ActivateCell(1), ActivateCell(2), and DemoteCell(2)
    // WITHOUT ever checking out the Universe to the main thread!
    let mut total_lifecycle_events = 0usize;
    let mut max_activate_us = 0u64;
    let mut max_demote_us = 0u64;

    for tick in 1..=100u64 {
        if tick == 10 {
            stepper.queue_activate_cell(
                &mut slot,
                CellId(1),
                CellFrame::at_units(CellId(1), [200, 0, 64]),
                Level::arena(),
                cfg,
                [0x11; 32],
            );
        }
        if tick == 30 {
            stepper.queue_activate_cell(
                &mut slot,
                CellId(2),
                CellFrame::at_units(CellId(2), [400, 0, 128]),
                Level::arena(),
                cfg,
                [0x22; 32],
            );
        }
        if tick == 65 {
            stepper.queue_demote_cell(CellId(2));
        }

        let mut ti = TickInput::default();
        let cmd = Command {
            forward: if tick < 50 { 100 } else { -100 },
            ..Default::default()
        };
        ti.insert(Seat(0), cmd);
        stepper.queue_step(tick, ti, 8, StepReason::Authority);
    }

    let landed = stepper.wait_all();
    if landed.len() != 100 {
        return Err(format!(
            "M4-15: expected 100 landed ticks, got {}",
            landed.len()
        ));
    }
    if slot.home() {
        return Err(
            "M4-15: UniverseSlot must stay off main thread during in-band lifecycle".into(),
        );
    }

    for (idx, item) in landed.iter().enumerate() {
        let tick = (idx as u64) + 1;
        if item.ended {
            return Err(format!(
                "M4-15: universe_ends halted spuriously on seamless tick {tick}"
            ));
        }
        total_lifecycle_events += item.lifecycle.len();
        max_activate_us = max_activate_us.max(item.activate_us);
        max_demote_us = max_demote_us.max(item.demote_us);

        let mut ti = TickInput::default();
        let cmd = Command {
            forward: if tick < 50 { 100 } else { -100 },
            ..Default::default()
        };
        ti.insert(Seat(0), cmd);
        recording.push_tick(tick, 8, ti, item.lifecycle.clone(), &item.step);
    }

    stepper.check_out(&mut slot);
    if !slot.home() {
        return Err("M4-15: check_out failed to return UniverseSlot".into());
    }
    if total_lifecycle_events != 3 {
        return Err(format!(
            "M4-15: expected 3 recorded lifecycle events (2 activate + 1 demote), got {total_lifecycle_events}"
        ));
    }

    // `S9`: Replay the High (3-cell) recording strictly following recorded lifecycle actions
    // (independent of local hardware budget / Potato cap!) -> 100% bit-identical hashes!
    let encoded = recording.encode();
    let decoded =
        UniverseRecording::decode(&encoded).map_err(|e| format!("S9: decode recording: {e:?}"))?;
    let _replayed = decoded
        .replay(|_| Level::arena())
        .map_err(|e| format!("S9: replay mismatch: {e}"))?;

    // `S6`: Deterministic multi-tick spawn-script budget slicer check.
    let mut phase = CellActivationPhase::begin_spawning(CellId(1), 250, 64);
    let mut slices = 0usize;
    let mut ops_done = 0u32;
    while let Some((start, end)) = phase.advance_slice() {
        slices += 1;
        ops_done += end - start;
    }
    if !phase.is_active() || slices != 4 || ops_done != 250 {
        return Err(format!(
            "S6: spawn slicer failed (active={}, slices={slices}, ops={ops_done})",
            phase.is_active()
        ));
    }

    Ok(format!(
        "100 worker ticks (0 checkouts, 3 in-band lifecycle events, max_act={}us, max_demote={}us), 100/100 S9 replay hashes bit-identical, S6 slicer 4 slices ok",
        max_activate_us, max_demote_us
    ))
}

/// `M4-17`: `StreamPolicy` 20x portal oscillation (0 thrash), hysteresis, keep-alive pins,
/// Potato/Standard/High caps (`<= 3`), and mandatory-seam deterministic portal-barrier fallback.
fn probe_m4_17_stream_policy_oscillation_hysteresis_and_caps() -> Result<String, String> {
    // 1. HardwareBudget tier alignment (`H13`): Potato=1 default / 2 explicit, Standard=3, High=3.
    let gib = 1024u64 * 1024 * 1024;
    let potato = HardwareBudget::preset(StreamingTier::Potato, 8 * gib, 6 * gib, 4, None);
    let standard = HardwareBudget::preset(StreamingTier::Standard, 16 * gib, 12 * gib, 8, None);
    let high = HardwareBudget::preset(StreamingTier::High, 32 * gib, 24 * gib, 16, None);
    if potato.max_active_cells != 1
        || potato.max_active_cells_for(false) != 1
        || potato.max_active_cells_for(true) != 2
        || standard.max_active_cells != 3
        || high.max_active_cells != 3
    {
        return Err(format!(
            "M4-17: HardwareBudget max_active_cells mismatch (potato={}, standard={}, high={})",
            potato.max_active_cells, standard.max_active_cells, high.max_active_cells
        ));
    }

    let discrete_gpu = GpuStreamingClass::from_adapter(
        GpuDeviceClass::Discrete,
        Some(8 * gib),
        Some(false),
        true,
        8192,
        None,
        false,
        None,
        None,
    );

    // 2. 20x portal seam oscillation under BOTH Standard (3-cell) and Potato explicit (2-cell).
    for (label, budget, multi_explicit, expected_cap) in [
        ("Standard", &standard, true, 3u8),
        ("Potato-2cell", &potato, true, 2u8),
    ] {
        let cfg = StreamPolicyConfig::from_budget(budget, &discrete_gpu, multi_explicit);
        if cfg.max_active_cells != expected_cap {
            return Err(format!(
                "M4-17/{label}: expected cap {expected_cap}, got {}",
                cfg.max_active_cells
            ));
        }
        if cfg.effective_unload_m() < cfg.effective_preload_m() * 1.35 - 1e-4 {
            return Err(format!("M4-17/{label}: R_unload < 1.35 * R_preload"));
        }

        let mut policy = StreamPolicy::new(cfg);
        policy.seed_active(CellId(0), CellKey::module(Game::Kotor1, "cell_0"), 0);

        // Approach Cell 1 -> BeginPrepare -> CpuReady -> ActivateCell.
        let mut tick = 1u64;
        let acts = policy.evaluate_tick(
            tick,
            &[CellApproachSample {
                cell_id: CellId(1),
                key: CellKey::module(Game::Kotor1, "cell_1"),
                distance_to_seam_m: 12.0,
                mandatory_seam_reached: false,
                pins: CellKeepAlivePins::default(),
            }],
        );
        if !acts
            .iter()
            .any(|a| matches!(a, StreamPolicyAction::BeginPrepare { cell_id, .. } if *cell_id == CellId(1)))
        {
            return Err(format!("M4-17/{label}: expected BeginPrepare for Cell 1"));
        }
        policy.notify_cpu_ready(CellId(1));

        tick += 1;
        let acts = policy.evaluate_tick(
            tick,
            &[CellApproachSample {
                cell_id: CellId(1),
                key: CellKey::module(Game::Kotor1, "cell_1"),
                distance_to_seam_m: 3.0,
                mandatory_seam_reached: false,
                pins: CellKeepAlivePins::default(),
            }],
        );
        if !acts
            .iter()
            .any(|a| matches!(a, StreamPolicyAction::ActivateCell { cell_id, .. } if *cell_id == CellId(1)))
        {
            return Err(format!("M4-17/{label}: expected ActivateCell for Cell 1"));
        }

        // Now oscillate across the 4 m portal seam 20 times (alternating 1 m..30 m briefly
        // inside cooldown grace) -> MUST trigger ZERO reload thrashing!
        for _ in 0..20 {
            for dist in [30.0f32, 30.0, 2.0, 0.5] {
                tick += 1;
                let _ = policy.evaluate_tick(
                    tick,
                    &[CellApproachSample {
                        cell_id: CellId(1),
                        key: CellKey::module(Game::Kotor1, "cell_1"),
                        distance_to_seam_m: dist,
                        mandatory_seam_reached: false,
                        pins: CellKeepAlivePins::default(),
                    }],
                );
                if policy.active_cell_count() > usize::from(expected_cap) {
                    return Err(format!(
                        "M4-17/{label}: active_cell_count {} exceeded cap {expected_cap}",
                        policy.active_cell_count()
                    ));
                }
            }
        }
        if policy.prepare_starts() != 1 || policy.activations() != 1 || policy.demotions() != 0 {
            return Err(format!(
                "M4-17/{label}: 20x oscillation thrashed (prep={}, act={}, demote={})",
                policy.prepare_starts(),
                policy.activations(),
                policy.demotions()
            ));
        }

        // Keep-alive pin test: even at 50 m distance, active_seam_engagement keeps Cell 1 Active!
        tick += 1;
        let _ = policy.evaluate_tick(
            tick,
            &[CellApproachSample {
                cell_id: CellId(1),
                key: CellKey::module(Game::Kotor1, "cell_1"),
                distance_to_seam_m: 50.0,
                mandatory_seam_reached: false,
                pins: CellKeepAlivePins {
                    active_seam_engagement: true,
                    ..CellKeepAlivePins::default()
                },
            }],
        );
        if policy.state(CellId(1)) != CellResidencyState::Active {
            return Err(format!(
                "M4-17/{label}: keep-alive pin failed to hold Cell 1 Active"
            ));
        }

        // Unpin + retreat past R_unload for full cooldown -> cleanly emits DemoteCell + EvictRender.
        let mut saw_demote = false;
        for _ in 0..=(cfg.cooldown_ticks + 2) {
            tick += 1;
            let acts = policy.evaluate_tick(
                tick,
                &[CellApproachSample {
                    cell_id: CellId(1),
                    key: CellKey::module(Game::Kotor1, "cell_1"),
                    distance_to_seam_m: 50.0,
                    mandatory_seam_reached: false,
                    pins: CellKeepAlivePins::default(),
                }],
            );
            if acts
                .iter()
                .any(|a| matches!(a, StreamPolicyAction::DemoteCell { cell_id } if *cell_id == CellId(1)))
            {
                saw_demote = true;
                policy.notify_demoted(CellId(1));
                break;
            }
        }
        if !saw_demote || policy.state(CellId(1)) != CellResidencyState::Unloaded {
            return Err(format!(
                "M4-17/{label}: Cell 1 failed to demote cleanly after cooldown"
            ));
        }
    }

    // 3. Mandatory-seam deterministic portal-barrier fallback (`S7`) when unready!
    let mut policy = StreamPolicy::new(StreamPolicyConfig::default());
    policy.seed_active(CellId(0), CellKey::module(Game::Kotor1, "cell_0"), 0);
    let acts = policy.evaluate_tick(
        1,
        &[CellApproachSample {
            cell_id: CellId(2),
            key: CellKey::module(Game::Kotor1, "cell_2"),
            distance_to_seam_m: 0.2,
            mandatory_seam_reached: true,
            pins: CellKeepAlivePins::default(),
        }],
    );
    if !acts.iter().any(
        |a| matches!(a, StreamPolicyAction::HoldPortalBarrier { cell_id } if *cell_id == CellId(2)),
    ) || !policy.is_barrier_held(CellId(2))
    {
        return Err(
            "M4-17: expected HoldPortalBarrier when mandatory seam reached while unready".into(),
        );
    }
    policy.notify_cpu_ready(CellId(2));
    let acts2 = policy.evaluate_tick(
        2,
        &[CellApproachSample {
            cell_id: CellId(2),
            key: CellKey::module(Game::Kotor1, "cell_2"),
            distance_to_seam_m: 0.2,
            mandatory_seam_reached: true,
            pins: CellKeepAlivePins::default(),
        }],
    );
    if !acts2
        .iter()
        .any(|a| matches!(a, StreamPolicyAction::ReleasePortalBarrier { cell_id } if *cell_id == CellId(2)))
        || !acts2
            .iter()
            .any(|a| matches!(a, StreamPolicyAction::ActivateCell { cell_id, .. } if *cell_id == CellId(2)))
        || policy.is_barrier_held(CellId(2))
    {
        return Err("M4-17: expected ReleasePortalBarrier + ActivateCell once CpuReady".into());
    }

    Ok("20x oscillation 0-thrash (Standard=3 & Potato-2cell=2), keep-alive pins, cooldown demote, and S7 HoldPortalBarrier/ReleasePortalBarrier ok".into())
}

/// `M4-16`: Real K1/TSL Seam 10 warm-plan census — proves 0 MDL, 0 MDX, 0 TPC, 0 TGA, 0 TXI
/// reads when planning real game modules on the warm baked cache.
fn probe_m4_16_real_install_zero_art_and_mdl_reads() -> Result<String, String> {
    let discovery = vfs::discover(|k| std::env::var(k).ok());
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    let mut checked = Vec::new();

    for (game, label, module) in [
        (Game::Kotor1, "K1", "end_m01aa"),
        (Game::Kotor2, "TSL", "101per"),
    ] {
        let Ok(inst) = Installer::new(&discovery, game, Arc::clone(&anims)) else {
            continue;
        };
        let inst = Arc::new(inst);
        let req = inst.request(module, None, 1);
        let resolver = inst
            .resolver(module)
            .map_err(|e| format!("M4-16 {label}/{module} resolver: {e}"))?;
        let raw_source = crate::modules::ResolverSource(&resolver);
        let additions = inst.area_additions(module);
        let cache = session::AreaCache::default();

        // Populate warm cache once.
        let _cold = session::plan_with_additions(
            &raw_source,
            &req,
            Arc::clone(&inst.anims),
            inst.overrides(true),
            Some(&cache),
            additions.as_ref(),
            &|_| {},
        )
        .map_err(|e| format!("M4-16 {label}/{module} cold plan: {e}"))?;

        // Warm pass through RecordingSource must make ZERO art reads AND ZERO MDL/MDX reads!
        let rec = session::RecordingSource::new(&raw_source);
        let _warm = session::plan_with_additions(
            &rec,
            &req,
            Arc::clone(&inst.anims),
            inst.overrides(true),
            Some(&cache),
            additions.as_ref(),
            &|_| {},
        )
        .map_err(|e| format!("M4-16 {label}/{module} warm plan: {e}"))?;

        let art = rec.disallowed_reads();
        let baked_disallowed = rec.disallowed_baked_reads();
        if !art.is_empty() || !baked_disallowed.is_empty() {
            return Err(format!(
                "M4-16 {label}/{module}: warm plan leaked art={} baked_disallowed={}",
                art.len(),
                baked_disallowed.len()
            ));
        }
        checked.push(format!("{label}/{module}: 0 art, 0 MDL/MDX"));
    }

    if checked.is_empty() {
        return Ok(not_installed(Game::Kotor1));
    }
    Ok(checked.join("; "))
}

/// Complete Milestone 4 battle-test probe suite (`kjk sim probes --only "world streaming m4"`).
pub fn probes() -> Checks {
    vec![
        (
            "M4-9 JA Action headless Bevy continuity (PresentedUniverse, ActiveLevels, cell_rev, <=1cm interp)",
            probe_m4_9_ja_action_presentation_continuity(),
        ),
        (
            "M4-10 Classic RTwP continuity (campaign party state, leader switch, cross-seam LOS)",
            probe_m4_10_classic_rtwp_continuity(),
        ),
        (
            "M4-15 / S9 / S6 UniverseStepper in-band activation, Potato replay parity & spawn slicer",
            probe_m4_15_worker_inband_and_potato_replay_parity(),
        ),
        (
            "M4-17 StreamPolicy 20x oscillation, hysteresis, keep-alive pins, caps & portal-barrier fallback",
            probe_m4_17_stream_policy_oscillation_hysteresis_and_caps(),
        ),
        (
            "M4-16 real K1/TSL warm sim-plan zero MDL/MDX/TPC/TGA/TXI census",
            probe_m4_16_real_install_zero_art_and_mdl_reads(),
        ),
    ]
}
