//! Milestone 4 PR 4.0b verification tests:
//! - `B6` collision-free `LocalOwnerKey` vs `FIRST_ITEM = 0x7c00_0000` & per-cell Area IDs (`M11`, `M16`)
//! - `H7` cell-qualified `TargetRef`, `Action::InCell`, and exhaustive `Action::route`
//! - `M3` Seam 6 `EventCtx` `EVENT_CTX_HAS_CELL_ACTORS` flag & `DeferredModEvent` round-trip
//! - `H8` `[streaming] multi_cell` `mod.toml` opt-in gate & built-in combat mode allowlist

use mod_abi::NO_ID;
use mod_abi::wasm::{EVENT_CTX_HAS_CELL_ACTORS, EventCtx};
use record::{ModManifest, is_multi_cell_allowed};
use script_ncs::vm::ObjectId;
use sim::Seat;
use sim::action::{Action, ActionRoute, TargetRef, Verb};
use sim::script::{AREA, MODULE, local_owner};
use sim::{CellId, DeferredModEvent, LocalOwnerKey, SimId, id_space};

#[test]
fn m4_0b_local_owner_key_and_area_id_namespace_disjointness() {
    // Legacy CellId(0) preserves exact AREA sentinel; CellId(1+) maps into 0x7b00_0000..=0x7bff_ffff.
    assert_eq!(id_space::area_object_id(CellId(0)), AREA.0);
    assert_eq!(id_space::cell_of_area_object_id(AREA.0), Some(CellId(0)));
    let area_1 = id_space::area_object_id(CellId(1));
    let area_42 = id_space::area_object_id(CellId(42));
    assert!((id_space::AREA_ID_BASE..=id_space::AREA_ID_MAX).contains(&area_1));
    assert!((id_space::AREA_ID_BASE..=id_space::AREA_ID_MAX).contains(&area_42));
    assert_eq!(id_space::cell_of_area_object_id(area_1), Some(CellId(1)));
    assert_eq!(id_space::cell_of_area_object_id(area_42), Some(CellId(42)));
    assert_eq!(id_space::cell_of_area_object_id(id_space::FIRST_ITEM), None);

    // LocalOwnerKey eliminates collision between MODULE/AREA locals and FIRST_ITEM (0x7c00_0000).
    let mod_key = local_owner("tar_m02aa", MODULE);
    let area_key = local_owner("tar_m02aa", AREA);
    let cell_area_key = local_owner("tar_m02aa", ObjectId(area_42));
    let item_key = local_owner("tar_m02aa", ObjectId(id_space::FIRST_ITEM));
    assert_eq!(mod_key, LocalOwnerKey::Module("tar_m02aa".into()));
    assert_eq!(area_key, LocalOwnerKey::Area("tar_m02aa".into()));
    assert_eq!(cell_area_key, LocalOwnerKey::CellArea(CellId(42)));
    assert_eq!(item_key, LocalOwnerKey::Entity(id_space::FIRST_ITEM));
    assert_ne!(mod_key, item_key);
    assert_ne!(area_key, item_key);
    assert_ne!(cell_area_key, area_key);
}

#[test]
fn m4_0b_action_target_ref_and_exhaustive_routing() {
    let cell_a = CellId(1);
    let cell_b = CellId(2);
    let lookup = |id: SimId| match id.0 {
        10 => Some(cell_a),
        20 => Some(cell_b),
        _ => None,
    };

    // All 11 object-index actions carry a cell-qualified TargetRef when wrapped in `Action::InCell`.
    let object_actions = [
        Action::Open(5),
        Action::Close(5),
        Action::Take {
            container: 5,
            item: 1,
            count: None,
        },
        Action::TakeAll(5),
        Action::Put {
            container: 5,
            item: 1,
            count: Some(2),
        },
        Action::Unlock {
            object: 5,
            spike: None,
        },
        Action::Use {
            object: 5,
            verb: Verb::Open,
        },
        Action::Disarm(5),
        Action::Recover(5),
        Action::Mine {
            object: 5,
            kit: None,
        },
        Action::Bash(5),
    ];
    for act in object_actions {
        assert_eq!(
            act.target_ref(cell_a),
            Some(TargetRef::Object {
                cell: cell_a,
                index: 5
            })
        );
        assert_eq!(act.route(cell_a, &lookup), ActionRoute::SeatCell);
        let cross = act.in_cell(cell_b);
        assert_eq!(
            cross.target_ref(cell_a),
            Some(TargetRef::Object {
                cell: cell_b,
                index: 5
            })
        );
        assert_eq!(
            cross.route(cell_a, &lookup),
            ActionRoute::TargetCell(cell_b)
        );
    }

    // Avatar target numbers (`AVATARS + seat`) resolve to `TargetRef::Avatar`.
    let avatar_use = Action::Use {
        object: sim::target::AVATARS + 3,
        verb: Verb::Use,
    }
    .in_cell(cell_b);
    assert_eq!(
        avatar_use.target_ref(cell_a),
        Some(TargetRef::Avatar {
            cell: cell_b,
            seat: Seat(3)
        })
    );

    // Cross-cell entity actions (`Lead`, `Play`, `Revive`) route to target entity's cell.
    assert_eq!(
        Action::Lead(SimId(20)).route(cell_a, &lookup),
        ActionRoute::TargetCell(cell_b)
    );
    assert_eq!(
        Action::Play(SimId(20)).route(cell_a, &lookup),
        ActionRoute::TargetCell(cell_b)
    );
    assert_eq!(
        Action::Revive(SimId(10)).route(cell_a, &lookup),
        ActionRoute::SeatCell
    );

    // Universe actions route to `ActionRoute::Universe`.
    assert_eq!(Action::Break.route(cell_a, &lookup), ActionRoute::Universe);
    assert_eq!(Action::Resume.route(cell_a, &lookup), ActionRoute::Universe);
    assert_eq!(
        Action::Solo(true).route(cell_a, &lookup),
        ActionRoute::Universe
    );
}

