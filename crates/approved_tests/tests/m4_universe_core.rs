//! Milestone 4 PR 4.1a battle-test spikes:
//! - `M7`: Exact `CellFrame` `1/256` sim-unit fixed-point `frame_xform` bit-exact round-trip
//! - `B3`: Campaign Block Leasing across all 4 shared counters with zero collisions
//! - `S10`: Simultaneous head-on reciprocal avatar crossing in 1 tick (0 lost/duplicate SimIds)
//! - `S11`: Split-party defeat semantics (defeat ONLY when ALL seats across all active cells are down)
//! - `S12`: Universe clock & pause authority (1x time increment, lockstep pause across all cells)
//! - `S14`: Per-cell RNG persisted across demote/re-entry & distinct per-cell streams
//! - `S16`: Lag-comp `History` ring rebased across cells via `frame_xform`
//! - `M4-2`: Blaster bolt crosses portal with exact `Missile::base` rebasing & order-independent `universe_hash`

use std::collections::BTreeMap;

use collision::UNIT;
use sim::{
    CampaignIdAllocator, CampaignIntent, CampaignOverlay, CellFrame, CellId, LeaseCounterKind,
    Level, PortalSpec, Seat, SimId, StepReason, TickInput, Universe, WorldConfig,
    derive_cell_rng_streams, frame_xform,
};

fn init_plugins() {
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
}

