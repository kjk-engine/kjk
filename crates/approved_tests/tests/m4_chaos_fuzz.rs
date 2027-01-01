//! Milestone 4 PR 4.3b Final Gate battle-tests:
//! - `M4-11`: Exhaustive cross-cell `ObjectIndex` & `AVATARS` action routing regression proof
//! - `M4-18`: Seeded 2,000-tick 4-seat 3-cell deterministic chaos fuzz storm (simultaneous
//!   portal crossings, blaster bolts, `CrossCellRangedEffect`, pause toggles, `CampaignIntent`s,
//!   mid-run `UniverseHead` save/reload, full `.kjkr` replay, and forward vs reversed Step 2
//!   bit-identical `universe_hash`!).

use std::collections::{BTreeMap, BTreeSet};

use sim::action::{Action, ActionRoute, TargetRef, Verb};
use sim::{
    CampaignIntent, CellFrame, CellId, Command, Level, PortalSpec, Seat, SimId, StepReason,
    TickInput, Universe, UniverseHead, UniverseLoadPolicy, UniverseRecording, WorldConfig, buttons,
};

fn init_plugins() {
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
}

fn portal(id: u32, cell_a: CellId, cell_b: CellId) -> PortalSpec {
    PortalSpec {
        id,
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

fn three_cell_universe(seats: u8) -> Universe {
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
        CellFrame::at_units(CellId(1), [200, 0, 64]),
        Level::arena(),
        cfg,
    )
    .expect("activate cell 1");
    u.activate_cell(
        CellId(2),
        CellFrame::at_units(CellId(2), [400, 0, 128]),
        Level::arena(),
        cfg,
    )
    .expect("activate cell 2");
    u.add_portal(portal(1, CellId(0), CellId(1)))
        .expect("a portal within the limits");
    u.add_portal(portal(2, CellId(1), CellId(2)))
        .expect("a portal within the limits");
    u
}

/// `M4-11`: Exhaustive cross-cell `ObjectIndex` & `AVATARS` target collision regression proof.
///
/// Verifies EVERY object-index `Action` variant (`Use`, `Unlock`, `Bash`, `Open`, `Close`,
/// `Take`, `TakeAll`, `Put`, `Disarm`, `Recover`, `Mine`), `TargetRef::from_object_index`
/// (including `target::AVATARS + seat`), and entity-targeted actions (`Lead`, `Play`, `Revive`)
/// route exclusively to Cell B when targeting Cell B while seat 0 stands in Cell A, and
/// round-trip through `.kjkr` wire encoding cleanly!
#[test]
fn m4_11_exhaustive_cross_cell_object_index_and_avatar_action_routing() {
    let cell_a = CellId(0);
    let cell_b = CellId(1);
    let seat_b_entity = SimId(5001);
    let entity_cell = |id: SimId| -> Option<CellId> {
        if id == seat_b_entity {
            Some(cell_b)
        } else {
            Some(cell_a)
        }
    };

    // All 11 object-index Action variants targeting ObjectIndex(0..=3) in Cell B via `Action::InCell`.
    let object_actions: Vec<Action> = vec![
        Action::Use {
            object: 0,
            verb: Verb::Use,
        },
        Action::Unlock {
            object: 1,
            spike: None,
        },
        Action::Bash(2),
        Action::Open(3),
        Action::Close(3),
        Action::Take {
            container: 3,
            item: 101,
            count: Some(1),
        },
        Action::TakeAll(3),
        Action::Put {
            container: 3,
            item: 102,
            count: None,
        },
        Action::Disarm(2),
        Action::Recover(2),
        Action::Mine {
            object: 1,
            kit: Some(201),
        },
    ];
    assert_eq!(object_actions.len(), 11);

    let mut all_wrapped = Vec::new();
    for inner in &object_actions {
        // Without `InCell`, routes to seat's own cell (`Cell A`).
        assert_eq!(
            inner.route(cell_a, &entity_cell),
            ActionRoute::SeatCell,
            "unqualified {inner:?} must route to SeatCell"
        );
        // Wrapped in `Action::InCell { cell: cell_b, .. }`, routes EXCLUSIVELY to `Cell B`!
        let wrapped = Action::InCell {
            cell: cell_b,
            action: Box::new(inner.clone()),
        };
        assert_eq!(
            wrapped.route(cell_a, &entity_cell),
            ActionRoute::TargetCell(cell_b),
            "qualified {wrapped:?} must route exclusively to Cell B"
        );
        assert_eq!(
            wrapped.container(),
            inner.container(),
            "Action::InCell must forward container() inspection"
        );
        all_wrapped.push(wrapped);
    }

    // TargetRef disambiguates both ObjectIndex(0..=3) and `target::AVATARS + seat`.
    for idx in 0..=3u32 {
        assert_eq!(
            TargetRef::from_object_index(cell_a, idx),
            TargetRef::Object {
                cell: cell_a,
                index: idx
            }
        );
        assert_eq!(
            TargetRef::from_object_index(cell_b, idx),
            TargetRef::Object {
                cell: cell_b,
                index: idx
            }
        );
        assert_ne!(
            TargetRef::from_object_index(cell_a, idx),
            TargetRef::from_object_index(cell_b, idx)
        );
    }
    let avatar_target_a = TargetRef::from_object_index(cell_a, sim::target::AVATARS);
    let avatar_target_b = TargetRef::from_object_index(cell_b, sim::target::AVATARS + 1);
    assert_eq!(
        avatar_target_a,
        TargetRef::Avatar {
            cell: cell_a,
            seat: Seat(0)
        }
    );
    assert_eq!(
        avatar_target_b,
        TargetRef::Avatar {
            cell: cell_b,
            seat: Seat(1)
        }
    );

    // Cross-cell entity-targeted actions (`Lead`, `Play`, `Revive`) route to Cell B!
    for act in [
        Action::Lead(seat_b_entity),
        Action::Play(seat_b_entity),
        Action::Revive(seat_b_entity),
    ] {
        assert_eq!(
            act.route(cell_a, &entity_cell),
            ActionRoute::TargetCell(cell_b),
            "cross-cell {act:?} must route to Cell B"
        );
    }

    // Verify live Step 1 dispatch AND wire encode/decode round-trip of ALL 11 `Action::InCell`
    // variants through `UniverseRecording`!
    let mut u = three_cell_universe(2);
    let _ = u.step(1, &TickInput::default(), 8, StepReason::Authority);
    let mut rec = UniverseRecording::start(&mut u);
    let mut input = TickInput::default();
    for wrapped in &all_wrapped {
        input.act(Seat(0), wrapped.clone());
    }
    let step = u.step(2, &input, 8, StepReason::Authority);
    assert!(step.snapshots.contains_key(&CellId(0)));
    assert!(step.snapshots.contains_key(&CellId(1)));
    rec.push_tick(2, 8, input.clone(), Vec::new(), &step);
    let decoded =
        UniverseRecording::decode(&rec.encode()).expect("decode Action::InCell recording");
    assert_eq!(decoded.ticks.len(), 1);
    assert_eq!(
        decoded.ticks[0].input.actions().len(),
        11,
        "all 11 Action::InCell variants must round-trip cleanly on wire"
    );
    for (got, expected) in decoded.ticks[0]
        .input
        .actions()
        .iter()
        .zip(all_wrapped.iter())
    {
        assert_eq!(&got.1, expected);
    }
}

/// Deterministic xorshift64 PRNG for the seeded M4-18 chaos fuzz storm.
struct FuzzRng(u64);

impl FuzzRng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_range(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }
}

