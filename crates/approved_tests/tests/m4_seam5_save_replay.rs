//! Milestone 4 PR 4.1c (Seam 5) battle-test spikes:
//! - `M4-2`: `UniverseHead` omitted in `SingleCell`, persisted (`UniverseMode` + `max_active_cells`) in `MultiCell`
//! - `M4-12`: 50x portal seam oscillation (0.0 f32 drift), mid-band save/reload, full `.kjkr` replay & isolated single-cell replay (`M10`)
//! - `M4-13`: Standalone `CellParts` checkpoint & restore (0-tick instant bit-identity + 50-tick absence replay parity)
//! - `S8`: 45+ stashed cells incremental per-cell LZ4 + BLAKE3 fold (O(1) per-cell demote/re-promote + `S14` persisted RNG)
//! - `S13` / `M9`: Incompatible mod save downgrade (united party -> clean downgrade + notice; split party -> refusal naming mod; gather override -> clean gather & downgrade)

use sim::{
    CellFrame, CellId, CellParts, Level, PortalSpec, RecordedCellLifecycle, Seat, StashedCellEntry,
    StepReason, TickInput, Universe, UniverseHead, UniverseLoadError, UniverseLoadPolicy,
    UniverseMode, UniverseRecording, WorldConfig,
};

fn init_plugins() {
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
}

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
    init_plugins();
    let mut cfg = WorldConfig::one_seat();
    cfg.seats = seats;
    let mut u = Universe::new_multi_cell(
        3,
        CellId(0),
        CellFrame::root(CellId(0)),
        cfg,
        Level::arena(),
    )
    .expect("universe");
    u.activate_cell(
        CellId(1),
        // Multiples of 5 units are whole millimetres, so crossings are exact.
        CellFrame::at_units(CellId(1), [200, 0, 65]),
        Level::arena(),
        cfg,
    )
    .expect("activate cell 1");
    u.add_portal(portal_a_b(CellId(0), CellId(1)))
        .expect("a portal within the limits");
    u
}

#[test]
fn m4_2_single_cell_omits_universe_head_and_multi_cell_persists_mode() {
    init_plugins();
    let mut single =
        Universe::new_single_cell(WorldConfig::one_seat(), Level::arena()).expect("single");
    assert!(
        single.encode_multi_cell_head().is_none(),
        "M4-2: SingleCell must omit UniverseHead completely"
    );

    let mut multi = two_cell_universe(1);
    let bytes = multi
        .encode_multi_cell_head()
        .expect("MultiCell must encode UniverseHead");
    let head = UniverseHead::decode(&bytes).expect("decode UniverseHead");
    assert_eq!(
        head.mode,
        UniverseMode::MultiCell {
            max_active_cells: 3
        }
    );
    assert_eq!(head.active_cells.len(), 2);
}

#[test]
fn m4_12_oscillation_zero_drift_save_reload_full_and_isolated_replay() {
    let mut u = two_cell_universe(1);
    let s1 = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    let seat0_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(0)))
        .unwrap()
        .id;

    // 50x portal seam oscillation -> assert EXACT 0.0 f32 position drift!
    let start_pos = u
        .cell_mut(CellId(0))
        .unwrap()
        .snapshot()
        .get(seat0_id)
        .unwrap()
        .player
        .unwrap()
        .origin;
    for _ in 0..50 {
        assert!(u.rehome_entity(seat0_id, CellId(0), CellId(1)));
        assert!(u.rehome_entity(seat0_id, CellId(1), CellId(0)));
    }
    let end_pos = u
        .cell_mut(CellId(0))
        .unwrap()
        .snapshot()
        .get(seat0_id)
        .unwrap()
        .player
        .unwrap()
        .origin;
    assert_eq!(
        end_pos, start_pos,
        "M4-12: 50x portal oscillation must have 0.0 ULP f32 drift"
    );

    // Start recording, run 20 ticks, save UniverseHead mid-run, reload, and verify BOTH
    // full universe replay AND isolated single-cell replay (`M10`) match bit-for-bit!
    let mut rec = UniverseRecording::start(&mut u);
    let mut live_hashes = Vec::new();
    for tick in 2..=21 {
        let input = TickInput::default();
        let step = u.step(tick, &input, 8, StepReason::Authority);
        rec.push_tick(tick, 8, input, Vec::new(), &step);
        live_hashes.push(step.universe_hash);
    }

    // Encode/decode `.kjkr` multi-cell recording and replay!
    let rec_bytes = rec.encode();
    let rec_decoded = UniverseRecording::decode(&rec_bytes).expect("decode UniverseRecording");
    let _replayed_u = rec_decoded
        .replay(|_| Level::arena())
        .expect("M4-12: full multi-cell .kjkr replay must match bit-for-bit");

    // M10: Isolated single-cell replay of Cell 0 (without activating/stepping Cell 1)!
    let isolated_verified = rec_decoded
        .replay_single_cell_isolated(CellId(0), Level::arena())
        .expect("M10: isolated single-cell replay must succeed");
    assert_eq!(
        isolated_verified, 20,
        "M10: all 20 crossing-free ticks must verify bit-identically in isolated single-cell replay"
    );

    // Save/reload mid-run UniverseHead and continue stepping 10 more ticks -> bit-identical!
    let head_bytes = u.encode_multi_cell_head().expect("head bytes");
    let head = UniverseHead::decode(&head_bytes).expect("decode head");
    let mut reloaded =
        Universe::from_head(&head, |_| Level::arena(), UniverseLoadPolicy::default())
            .expect("reload UniverseHead")
            .universe;
    for tick in 22..=31 {
        let h_live = u
            .step(tick, &TickInput::default(), 8, StepReason::Authority)
            .universe_hash;
        let h_reload = reloaded
            .step(tick, &TickInput::default(), 8, StepReason::Authority)
            .universe_hash;
        assert_eq!(
            h_live, h_reload,
            "M4-12: reloaded UniverseHead diverged from live run at tick {tick}"
        );
    }
}

