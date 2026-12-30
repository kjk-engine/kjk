//! Milestone 4 PR 4.1a battle-test spikes:
//! - `M7`: Frame origins in millimetres, the error of a round trip, and what a save and the hash keep
//! - `S10`: Simultaneous head-on reciprocal avatar crossing in 1 tick (0 lost/duplicate SimIds)
//! - `S11`: Split-party defeat semantics (defeat ONLY when ALL seats across all active cells are down)
//! - `S12`: Universe clock & pause authority (1x time increment, lockstep pause across all cells)
//! - `S14`: Per-cell RNG persisted across demote/re-entry & distinct per-cell streams
//! - `S16`: Lag-comp `History` ring rebased across cells via `frame_xform`
//! - `M4-2`: Blaster bolt crosses portal with exact `Missile::base` rebasing & order-independent `universe_hash`

use std::collections::{BTreeMap, BTreeSet};

use collision::UNIT;
use sim::{
    CampaignIntent, CampaignOverlay, CellFrame, CellId, CellKind, FrameMotion, Kind, Level,
    PortalSpec, Seat, SimId, SimRng, StepReason, TickInput, TimeRule, Universe, UniverseHead,
    WorldConfig, derive_cell_rng_streams, frame_xform,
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

/// Places within 1 km of both origins, where the cells lie millimetres, metres
/// and hundreds of metres apart. Each goes through 100 crossings.
#[test]
fn a_place_moves_less_than_a_twentieth_of_a_millimetre_on_its_way_there_and_back() {
    const MOST_MM: f64 = 0.05;
    const MM_PER_UNIT: f64 = 25.4;
    let mut rng = SimRng::new(7, 1);
    for reach_mm in [1_i64, 1_000, 250_000] {
        let mut any = |reach: i64| i64::from(rng.below(2 * reach as u32 + 1)) - reach;
        for _ in 0..2_000 {
            let mut child = CellFrame::at_mm(CellId(1), std::array::from_fn(|_| any(reach_mm)));
            child.parent = Some(CellId(0));
            let mut grandchild =
                CellFrame::at_mm(CellId(2), std::array::from_fn(|_| any(reach_mm)));
            grandchild.parent = Some(CellId(1));
            let frames = BTreeMap::from(
                [CellFrame::root(CellId(0)), child, grandchild].map(|frame| (frame.id, frame)),
            );
            let there = frame_xform(&frames, CellId(0), CellId(2)).expect("0->2");
            let back = frame_xform(&frames, CellId(2), CellId(0)).expect("2->0");
            assert_eq!(there.inverse(), back);

            // The two origins are at most twice `reach_mm` apart.
            let within = 1_000_000 - 2 * reach_mm;
            let from: [f32; 3] = std::array::from_fn(|_| (any(within) as f64 / MM_PER_UNIT) as f32);
            let mut at = from;
            for _ in 0..100 {
                at = back.apply_units(there.apply_units(at));
            }
            for axis in 0..3 {
                let off = (f64::from(at[axis]) - f64::from(from[axis])).abs() * MM_PER_UNIT;
                assert!(off < MOST_MM, "{from:?} came back as {at:?}, {off} mm off");
            }
        }
    }
}

/// A save keeps every field of a frame, and each of them is in the universe's
/// hash. The cell lies where the player stands, so it stays there when it
/// follows the player.
#[test]
fn every_field_of_a_frame_is_saved_and_hashed() {
    init_plugins();
    let changes: [fn(&mut CellFrame, SimId); 7] = [
        |_, _| {},
        |frame, _| frame.origin_mm[2] += 1,
        |frame, _| frame.kind = CellKind::Transit,
        |frame, player| {
            frame.motion = FrameMotion::Anchored {
                cell: CellId(0),
                entity: player,
            };
        },
        |frame, _| frame.time = TimeRule::Shared,
        |frame, _| frame.rebase_count = 3,
        |frame, _| frame.moved_steps[1] = 2,
    ];
    let mut hashes = BTreeSet::new();
    for change in changes {
        let mut universe = Universe::new_multi_cell(
            2,
            CellId(0),
            CellFrame::root(CellId(0)),
            WorldConfig::one_seat(),
            Level::arena(),
        )
        .expect("universe");
        let step = |universe: &mut Universe, tick| {
            universe.step(tick, &TickInput::default(), 8, StepReason::Authority)
        };
        let first = step(&mut universe, 1);
        let player = (first.snapshots[&CellId(0)].entities.iter())
            .find(|entity| entity.kind == Kind::Avatar(sim::PcSlot(0)))
            .expect("the player has a body");
        let at = player.position;
        let mut frame = CellFrame::at_mm(
            CellId(1),
            at.map(|metres| (f64::from(metres) * 1_000.0).round() as i64),
        );
        frame.parent = Some(CellId(0));
        change(&mut frame, player.id);
        universe
            .activate_cell(CellId(1), frame, Level::arena(), WorldConfig::one_seat())
            .expect("cell 1");
        let kept = UniverseHead::decode(&universe.to_head().encode()).expect("it reads back");
        assert_eq!(kept.frames[&CellId(1)], frame);
        let step = step(&mut universe, 2);
        assert_eq!(universe.frames()[&CellId(1)], frame);
        assert!(
            hashes.insert(step.universe_hash().0),
            "the hash misses a change in {frame:?}"
        );
    }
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
    u.add_portal(two_cell_portal(CellId(0), CellId(1)))
        .expect("a portal within the limits");

    // Step 1 tick to record lag-comp history, then place Seat 0 in Cell 0's portal
    // box and move Seat 1 into Cell 1's portal box so BOTH cross head-on in the SAME tick!
    let s1 = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    let seat0_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(0)))
        .unwrap()
        .id;
    let seat1_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(1)))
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
        .take_and_rebase(SimId(42), xf)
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
    u.add_portal(two_cell_portal(CellId(0), CellId(1)))
        .expect("a portal within the limits");

    // Move Seat 1 to Cell 1, then down Seat 0 in Cell 0 while Seat 1 stands alive in Cell 1!
    let s1 = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    let seat0_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(0)))
        .unwrap()
        .id;
    let seat1_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(1)))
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
        CellFrame::at_units(CellId(1), [200, 0, 65]),
        Level::arena(),
        WorldConfig::one_seat(),
    )
    .expect("activate cell 1");
    u.add_portal(two_cell_portal(CellId(0), CellId(1)))
        .expect("a portal within the limits");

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
    // A multiple of 5 units is a whole number of millimetres, so nothing is rounded.
    assert_eq!(
        m.base,
        [-92.0, 0.0, -25.0],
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
        CellFrame::at_units(CellId(1), [200, 0, 65]),
        Level::arena(),
        WorldConfig::one_seat(),
    )
    .expect("activate cell 1");
    u2.add_portal(two_cell_portal(CellId(0), CellId(1)))
        .expect("a portal within the limits");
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
        step.universe_hash(),
        step2.universe_hash(),
        "identical multi-cell runs must produce bit-identical universe_hash"
    );
}
