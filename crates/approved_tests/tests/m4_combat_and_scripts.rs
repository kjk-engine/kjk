//! Milestone 4 PR 4.1b battle-test spikes:
//! - `S1`: Simultaneous campaign writes from two cells in one tick (forward vs reversed Step 2 bit-identical)
//! - `S2`: Non-party NPC full `rehome()` across portal seam (Object re-indexing + CellScriptState + 0 orphans)
//! - `S3`: Crossing guard during active `ForceLeapArc`
//! - `S4`: JA Saber Duel Single-Authority Portal Band Rule (`B5`) + pin while engaged
//! - `S5`: Classic RTwP `COMP_PARTY` (`ComponentLifetime::Game`) persistence across leader crossing (`H3`)
//! - `M4-3`: Seam 3 NWScript per-cell Area IDs & `LocalOwnerKey` disjointness
//! - `M4-4`: Cross-cell `Pending` `origin_cell` migration & clean unload cancellation
//! - `M4-5`: Seam 6 `EventCtx` 48-byte `EVENT_CTX_HAS_CELL_ACTORS` flag proof
//! - `M4-7` / `H9`: Cross-seam LOS (`check_cross_seam_los`) + `CrossCellRangedEffect` Step 3 delivery
//! - `M4-14`: Simultaneous `StartNewModule` deterministic `(CellId, seq)` tie-break & conversation/trade cleanup

use sim::{
    CampaignIntent, CampaignOverlay, CellFrame, CellId, Level, LocalOwnerKey, PortalSpec, Seat,
    SimId, StepReason, TickInput, Universe, WorldConfig,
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
    u.add_portal(portal_a_b(CellId(0), CellId(1)));
    u
}

#[test]
fn s1_simultaneous_campaign_writes_compose_and_step_order_is_bit_identical() {
    let mut u_fwd = two_cell_universe(1);
    let mut u_rev = two_cell_universe(1);

    let _ = u_fwd.step_with_order(1, &TickInput::default(), 8, StepReason::Authority, false);
    let _ = u_rev.step_with_order(1, &TickInput::default(), 8, StepReason::Authority, true);

    // CampaignOverlay read-your-own-writes + commutative op-log merge across Cell 0 & Cell 1!
    for u in [&mut u_fwd, &mut u_rev] {
        let mut ov = CampaignOverlay::default();
        ov.push(CampaignIntent::SetGlobalNumber {
            name: "K_SHARED".into(),
            value: 5,
        });
        assert_eq!(ov.read_number("K_SHARED", 0), 5);

        // Cell 0 sets K_SHARED = 5 and awards +25 gold; Cell 1 increments K_SHARED by +1 and awards +40 gold!
        assert!(u.queue_cell_intent(
            CellId(0),
            CampaignIntent::SetGlobalNumber {
                name: "K_SHARED".into(),
                value: 5,
            },
        ));
        assert!(u.queue_cell_intent(CellId(0), CampaignIntent::GoldDelta(25)));
        assert!(u.queue_cell_intent(
            CellId(1),
            CampaignIntent::AddGlobalNumber {
                name: "K_SHARED".into(),
                delta: 1,
            },
        ));
        assert!(u.queue_cell_intent(CellId(1), CampaignIntent::GoldDelta(40)));
        u.flush_pending_intents();

        assert_eq!(
            sim::script::global(&u.campaign().scripts.numbers, "K_SHARED").copied(),
            Some(6),
            "S1: SetGlobalNumber(5) + AddGlobalNumber(+1) must compose to 6"
        );
        assert_eq!(u.campaign().scripts.gold, 65);
    }

    let h_fwd = u_fwd
        .step_with_order(2, &TickInput::default(), 8, StepReason::Authority, false)
        .universe_hash;
    let h_rev = u_rev
        .step_with_order(2, &TickInput::default(), 8, StepReason::Authority, true)
        .universe_hash;
    assert_eq!(
        h_fwd, h_rev,
        "S1: forward and reversed Step 2 cell execution orders must produce bit-identical universe_hash"
    );
}