#[test]
fn m4_13_standalone_cell_parts_checkpoint_instant_and_50_tick_absence() {
    // Variant A: Instant drop & restore of Cell 1 matches uninterrupted reference bit-for-bit!
    let mut u_ref = two_cell_universe(1);
    let mut u_chk = two_cell_universe(1);
    for tick in 1..=5 {
        let _ = u_ref.step(tick, &TickInput::default(), 8, StepReason::Authority);
        let _ = u_chk.step(tick, &TickInput::default(), 8, StepReason::Authority);
    }
    let parts = u_chk.checkpoint_cell(CellId(1)).expect("checkpoint Cell 1");
    let parts_bytes = parts.encode();
    let decoded_parts = CellParts::decode(&parts_bytes).expect("decode CellParts");
    assert_eq!(decoded_parts.digest, parts.digest);

    u_chk.demote_cell(CellId(1)).expect("demote Cell 1");
    u_chk
        .restore_cell_checkpoint(&decoded_parts, Level::arena())
        .expect("restore Cell 1 checkpoint");
    for tick in 6..=25 {
        let h_ref = u_ref
            .step(tick, &TickInput::default(), 8, StepReason::Authority)
            .universe_hash;
        let h_chk = u_chk
            .step(tick, &TickInput::default(), 8, StepReason::Authority)
            .universe_hash;
        assert_eq!(
            h_ref, h_chk,
            "M4-13 instant CellParts checkpoint/restore must match uninterrupted run at tick {tick}"
        );
    }

    // Variant B: Demote Cell 1, step Cell 0 for 50 ticks, re-activate Cell 1 -> `.kjkr` replay parity!
    let mut u_abs = two_cell_universe(1);
    let mut rec = UniverseRecording::start(&mut u_abs);
    let frame1 = u_abs.frames()[&CellId(1)];
    for tick in 1..=55 {
        let mut lc = Vec::new();
        if tick == 2 {
            u_abs.demote_cell(CellId(1)).expect("demote Cell 1");
            let d = u_abs.incremental_stash().universe_digest();
            lc.push(RecordedCellLifecycle::DemoteCell {
                cell: CellId(1),
                digest: d,
            });
        } else if tick == 52 {
            u_abs
                .activate_cell(CellId(1), frame1, Level::arena(), WorldConfig::one_seat())
                .expect("re-activate Cell 1 after 50 ticks");
            lc.push(RecordedCellLifecycle::ActivateCell {
                cell: CellId(1),
                frame: frame1,
                digest: [0; 32],
            });
        }
        let step = u_abs.step(tick, &TickInput::default(), 8, StepReason::Authority);
        rec.push_tick(tick, 8, TickInput::default(), lc, &step);
    }
    let bytes = rec.encode();
    let decoded = UniverseRecording::decode(&bytes).expect("decode absence recording");
    decoded
        .replay(|_| Level::arena())
        .expect("M4-13: 50-tick absence lifecycle recording must replay bit-identically");
}