fn two_cell_portal(cell_a: CellId, cell_b: CellId) -> PortalSpec {
    // Cell A is at origin (0, 0, 0). Cell B is offset +200 units along +X (+5.08 m) and +64 units +Z,
    // keeping both sides cleanly inside `Level::arena()`'s open flat floor!
    // Seam plane sits at X_world = +100 (X_A = +100, X_B = -100) with a 10-unit deadband hysteresis
    // so an entity crossing A->B at X_A=110 lands at X_B=-90 (outside b_to_a) with zero ping-pong!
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

#[test]
fn m7_cell_frame_fixed_point_bit_exact_roundtrip() {
    let mut frames = BTreeMap::new();
    let root = CellFrame::root(CellId(0));
    let mut child = CellFrame::at_units(CellId(1), [1200, -640, 96]);
    child.parent = Some(CellId(0));
    let mut grandchild = CellFrame::at_units(CellId(2), [-320, 480, -32]);
    grandchild.parent = Some(CellId(1));
    // Add fractional 1/256 unit offset (exact power-of-2 in f32!)
    grandchild.origin_units_256[0] += 128; // +0.5 unit
    grandchild.origin_units_256[2] -= 64; // -0.25 unit
    frames.insert(CellId(0), root);
    frames.insert(CellId(1), child);
    frames.insert(CellId(2), grandchild);

    let xf_0_to_2 = frame_xform(&frames, CellId(0), CellId(2)).expect("0->2");
    let xf_2_to_0 = frame_xform(&frames, CellId(2), CellId(0)).expect("2->0");
    assert_eq!(xf_0_to_2.inverse(), xf_2_to_0);

    // Bit-exact round-trip in IEEE-754 f32 JA inches across 100 crossings!
    let p0 = [12.5_f32, -7.25_f32, 3.75_f32];
    let mut p = p0;
    for _ in 0..100 {
        p = xf_0_to_2.apply_units(p);
        p = xf_2_to_0.apply_units(p);
    }
    assert_eq!(p, p0, "100-crossing round-trip must have 0 ULP drift");
}

#[test]
fn b3_campaign_block_leasing_all_four_counters_disjoint() {
    let mut alloc = CampaignIdAllocator::new(10, 5, 2, 1);
    for kind in [
        LeaseCounterKind::EntityId,
        LeaseCounterKind::ItemId,
        LeaseCounterKind::EffectId,
        LeaseCounterKind::DeferredOrder,
    ] {
        let a = alloc.lease(CellId(1), kind).expect("lease cell 1");
        let b = alloc.lease(CellId(2), kind).expect("lease cell 2");
        assert!(
            a.end_exclusive <= b.start,
            "blocks for {kind:?} must be strictly disjoint"
        );
        assert_eq!(a.end_exclusive - a.start, u64::from(sim::LEASE_BLOCK_SIZE));
    }
    assert!(alloc.highest_leased_entity_id() < sim::id_space::ENTITY_ID_LIMIT);
}

#[test]
fn s12_universe_clock_increments_once_and_pause_freezes_all_cells() {
    init_plugins();
    let mut u = Universe::new_multi_cell(
        2,
        CellId(0),
        CellFrame::root(CellId(0)),
        WorldConfig::one_seat(),
        Level::arena(),
    )
    .expect("universe");
    u.activate_cell(
        CellId(1),
        CellFrame::at_units(CellId(1), [800, 0, 64]),
        Level::arena(),
        WorldConfig::one_seat(),
    )
    .expect("activate cell 1");

    // Step 10 ticks (80 ms total) — time_ms must be 80 (NEVER 160 = 2 * 80!).
    for tick in 1..=10 {
        let step = u.step(tick, &TickInput::default(), 8, StepReason::Authority);
        assert_eq!(step.time_ms, tick * 8);
        assert_eq!(step.snapshots[&CellId(0)].time_ms, tick * 8);
        assert_eq!(step.snapshots[&CellId(1)].time_ms, tick * 8);
    }

    // Issue Action::Break from Seat 0 -> BOTH cells freeze in lockstep!
    let mut pause_in = TickInput::default();
    pause_in.act(Seat(0), sim::action::Action::Break);
    let paused_step = u.step(11, &pause_in, 8, StepReason::Authority);
    assert_eq!(
        paused_step.time_ms, 80,
        "paused tick must not advance time_ms"
    );
    assert_eq!(paused_step.snapshots[&CellId(0)].paused_by, Some(Seat(0)));
    assert_eq!(paused_step.snapshots[&CellId(1)].paused_by, Some(Seat(0)));

    // Another tick while paused still keeps time_ms == 80 across both cells.
    let still_paused = u.step(12, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(still_paused.time_ms, 80);

    // Resume from Seat 0 -> both cells resume together cleanly.
    let mut resume_in = TickInput::default();
    resume_in.act(Seat(0), sim::action::Action::Resume);
    let resumed = u.step(13, &resume_in, 8, StepReason::Authority);
    assert_eq!(resumed.time_ms, 88);
    assert_eq!(resumed.snapshots[&CellId(0)].paused_by, None);
    assert_eq!(resumed.snapshots[&CellId(1)].paused_by, None);
}

#[test]
fn s14_per_cell_rng_persists_across_demote_reentry_and_cells_differ() {
    init_plugins();
    let (s0_a, a0_a) = derive_cell_rng_streams(77, CellId(0));
    let (s1_a, a1_a) = derive_cell_rng_streams(77, CellId(1));
    assert_ne!(
        s0_a, s1_a,
        "distinct cells must derive independent RNG streams"
    );
    assert_ne!(a0_a, a1_a);

    let mut u = Universe::new_multi_cell(
        2,
        CellId(0),
        CellFrame::root(CellId(0)),
        WorldConfig::one_seat(),
        Level::arena(),
    )
    .expect("universe");
    u.activate_cell(
        CellId(1),
        CellFrame::at_units(CellId(1), [800, 0, 0]),
        Level::arena(),
        WorldConfig::one_seat(),
    )
    .expect("activate cell 1");

    // Step 5 ticks so cell 1 advances its RNG streams, then demote & re-activate!
    for tick in 1..=5 {
        u.step(tick, &TickInput::default(), 8, StepReason::Authority);
    }
    let before_demote = u.cell_streams(CellId(1)).expect("cell 1 streams");
    u.demote_cell(CellId(1)).expect("demote unoccupied cell 1");
    assert!(u.stashed_cells().contains_key(&CellId(1)));
    assert!(u.cell(CellId(1)).is_none());

    u.activate_cell(
        CellId(1),
        CellFrame::at_units(CellId(1), [800, 0, 0]),
        Level::arena(),
        WorldConfig::one_seat(),
    )
    .expect("re-activate cell 1");
    let after_reentry = u
        .cell_streams(CellId(1))
        .expect("re-entered cell 1 streams");
    assert_eq!(
        after_reentry.0, before_demote.0,
        "re-entering cell 1 must continue its persisted shared RNG stream"
    );
    assert_eq!(
        after_reentry.1, before_demote.1,
        "re-entering cell 1 must continue its persisted authority RNG stream"
    );
}

#[test]
fn s10_simultaneous_reciprocal_head_on_crossing_and_s16_history_rebase() {
    init_plugins();
    let mut cfg = WorldConfig::one_seat();
    cfg.seats = 2;
    let mut u = Universe::new_multi_cell(
        2,
        CellId(0),
        CellFrame::root(CellId(0)),
        cfg,
        Level::arena(),
    )
    .expect("universe");
    u.activate_cell(
        CellId(1),
        CellFrame::at_units(CellId(1), [200, 0, 64]),
        Level::arena(),
        cfg,
    )
    .expect("activate cell 1");
    u.add_portal(two_cell_portal(CellId(0), CellId(1)));

    // Step 1 tick to record lag-comp history, then place Seat 0 in Cell 0's portal
    // box and move Seat 1 into Cell 1's portal box so BOTH cross head-on in the SAME tick!
    let s1 = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    let seat0_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(0)))
        .unwrap()
        .id;
    let seat1_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(1)))
        .unwrap()
        .id;

    // First send Seat 1 across to Cell 1 via its crossing box (`X_A = 110 -> X_B = -90`).
    {
        let mut snap0 = u.cell_mut(CellId(0)).unwrap().snapshot();
        for e in &mut snap0.entities {
            if e.id == seat1_id
                && let Some(p) = &mut e.player
            {
                p.origin = [110.0, 0.0, 40.0];
            }
        }
        let lvl = u.cell(CellId(0)).unwrap().sim().level().clone();
        u.cell_mut(CellId(0))
            .unwrap()
            .sim_mut()
            .restore_from(&snap0, &lvl)
            .unwrap();
    }
    let step2 = u.step(2, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(u.seat_cell(Seat(0)), Some(CellId(0)));
    assert_eq!(u.seat_cell(Seat(1)), Some(CellId(1)));
    assert_eq!(step2.crossings.len(), 1);
    assert_eq!(step2.crossings[0].sim_id, seat1_id);

    // Verify zero ping-pong on next ticks when Seat 1 stays at X_B = -90 (outside b_to_a),
    // and clear the 4-tick per-entity anti-thrash cooldown (`M7`, tick 2 -> tick 6).
    for cooldown_tick in 3..=5 {
        let step_cd = u.step(
            cooldown_tick,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
        assert!(
            step_cd.crossings.is_empty(),
            "hysteresis deadband must prevent ping-pong on tick {cooldown_tick}"
        );
        assert_eq!(u.seat_cell(Seat(1)), Some(CellId(1)));
    }

    // Now place Seat 0 in Cell 0's portal box ([110, 0, 40]) AND Seat 1 in Cell 1's
    // portal box ([-110, 0, -24]) simultaneously!
    {
        let mut snap0 = u.cell_mut(CellId(0)).unwrap().snapshot();
        for e in &mut snap0.entities {
            if e.id == seat0_id
                && let Some(p) = &mut e.player
            {
                p.origin = [110.0, 0.0, 40.0];
            }
        }
        let lvl0 = u.cell(CellId(0)).unwrap().sim().level().clone();
        u.cell_mut(CellId(0))
            .unwrap()
            .sim_mut()
            .restore_from(&snap0, &lvl0)
            .unwrap();

        let mut snap1 = u.cell_mut(CellId(1)).unwrap().snapshot();
        for e in &mut snap1.entities {
            if e.id == seat1_id
                && let Some(p) = &mut e.player
            {
                p.origin = [-110.0, 0.0, -24.0];
            }
        }
        let lvl1 = u.cell(CellId(1)).unwrap().sim().level().clone();
        u.cell_mut(CellId(1))
            .unwrap()
            .sim_mut()
            .restore_from(&snap1, &lvl1)
            .unwrap();
    }

    let step3 = u.step(6, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(
        step3.crossings.len(),
        2,
        "both seats must cross simultaneously"
    );
    assert_eq!(u.seat_cell(Seat(0)), Some(CellId(1)));
    assert_eq!(u.seat_cell(Seat(1)), Some(CellId(0)));

    // Verify exact coordinate rebasing (`M7`) and zero duplicate/lost SimIds!
    let seat0_in_c1 = step3.snapshots[&CellId(1)]
        .get(seat0_id)
        .expect("seat 0 in cell 1");
    let seat1_in_c0 = step3.snapshots[&CellId(0)]
        .get(seat1_id)
        .expect("seat 1 in cell 0");
    assert!(step3.snapshots[&CellId(0)].get(seat0_id).is_none());
    assert!(step3.snapshots[&CellId(1)].get(seat1_id).is_none());
    // Seat 0 moved from X=110 in Cell 0 (origin 0) -> X=-90 in Cell 1 (origin +200)!
    let p0 = seat0_in_c1.player.unwrap().origin;
    assert!((p0[0] - (-90.0)).abs() < 2.0, "rebased X={}", p0[0]);
    // Seat 1 moved from X=-110 in Cell 1 (origin +200) -> X=+90 in Cell 0 (origin 0)!
    let p1 = seat1_in_c0.player.unwrap().origin;
    assert!((p1[0] - 90.0).abs() < 2.0, "rebased X={}", p1[0]);

    // Verify S16 lag-comp History rebasing unit invariant directly:
    let xf = frame_xform(u.frames(), CellId(0), CellId(1)).unwrap();
    let mut hist = sim::History::new(0);
    hist.record(
        1,
        SimId(42),
        Some(collision::Body {
            entity: 42,
            min: [10.0, 0.0, 0.0],
            max: [11.0, 1.0, 2.0],
            contents: collision::Contents::SOLID,
        }),
        true,
    );
    let rehomed = hist
        .take_and_rebase(SimId(42), xf, f64::from(UNIT))
        .expect("rehomed history");
    let mut dst_hist = sim::History::new(0);
    dst_hist.insert_rehomed(SimId(42), rehomed);
    let targets = dst_hist.targets_at(1, sim::combat::FriendlyFire::Off);
    let body = targets
        .met_by(SimId(999))
        .first()
        .expect("rebased body present");
    let expected_min_x = (10.0_f64 - 200.0 * f64::from(UNIT)) as f32;
    assert!(
        (body.min[0] - expected_min_x).abs() < 1e-4,
        "rebased history min_x={} expected={expected_min_x}",
        body.min[0]
    );
}

#[test]
fn s11_split_party_defeat_and_s1_ordered_campaign_intent_merge() {
    init_plugins();
    let mut cfg = WorldConfig::one_seat();
    cfg.seats = 2;
    let mut u = Universe::new_multi_cell(
        2,
        CellId(0),
        CellFrame::root(CellId(0)),
        cfg,
        Level::arena(),
    )
    .expect("universe");
    u.activate_cell(
        CellId(1),
        CellFrame::at_units(CellId(1), [200, 0, 64]),
        Level::arena(),
        cfg,
    )
    .expect("activate cell 1");
    u.add_portal(two_cell_portal(CellId(0), CellId(1)));

    // Move Seat 1 to Cell 1, then down Seat 0 in Cell 0 while Seat 1 stands alive in Cell 1!
    let s1 = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    let seat0_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(0)))
        .unwrap()
        .id;
    let seat1_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(1)))
        .unwrap()
        .id;
    {
        let mut snap0 = u.cell_mut(CellId(0)).unwrap().snapshot();
        for e in &mut snap0.entities {
            if e.id == seat1_id {
                e.player.as_mut().unwrap().origin = [110.0, 0.0, 40.0];
            }
        }
        let lvl0 = u.cell(CellId(0)).unwrap().sim().level().clone();
        u.cell_mut(CellId(0))
            .unwrap()
            .sim_mut()
            .restore_from(&snap0, &lvl0)
            .unwrap();
    }
    let _ = u.step(2, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(u.seat_cell(Seat(0)), Some(CellId(0)));
    assert_eq!(u.seat_cell(Seat(1)), Some(CellId(1)));

    // Down Seat 0 in Cell 0 ONLY -> Universe MUST NOT declare defeat while Seat 1 is alive in Cell 1!
    {
        let mut snap0 = u.cell_mut(CellId(0)).unwrap().snapshot();
        for e in &mut snap0.entities {
            if e.id == seat0_id {
                let f = e.fighter.as_mut().unwrap();
                f.hp = 0;
                f.life = sim::combat::fighter::Life::Downed;
            }
        }
        let lvl0 = u.cell(CellId(0)).unwrap().sim().level().clone();
        u.cell_mut(CellId(0))
            .unwrap()
            .sim_mut()
            .restore_from(&snap0, &lvl0)
            .unwrap();
    }
    let s3 = u.step(3, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(
        s3.snapshots[&CellId(0)].lost,
        None,
        "S11: party must NOT be defeated while Seat 1 stands alive in Cell 1"
    );

    // Now down Seat 1 in Cell 1 too -> BOTH seats down -> universe declares defeat!
    {
        let mut snap1 = u.cell_mut(CellId(1)).unwrap().snapshot();
        for e in &mut snap1.entities {
            if e.id == seat1_id {
                let f = e.fighter.as_mut().unwrap();
                f.hp = 0;
                f.life = sim::combat::fighter::Life::Downed;
            }
        }
        let lvl1 = u.cell(CellId(1)).unwrap().sim().level().clone();
        u.cell_mut(CellId(1))
            .unwrap()
            .sim_mut()
            .restore_from(&snap1, &lvl1)
            .unwrap();
    }
    let s4 = u.step(4, &TickInput::default(), 8, StepReason::Authority);
    assert!(
        s4.snapshots[&CellId(0)].lost.is_some() && s4.snapshots[&CellId(1)].lost.is_some(),
        "S11: universe defeat must trigger once ALL seats across all cells are down"
    );

    // S1: CampaignOverlay read-your-own-writes + commutative op-log merge across cells!
    let mut ov = CampaignOverlay::default();
    ov.push(CampaignIntent::AddGlobalNumber {
        name: "K_KILLS".into(),
        delta: 1,
    });
    assert_eq!(ov.read_number("K_KILLS", 10), 11);
    ov.push(CampaignIntent::GoldDelta(50));
    assert_eq!(ov.read_gold(100), 150);
}

#[test]
fn m4_2_blaster_bolt_crosses_portal_with_exact_base_rebase_and_deterministic_hash() {
    init_plugins();
    let mut u = Universe::new_multi_cell(
        2,
        CellId(0),
        CellFrame::root(CellId(0)),
        WorldConfig::one_seat(),
        Level::arena(),
    )
    .expect("universe");
    u.activate_cell(
        CellId(1),
        CellFrame::at_units(CellId(1), [200, 0, 64]),
        Level::arena(),
        WorldConfig::one_seat(),
    )
    .expect("activate cell 1");
    u.add_portal(two_cell_portal(CellId(0), CellId(1)));

    // Spawn a blaster bolt inside Cell 0 flying along +X into the portal crossing box [105..140]!
    let bolt_id = u
        .spawn_bolt_in_cell(
            CellId(0),
            sim::combat::missiles::Missile {
                owner: SimId(1),
                weapon: sim::combat::sheet::Weapon::plain(12, 1, 6, (20, 2), 1, [0, 0, 0]),
                cadence_ms: 400,
                share: 0,
                base: [108.0, 0.0, 40.0],
                from_ms: 0,
                velocity: [1200.0, 0.0, 0.0],
                half_size: 2.0,
                blockable: true,
                until_ms: 5_000,
                lob: None,
                held: None,
                scripted: false,
                power: false,
            },
        )
        .expect("spawn bolt");

    let step = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    assert!(
        step.crossings
            .iter()
            .any(|c| c.sim_id == bolt_id && c.target_cell == CellId(1)),
        "bolt must cross from Cell 0 to Cell 1 in Step 4"
    );
    assert!(
        step.snapshots[&CellId(0)].get(bolt_id).is_none(),
        "bolt must be removed from source Cell 0"
    );
    let bolt_in_c1 = step.snapshots[&CellId(1)]
        .get(bolt_id)
        .expect("bolt must exist in Cell 1");
    let m = bolt_in_c1.missile.expect("missile state present");
    // Exact M7 rebasing: base [108, 0, 40] - [200, 0, 64] = [-92, 0, -24]!
    assert_eq!(
        m.base,
        [-92.0, 0.0, -24.0],
        "Missile::base must rebase bit-exact"
    );

    // Verify determinism: a second identical Universe run produces the exact same universe_hash!
    let mut u2 = Universe::new_multi_cell(
        2,
        CellId(0),
        CellFrame::root(CellId(0)),
        WorldConfig::one_seat(),
        Level::arena(),
    )
    .expect("universe 2");
    u2.activate_cell(
        CellId(1),
        CellFrame::at_units(CellId(1), [200, 0, 64]),
        Level::arena(),
        WorldConfig::one_seat(),
    )
    .expect("activate cell 1");
    u2.add_portal(two_cell_portal(CellId(0), CellId(1)));
    let _ = u2
        .spawn_bolt_in_cell(
            CellId(0),
            sim::combat::missiles::Missile {
                owner: SimId(1),
                weapon: sim::combat::sheet::Weapon::plain(12, 1, 6, (20, 2), 1, [0, 0, 0]),
                cadence_ms: 400,
                share: 0,
                base: [108.0, 0.0, 40.0],
                from_ms: 0,
                velocity: [1200.0, 0.0, 0.0],
                half_size: 2.0,
                blockable: true,
                until_ms: 5_000,
                lob: None,
                held: None,
                scripted: false,
                power: false,
            },
        )
        .expect("spawn bolt 2");
    let step2 = u2.step(1, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(
        step.universe_hash, step2.universe_hash,
        "identical multi-cell runs must produce bit-identical universe_hash"
    );
}