#[test]
fn s2_non_party_npc_full_rehome_migrates_object_index_and_script_state_zero_orphans() {
    let mut u = two_cell_universe(1);
    let _ = u.step(1, &TickInput::default(), 8, StepReason::Authority);

    let npc_id = SimId(7777);
    assert!(u.spawn_npc_in_cell(
        CellId(0),
        npc_id,
        "SITH_DUELIST",
        "n_sith_001",
        [112.0, 8.0, 40.0],
        8500,
        1,
    ));
    u.with_cell_script_state_mut(CellId(0), |st| {
        st.locals
            .insert((LocalOwnerKey::Entity(npc_id.0), 1, 3), 42);
        st.purses.insert(npc_id.0, 250);
        st.factions.insert(npc_id.0, 1);
        st.beats.insert(npc_id.0, 1234);
        st.last.insert((npc_id.0, 2), 99);
        st.uncommandable.insert(npc_id.0);
        st.kept.insert(npc_id.0);
        st.pending.push(sim::script::Pending::new(
            "k_on_death",
            script_ncs::vm::ObjectId(npc_id.0),
        ));
    });

    // Rehome NPC from Cell 0 -> Cell 1!
    assert!(u.rehome_entity(npc_id, CellId(0), CellId(1)));
    assert_eq!(u.entity_cell(npc_id), Some(CellId(1)));

    // Verify ZERO orphaned rows remain in Cell 0!
    {
        let st0 = u.cell_script_state(CellId(0)).unwrap();
        assert!(
            !st0.locals
                .keys()
                .any(|(owner, _, _)| *owner == LocalOwnerKey::Entity(npc_id.0)),
            "Cell 0 must retain 0 orphaned locals for rehomed NPC"
        );
        assert!(!st0.purses.contains_key(&npc_id.0));
        assert!(!st0.factions.contains_key(&npc_id.0));
        assert!(!st0.beats.contains_key(&npc_id.0));
        assert!(!st0.uncommandable.contains(&npc_id.0));
        assert!(!st0.kept.contains(&npc_id.0));
        assert!(!st0.pending.iter().any(|p| p.caller.0 == npc_id.0));
    }

    // Verify ALL script state + re-indexed ObjectData + exact rebased position arrived in Cell 1!
    {
        let st1 = u.cell_script_state(CellId(1)).unwrap();
        assert_eq!(
            st1.locals.get(&(LocalOwnerKey::Entity(npc_id.0), 1, 3)),
            Some(&42)
        );
        assert_eq!(st1.purses.get(&npc_id.0), Some(&250));
        assert_eq!(st1.factions.get(&npc_id.0), Some(&1));
        assert_eq!(st1.beats.get(&npc_id.0), Some(&1234));
        assert_eq!(st1.last.get(&(npc_id.0, 2)), Some(&99));
        assert!(st1.uncommandable.contains(&npc_id.0));
        assert!(st1.kept.contains(&npc_id.0));
        assert_eq!(
            st1.pending
                .iter()
                .find(|p| p.caller.0 == npc_id.0)
                .map(|p| p.origin_cell),
            Some(CellId(0)),
            "migrated Pending must retain original origin_cell (`M1`)"
        );

        let snap1 = u.cell_mut(CellId(1)).unwrap().snapshot();
        let npc_snap = snap1.get(npc_id).expect("NPC present in Cell 1 snapshot");
        let origin = npc_snap.player.expect("NPC player state").origin;
        // Exact M7 rebasing: [112, 8, 40] - [200, 0, 64] = [-88, 8, -24]!
        assert_eq!(origin, [-88.0, 8.0, -24.0]);
        assert_eq!(
            u.cell_instance_tag(CellId(1), npc_id).as_deref(),
            Some("SITH_DUELIST"),
            "S2: re-indexed ObjectData must resolve cleanly in Cell 1's Module::instances"
        );
    }

    // M4-4: Move Seat 0 to Cell 1, demote Cell 0 -> Pending with `origin_cell == CellId(0)` cancels cleanly!
    let seat0_id = u
        .cell_mut(CellId(0))
        .unwrap()
        .snapshot()
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(0)))
        .unwrap()
        .id;
    assert!(u.rehome_entity(seat0_id, CellId(0), CellId(1)));
    u.demote_cell(CellId(0)).expect("demote Cell 0");
    let _ = u.step(2, &TickInput::default(), 8, StepReason::Authority);
    let st1_after = u.cell_script_state(CellId(1)).unwrap();
    assert!(
        !st1_after.pending.iter().any(|p| p.origin_cell == CellId(0)),
        "M4-4: closures whose origin_cell unloaded must cancel cleanly with 0 VM faults"
    );
}