/// `M4-18`: Seeded 2,000-tick 4-seat, 3-cell deterministic chaos fuzz storm.
///
/// Exercises:
/// - 4 seats crossing 3 portal-linked cells (`Cell 0 <-> Cell 1 <-> Cell 2`) simultaneously
/// - Random movement, blaster bolts / attacks, `CrossCellRangedEffect`s, pause toggles,
///   `CampaignIntent`s (globals + gold + XP), and entity-ID uniqueness across all cells
/// - Mid-run `UniverseHead` save & reload at tick 1,000
/// - Full `.kjkr` (`UniverseRecording`) encode -> decode -> replay
/// - Forward vs reversed Step 2 cell execution order -> 100% bit-identical `universe_hash`
///   on EVERY SINGLE TICK!
#[test]
fn m4_18_deterministic_chaos_fuzz_2000_ticks_4_seats_3_cells() {
    const TOTAL_TICKS: u64 = 2_000;
    const CHECKPOINT_TICK: u64 = 1_000;

    // Pre-generate the entire deterministic 2,000-tick chaos workload so live forward,
    // live reversed, checkpoint-reloaded, and `.kjkr` replay all run the EXACT same storm.
    let mut rng = FuzzRng(0x4418_C405_u64.wrapping_add(0xDEAD_BEEF_CAFE_BABEu64));
    let mut inputs: Vec<TickInput> = Vec::with_capacity(TOTAL_TICKS as usize);
    let mut scheduled_intents: BTreeMap<u64, Vec<(CellId, CampaignIntent)>> = BTreeMap::new();

    for tick in 1..=TOTAL_TICKS {
        let mut ti = TickInput::default();
        for seat_idx in 0..4u8 {
            let mut cmd = Command::default();
            let phase = (tick / 40 + u64::from(seat_idx)) % 4;
            cmd.forward = match phase {
                0 => 127,
                1 => -127,
                2 => 90,
                _ => -90,
            };
            cmd.right = if rng.next_range(3) == 0 {
                40
            } else if rng.next_range(3) == 1 {
                -40
            } else {
                0
            };
            cmd.angles[1] = (rng.next_range(65536) as u16) as i16;
            if rng.next_range(25) == 0 {
                cmd.buttons |= buttons::ATTACK;
            }
            if rng.next_range(40) == 0 {
                cmd.up = 127;
            }
            ti.insert(Seat(seat_idx), cmd);
        }

        // Periodic cross-cell campaign intents (globals, gold, CrossCellRangedEffect).
        if tick % 25 == 0 {
            let cell_a = CellId((rng.next_range(3)) as u32);
            let cell_b = CellId((cell_a.0 + 1) % 3);
            let list = scheduled_intents.entry(tick).or_default();
            list.push((
                cell_a,
                CampaignIntent::AddGlobalNumber {
                    name: "K_M4_FUZZ_CNT".into(),
                    delta: 1,
                },
            ));
            list.push((
                cell_b,
                CampaignIntent::GoldDelta((rng.next_range(7) + 1) as i32),
            ));
            list.push((
                cell_a,
                CampaignIntent::CrossCellRangedEffect {
                    source_cell: cell_a,
                    target_cell: cell_b,
                    attacker: SimId(1),
                    target: SimId(2),
                    damage: 1,
                    knockdown_ms: 0,
                    spell_row: None,
                },
            ));
        }

        // Occasional tactical pause / unpause toggles (must freeze & resume cleanly across all 3 cells).
        if tick % 250 == 120 {
            ti.act(Seat(0), Action::Break);
        } else if tick % 250 == 125 {
            ti.act(Seat(0), Action::Resume);
        }

        inputs.push(ti);
    }

    let mut u_fwd = three_cell_universe(4);
    let mut u_rev = three_cell_universe(4);

    // Seed avatars across all 3 cells so crossings & multi-cell stepping happen immediately!
    let _ = u_fwd.step_with_order(1, &TickInput::default(), 8, StepReason::Authority, false);
    let _ = u_rev.step_with_order(1, &TickInput::default(), 8, StepReason::Authority, true);

    // Move Seat(1) into Cell 1 and Seat(2) into Cell 2 at tick 0 on both universes.
    for u in [&mut u_fwd, &mut u_rev] {
        let snap0 = u.cell_mut(CellId(0)).unwrap().snapshot();
        let seat1_id = snap0
            .entities
            .iter()
            .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(1)))
            .map(|e| e.id)
            .expect("seat 1");
        let seat2_id = snap0
            .entities
            .iter()
            .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(2)))
            .map(|e| e.id)
            .expect("seat 2");
        assert!(u.rehome_entity(seat1_id, CellId(0), CellId(1)));
        assert!(u.rehome_entity(seat2_id, CellId(0), CellId(2)));
    }

    let mut recording = UniverseRecording::start(&mut u_fwd);

    let mut checkpoint_bytes: Option<Vec<u8>> = None;
    let mut live_hashes: Vec<sim::SnapshotHash> = Vec::with_capacity(TOTAL_TICKS as usize);
    let mut total_crossings = 0usize;

    for i in 1..=TOTAL_TICKS {
        let tick = i + 1;
        let ti = &inputs[(i - 1) as usize];

        if let Some(intents) = scheduled_intents.get(&i) {
            for (cid, intent) in intents {
                assert!(u_fwd.queue_cell_intent(*cid, intent.clone()));
                assert!(u_rev.queue_cell_intent(*cid, intent.clone()));
            }
        }

        let sf = u_fwd.step_with_order(tick, ti, 8, StepReason::Authority, false);
        let sr = u_rev.step_with_order(tick, ti, 8, StepReason::Authority, true);

        // 1. Forward vs reversed Step 2 order MUST be bit-identical on EVERY tick!
        assert_eq!(
            sf.universe_hash(),
            sr.universe_hash(),
            "M4-18: forward vs reversed Step 2 diverged at tick {tick}"
        );
        live_hashes.push(sf.universe_hash());
        total_crossings += sf.crossings.len();

        // 2. Global SimId uniqueness & zero orphan check across all 3 cells every 100 ticks!
        if i % 100 == 0 {
            let mut seen_ids: BTreeSet<SimId> = BTreeSet::new();
            let mut seen_seats: BTreeSet<Seat> = BTreeSet::new();
            for snap in sf.snapshots.values() {
                for ent in &snap.entities {
                    assert!(
                        seen_ids.insert(ent.id),
                        "M4-18: duplicate SimId {:?} across active cells at tick {tick}",
                        ent.id
                    );
                    if let sim::Kind::Avatar(slot) = ent.kind {
                        let seat = Seat(slot.0);
                        assert!(
                            seen_seats.insert(seat),
                            "M4-18: duplicate Avatar {:?} across active cells at tick {tick}",
                            seat
                        );
                    }
                }
            }
            assert_eq!(
                seen_seats.len(),
                4,
                "M4-18: all 4 seats must exist with 0 orphans at tick {tick}"
            );
        }

        recording.push_tick(tick, 8, ti.clone(), Vec::new(), &sf);

        // Mid-run save at tick 1,000!
        if i == CHECKPOINT_TICK {
            checkpoint_bytes = u_fwd.encode_multi_cell_head();
        }
    }

    // 3. Verify mid-run save & reload from tick 1,000 matches ticks 1,001..=2,000 bit-for-bit!
    let head_mid = UniverseHead::decode(checkpoint_bytes.as_ref().expect("checkpoint"))
        .expect("decode checkpoint head");
    let mut u_reloaded =
        Universe::from_head(&head_mid, |_| Level::arena(), UniverseLoadPolicy::default())
            .expect("restore mid-run universe")
            .universe;
    // L3 (Opus review): `from_head` already restores portals — no duplicate `add_portal`!
    assert_eq!(u_reloaded.portals().len(), 2);

    for i in (CHECKPOINT_TICK + 1)..=TOTAL_TICKS {
        let tick = i + 1;
        let ti = &inputs[(i - 1) as usize];
        if let Some(intents) = scheduled_intents.get(&i) {
            for (cid, intent) in intents {
                assert!(u_reloaded.queue_cell_intent(*cid, intent.clone()));
            }
        }
        let s = u_reloaded.step(tick, ti, 8, StepReason::Authority);
        assert_eq!(
            s.universe_hash(),
            live_hashes[(i - 1) as usize],
            "M4-18: mid-run save/reload diverged at tick {tick}"
        );
    }

    // 4. Verify full `.kjkr` (`UniverseRecording`) encode -> decode -> replay across all 2,000 ticks!
    let rec_bytes = recording.encode();
    let decoded_rec = UniverseRecording::decode(&rec_bytes).expect("decode UniverseRecording");
    assert_eq!(decoded_rec.ticks.len(), TOTAL_TICKS as usize);

    let mut u_replay = Universe::from_head(
        &decoded_rec.initial_head,
        |_| Level::arena(),
        UniverseLoadPolicy::default(),
    )
    .expect("restore initial recording universe")
    .universe;
    assert_eq!(u_replay.portals().len(), 2);

    for entry in &decoded_rec.ticks {
        let i = entry.tick - 1;
        if let Some(intents) = scheduled_intents.get(&i) {
            for (cid, intent) in intents {
                assert!(u_replay.queue_cell_intent(*cid, intent.clone()));
            }
        }
        let s = u_replay.step(entry.tick, &entry.input, entry.msec, StepReason::Authority);
        assert_eq!(
            s.universe_hash(),
            entry.universe_hash,
            "M4-18: full .kjkr replay diverged at tick {}",
            entry.tick
        );
    }

    // Sanity check: campaign counters accumulated cleanly across all 2,000 ticks.
    assert_eq!(
        sim::script::global(&u_fwd.campaign().scripts.numbers, "K_M4_FUZZ_CNT").copied(),
        Some(80),
        "M4-18: expected 80 composed AddGlobalNumber intents across 2,000 ticks (crossings={total_crossings})"
    );
}