#[test]
fn m4_0b_seam6_event_ctx_flag_and_deferred_event_roundtrip() {
    // Legacy EventCtx (flags == 0) reports None even when reserved == [0, 0].
    let legacy = EventCtx::default();
    assert_eq!(legacy.flags & EVENT_CTX_HAS_CELL_ACTORS, 0);
    assert_eq!(legacy.cell(), None);
    assert_eq!(legacy.actors(), None);

    // Seam 6 EventCtx with explicit cell=0 and actor0=0 is unambiguous vs legacy!
    let seam6 = EventCtx::default().with_cell_actors(0, [0, NO_ID]);
    assert_ne!(seam6.flags & EVENT_CTX_HAS_CELL_ACTORS, 0);
    assert_eq!(seam6.cell(), Some(0));
    assert_eq!(seam6.actors(), Some([Some(0), None]));

    let seam6_both = EventCtx::default().with_cell_actors(7, [12, 99]);
    assert_eq!(seam6_both.cell(), Some(7));
    assert_eq!(seam6_both.actors(), Some([Some(12), Some(99)]));

    // DeferredModEvent wire round-trip preserves tick, cell, and actors.
    let ev = DeferredModEvent {
        emitter_mod_index: 3,
        emitter_priority: -5,
        sequence: 9,
        tick: 12_345,
        cell: CellId(4),
        actors: [Some(SimId(100)), Some(SimId(200))],
        topic: "combat.clash".into(),
        payload: vec![1, 2, 3, 4],
    };
    let blob = sim::kv::encode_deferred_events_arc(std::slice::from_ref(&ev));
    let decoded = sim::kv::decode_deferred_events_blob(&blob).expect("decode seam6 event");
    assert_eq!(decoded, vec![ev]);
}

#[test]
fn m4_0b_streaming_manifest_opt_in_gate() {
    let base = r#"
[mod]
id = "example.mod"
name = "Example"
version = "0.1.0"
game = "k1"
engine_api = "0.4"
"#;
    let m_default = ModManifest::from_toml(base).expect("default manifest");
    assert!(!m_default.streaming.multi_cell);
    assert!(!is_multi_cell_allowed(
        &m_default.id,
        Some(&m_default.streaming)
    ));

    let opt_in = format!("{base}\n[streaming]\nmulti_cell = true\n");
    let m_opt_in = ModManifest::from_toml(&opt_in).expect("opt-in manifest");
    assert!(m_opt_in.streaming.multi_cell);
    assert!(is_multi_cell_allowed(
        &m_opt_in.id,
        Some(&m_opt_in.streaming)
    ));

    // Built-in JA Action and Classic RTwP modes are allowlisted natively.
    assert!(is_multi_cell_allowed("combat_action", None));
    assert!(is_multi_cell_allowed("combat_rtwp", None));
    assert!(!is_multi_cell_allowed("unknown.third_party", None));

    // Unknown key in `[streaming]` is rejected cleanly.
    let bad = format!("{base}\n[streaming]\nmulti_cell = true\nunknown_flag = 1\n");
    assert!(ModManifest::from_toml(&bad).is_err());
}