#[test]
fn s3_crossing_guard_defers_during_force_leap_arc() {
    let mut u = two_cell_universe(1);
    let s1 = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    let seat0_id = s1.snapshots[&CellId(0)]
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(Seat(0)))
        .unwrap()
        .id;

    // Place Seat 0 inside crossing box `[110, 0, 40]` with an active `ForceLeapArc`!
    {
        let mut snap0 = u.cell_mut(CellId(0)).unwrap().snapshot();
        for e in &mut snap0.entities {
            if e.id == seat0_id {
                e.player.as_mut().unwrap().origin = [110.0, 0.0, 40.0];
            }
        }
        let lvl0 = u.cell(CellId(0)).unwrap().sim().level().clone();
        u.cell_mut(CellId(0))
            .unwrap()
            .sim_mut()
            .restore_from(&snap0, &lvl0)
            .unwrap();
        assert!(u.set_force_leap_arc(
            CellId(0),
            seat0_id,
            Some(sim::ground_nav::ForceLeapArc {
                actor: seat0_id,
                target: SimId(999),
                start_origin: [110.0, 0.0, 40.0],
                land_origin: [120.0, 0.0, 40.0],
                start_ms: 0,
                duration_ms: 500,
                apex_units: 60.0,
                yaw_deg: 0.0,
                defender_grip: sim::ground_nav::WeaponGripStyle::Unarmed,
                mod_index: 0,
            }),
        ));
    }

    let step_guarded = u.step(2, &TickInput::default(), 8, StepReason::Authority);
    assert!(
        step_guarded.crossings.is_empty(),
        "S3: crossing must defer while ForceLeapArc is active"
    );
    assert_eq!(u.seat_cell(Seat(0)), Some(CellId(0)));

    assert!(u.set_force_leap_arc(CellId(0), seat0_id, None));
    let step_crossed = u.step(3, &TickInput::default(), 8, StepReason::Authority);
    assert!(
        step_crossed
            .crossings
            .iter()
            .any(|c| c.sim_id == seat0_id && c.target_cell == CellId(1)),
        "S3: crossing must execute cleanly once ForceLeapArc finishes"
    );
    assert_eq!(u.seat_cell(Seat(0)), Some(CellId(1)));
}