#[test]
fn s8_incremental_stash_45_cells_and_50_demote_repromote_cycles() {
    let mut u = two_cell_universe(1);
    let _ = u.step(1, &TickInput::default(), 8, StepReason::Authority);

    // Seed 45 stashed cells directly into IncrementalStash (`S8`)!
    let base_snap = u.cell_mut(CellId(1)).unwrap().snapshot();
    let (_, base_cs) = u.cell_mut(CellId(1)).unwrap().split_script_state();
    let sources = u.cell(CellId(1)).unwrap().sources();
    for i in 10..55u32 {
        let cid = CellId(i);
        let entry = StashedCellEntry::compress(
            cid,
            CellFrame::at_units(cid, [i as i32 * 100, 0, 0]),
            format!("mod_{i:02}"),
            &base_snap,
            &base_cs,
            sources,
        );
        u.incremental_stash_mut().insert(entry);
    }
    assert_eq!(u.incremental_stash().len(), 45);
    let frame1 = u.frames()[&CellId(1)];

    // Demote & re-promote Cell 1 50 times in a row while 45 other cells sit stashed!
    for tick in 2u64..52 {
        let streams_before = u.cell_streams(CellId(1)).unwrap();
        u.demote_cell(CellId(1)).expect("demote cell 1");
        assert_eq!(u.incremental_stash().len(), 46);
        let d1 = u.incremental_stash().universe_digest();
        let d2 = u.incremental_stash().universe_digest();
        assert_eq!(d1, d2, "S8: incremental stash digest must be deterministic");
        u.activate_cell(CellId(1), frame1, Level::arena(), WorldConfig::one_seat())
            .expect("re-promote cell 1");
        assert_eq!(
            u.cell_streams(CellId(1)).unwrap(),
            streams_before,
            "S14: persisted RNG streams must survive every incremental stash cycle"
        );
        let _ = u.step(tick, &TickInput::default(), 8, StepReason::Authority);
    }
}

#[test]
fn s13_save_downgrade_and_split_party_refusal() {
    // Case (a): Party united in primary cell + incompatible mod -> clean downgrade to SingleCell + notice!
    let mut u_united = two_cell_universe(2);
    let _ = u_united.step(1, &TickInput::default(), 8, StepReason::Authority);
    let head_united =
        UniverseHead::decode(&u_united.encode_multi_cell_head().expect("united head")).unwrap();
    let bad_policy = UniverseLoadPolicy {
        compatible_mods_ok: false,
        incompatible_mods: vec!["legacy_combat_overhaul".into()],
        allow_gather_downgrade: false,
    };
    let out_a = Universe::from_head(&head_united, |_| Level::arena(), bad_policy.clone())
        .expect("S13(a): united party must downgrade cleanly");
    assert_eq!(out_a.universe.mode(), UniverseMode::SingleCell);
    assert_eq!(out_a.universe.active_cell_ids(), vec![CellId(0)]);
    assert!(out_a.universe.incremental_stash().contains_key(&CellId(1)));
    assert!(
        out_a
            .downgraded_notice
            .as_deref()
            .is_some_and(|n| n.contains("legacy_combat_overhaul")),
        "S13(a): diagnostic notice must name the incompatible mod"
    );

    // Case (b): Party SPLIT across Cell 0 & Cell 1 + incompatible mod -> explicit refusal naming mod!
    let mut u_split = two_cell_universe(2);
    let s1 = u_split.step(1, &TickInput::default(), 8, StepReason::Authority);
    let seat1_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(1)))
        .unwrap()
        .id;
    assert!(u_split.rehome_entity(seat1_id, CellId(0), CellId(1)));
    let head_split =
        UniverseHead::decode(&u_split.encode_multi_cell_head().expect("split head")).unwrap();
    let err = match Universe::from_head(&head_split, |_| Level::arena(), bad_policy) {
        Ok(_) => panic!("S13(b): split party with incompatible mod must refuse load"),
        Err(e) => e,
    };
    assert_eq!(
        err,
        UniverseLoadError::SplitPartyIncompatibleMods {
            incompatible_mods: vec!["legacy_combat_overhaul".into()],
            occupied_cells: vec![CellId(0), CellId(1)],
        }
    );

    // Case (c): User-confirmed gather-and-downgrade recovery path gathers Seat 1 to primary cell & downgrades!
    let gather_policy = UniverseLoadPolicy {
        compatible_mods_ok: false,
        incompatible_mods: vec!["legacy_combat_overhaul".into()],
        allow_gather_downgrade: true,
    };
    let out_c = Universe::from_head(&head_split, |_| Level::arena(), gather_policy)
        .expect("S13(c): gather-and-downgrade recovery path must succeed");
    assert_eq!(out_c.universe.mode(), UniverseMode::SingleCell);
    assert_eq!(out_c.universe.active_cell_ids(), vec![CellId(0)]);
    assert_eq!(out_c.universe.seat_cell(Seat(0)), Some(CellId(0)));
    assert_eq!(out_c.universe.seat_cell(Seat(1)), Some(CellId(0)));
    assert!(out_c.universe.incremental_stash().contains_key(&CellId(1)));
}