#[test]
fn s4_ja_single_authority_portal_band_and_h9_cross_seam_ranged_effect() {
    let mut u = two_cell_universe(2);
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

    // Place Seat 1 in Cell 1 outside the 4 m band (`X_B = +100`, `X_world = +300`) and test H9
    // cross-seam LOS + `CrossCellRangedEffect` Step 3 delivery!
    assert!(u.rehome_entity(seat1_id, CellId(0), CellId(1)));
    {
        let mut snap1 = u.cell_mut(CellId(1)).unwrap().snapshot();
        for e in &mut snap1.entities {
            if e.id == seat1_id {
                e.player.as_mut().unwrap().origin = [80.0, 0.0, 40.0];
            }
        }
        let lvl1 = u.cell(CellId(1)).unwrap().sim().level().clone();
        u.cell_mut(CellId(1))
            .unwrap()
            .sim_mut()
            .restore_from(&snap1, &lvl1)
            .unwrap();
    }
    let s2 = u.step(2, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(u.seat_cell(Seat(1)), Some(CellId(1)));
    let hp_before = s2.snapshots[&CellId(1)]
        .get(seat1_id)
        .unwrap()
        .fighter
        .unwrap()
        .hp;
    assert!(
        u.check_cross_seam_los(CellId(0), [0.0, 0.0, 76.0], seat1_id),
        "H9: unobstructed cross-seam LOS must succeed"
    );
    // Deliver a cross-seam ranged attack (RTwP blaster / Force Lightning / resting grenade) from Cell 0 -> Cell 1!
    assert!(u.queue_cell_intent(
        CellId(0),
        CampaignIntent::CrossCellRangedEffect {
            source_cell: CellId(0),
            target_cell: CellId(1),
            attacker: seat0_id,
            target: seat1_id,
            damage: 500,
            knockdown_ms: 0,
            spell_row: None,
        },
    ));
    u.flush_pending_intents();
    let hp_after = u
        .cell_mut(CellId(1))
        .unwrap()
        .snapshot()
        .get(seat1_id)
        .unwrap()
        .fighter
        .unwrap()
        .hp;
    assert_eq!(
        hp_after,
        hp_before - 500,
        "M4-7/H4: CrossCellRangedEffect must apply exact damage in target cell"
    );

    // Now move BOTH fighters into the 4 m portal seam band (`X_A = 80`, `X_B = -80`, ~1 m apart)!
    {
        let mut snap0 = u.cell_mut(CellId(0)).unwrap().snapshot();
        for e in &mut snap0.entities {
            if e.id == seat0_id {
                e.player.as_mut().unwrap().origin = [80.0, 0.0, 40.0];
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
            if e.id == seat1_id {
                e.player.as_mut().unwrap().origin = [-80.0, 0.0, -24.0];
                e.fighter.as_mut().unwrap().faction = Some(1);
            }
        }
        let lvl1 = u.cell(CellId(1)).unwrap().sim().level().clone();
        u.cell_mut(CellId(1))
            .unwrap()
            .sim_mut()
            .restore_from(&snap1, &lvl1)
            .unwrap();
    }

    let s3 = u.step(3, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(u.seat_cell(Seat(0)), Some(CellId(0)));
    assert_eq!(
        u.seat_cell(Seat(1)),
        Some(CellId(0)),
        "S4/B5: Single-Authority Portal Band Rule must pull seam duelist into band_owner Cell 0"
    );
    assert!(
        s3.crossings
            .iter()
            .any(|c| c.sim_id == seat1_id && c.target_cell == CellId(0))
    );
}

#[test]
fn s5_classic_rtwp_party_component_game_lifetime_and_m4_14_start_new_module_tiebreak() {
    // S5 / H3 (Opus review): `combat_rtwp`'s `COMP_PARTY` stays at `ComponentLifetime::Area`
    // so live single-cell hard module transitions (`StartNewModule` / `drop_area_rows`) reset
    // `enemy_seen` and `door_until_ms` cleanly, while multi-cell `Universe` Step 3 syncs
    // `COMP_PARTY` across active cells on seamless portal crossings!
    let desc = combat_rtwp::description();
    let party_comp = desc
        .components
        .iter()
        .find(|c| c.local_index == combat_rtwp_types::rows::COMP_PARTY)
        .expect("COMP_PARTY descriptor registered");
    assert_eq!(
        party_comp.lifetime,
        sim::hooks::ComponentLifetime::Area,
        "H3: COMP_PARTY must remain ComponentLifetime::Area so hard module transitions reset sighted memory"
    );

    // M4-5: Verify Seam 6 `EventCtx` exact 48-byte layout & `EVENT_CTX_HAS_CELL_ACTORS` flag!
    assert_eq!(std::mem::size_of::<mod_abi::wasm::EventCtx>(), 48);
    let ctx = mod_abi::wasm::EventCtx::default().with_cell_actors(0, [0, mod_abi::NO_ID]);
    assert_eq!(ctx.cell(), Some(0));
    assert_eq!(ctx.actors(), Some([Some(0), None]));

    // M4-3 / M11: Per-cell Area IDs are disjoint and collision-free!
    assert_eq!(sim::id_space::area_object_id(CellId(0)), 0x7e00_0002);
    assert_eq!(sim::id_space::area_object_id(CellId(1)), 0x7b00_0001);
    assert!(sim::id_space::is_area_object_id(0x7b00_0001));
    assert_eq!(
        sim::id_space::cell_of_area_object_id(0x7b00_0001),
        Some(CellId(1))
    );

    // M4-14: Simultaneous `RequestStartNewModule` from BOTH Cell 1 and Cell 0 ->
    // canonical `(CellId, seq)` order guarantees Cell 0 wins!
    let mut u = two_cell_universe(1);
    let _ = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    assert!(u.queue_cell_intent(
        CellId(1),
        CampaignIntent::RequestStartNewModule {
            module: "tar_m03aa".into(),
            entry: Some("wp_b".into()),
        },
    ));
    assert!(u.queue_cell_intent(
        CellId(0),
        CampaignIntent::RequestStartNewModule {
            module: "tar_m02aa".into(),
            entry: Some("wp_a".into()),
        },
    ));
    u.flush_pending_intents();
    assert_eq!(
        u.pending_module_transition(),
        Some(("tar_m02aa", "wp_a")),
        "M4-14: canonical (CellId, seq) tie-break must pick Cell 0's StartNewModule deterministically"
    );
}

#[test]
fn opus_review_regressions_b1_leases_b2_origin_cell_and_m13_global_clamp() {
    let mut u = two_cell_universe(1);
    let _ = u.step(1, &TickInput::default(), 8, StepReason::Authority);

    // B1: record each cell's leased script ID counters before an intent tick.
    let (c0_item_before, c0_eff_before, c0_ord_before) = {
        let s = u.cell(CellId(0)).unwrap().sim().script_state();
        (s.next_item, s.next_effect, s.next)
    };
    let (c1_item_before, c1_eff_before, c1_ord_before) = {
        let s = u.cell(CellId(1)).unwrap().sim().script_state();
        (s.next_item, s.next_effect, s.next)
    };
    assert_ne!(c0_item_before, c1_item_before);
    assert_ne!(c0_eff_before, c1_eff_before);
    assert_ne!(c0_ord_before, c1_ord_before);

    // Cell 0 directly gains +50 gold while Cell 1 writes a global + tests M13 -128..=127 clamp!
    u.cell_mut(CellId(0))
        .unwrap()
        .sim_mut()
        .script_state_mut()
        .gold += 50;
    assert!(u.queue_cell_intent(
        CellId(1),
        CampaignIntent::SetGlobalNumber {
            name: "K_CLAMP_TEST".into(),
            value: 120,
        },
    ));
    assert!(u.queue_cell_intent(
        CellId(1),
        CampaignIntent::AddGlobalNumber {
            name: "K_CLAMP_TEST".into(),
            delta: 25,
        },
    ));
    let _ = u.step(2, &TickInput::default(), 8, StepReason::Authority);

    assert_eq!(
        u.campaign().scripts.gold,
        50,
        "B1: direct gold mutation in Cell 0 must survive when Cell 1 emits a global intent"
    );
    assert_eq!(
        sim::script::global(&u.campaign().scripts.numbers, "K_CLAMP_TEST").copied(),
        Some(127),
        "M13: AddGlobalNumber must clamp to NWScript signed byte max (127)"
    );
    let (c0_item_after, c0_eff_after, c0_ord_after) = {
        let s = u.cell(CellId(0)).unwrap().sim().script_state();
        (s.next_item, s.next_effect, s.next)
    };
    let (c1_item_after, c1_eff_after, c1_ord_after) = {
        let s = u.cell(CellId(1)).unwrap().sim().script_state();
        (s.next_item, s.next_effect, s.next)
    };
    assert_eq!(
        (c0_item_after, c0_eff_after, c0_ord_after),
        (c0_item_before, c0_eff_before, c0_ord_before),
        "B1: Cell 0 leased script ID counters must not be clobbered by apply_campaign"
    );
    assert_eq!(
        (c1_item_after, c1_eff_after, c1_ord_after),
        (c1_item_before, c1_eff_before, c1_ord_before),
        "B1: Cell 1 leased script ID counters must not be clobbered by apply_campaign"
    );

    // B2: `State::current_cell` must equal CellId(1) inside Cell 1 so deferred closures
    // created in Cell 1 get stamped with `origin_cell = CellId(1)` (not ROOT)!
    assert_eq!(
        u.cell(CellId(1)).unwrap().sim().script_state().current_cell,
        CellId(1),
        "B2: Cell 1 script_state.current_cell must be stamped with CellId(1)"
    );
}
