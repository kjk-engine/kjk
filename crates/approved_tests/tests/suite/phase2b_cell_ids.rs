//! Phase 2B.1 approved tests: module cell IDs across module transitions,
//! stash round-trips, save/load, and pre-2B save migration (`docs/SIM.md`).

use sim::determinism::GROUND;
use sim::{CellId, Level, Save, SimWorld, TickRate, WorldConfig};

fn named_module_level(name: &str) -> Level {
    let base = approved_tests::proving_ground();
    let mut module = (**base.module().expect("ground has a module")).clone();
    module.name = name.to_string();
    base.with_module(module)
}

#[test]
fn phase2b_cell_ids_assign_reuse_save_and_migrate() {
    approved_tests::init_stage_plugins();
    let level_a = named_module_level(GROUND);
    let level_b = named_module_level("cell_test_b");
    let level_c = named_module_level("cell_test_c");

    // New game in module A gets cell 0, next_cell = 1.
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_a.clone()).expect("world in A");
    let snap_a = world.snapshot();
    assert_eq!(snap_a.place.as_ref().map(|p| p.cell), Some(CellId(0)));
    assert_eq!(snap_a.next_cell, 1);
    assert_eq!(world.cell_of(GROUND), Some(CellId(0)));
    assert_eq!(world.module_of(CellId(0)), Some(GROUND));

    // Leave A and enter B: B gets cell 1, A stays stashed with cell 0.
    let snap_b = world.install(level_b.clone(), None).expect("install B");
    assert_eq!(snap_b.place.as_ref().map(|p| p.cell), Some(CellId(1)));
    assert_eq!(snap_b.next_cell, 2);
    assert_eq!(snap_b.cell_of(GROUND), Some(CellId(0)));
    assert_eq!(snap_b.cell_of("cell_test_b"), Some(CellId(1)));
    assert_eq!(snap_b.module_of(CellId(0)), Some(GROUND));
    assert_eq!(snap_b.module_of(CellId(1)), Some("cell_test_b"));
    let stashed_a_count = snap_b
        .stash
        .iter()
        .find(|s| s.place.module == GROUND)
        .expect("A is stashed")
        .entities
        .len();

    // Return to A: A reuses cell 0 and keeps its stashed objects; next_cell stays 2.
    let snap_a2 = world.install(level_a.clone(), None).expect("return to A");
    assert_eq!(snap_a2.place.as_ref().map(|p| p.cell), Some(CellId(0)));
    assert_eq!(snap_a2.next_cell, 2);
    assert_eq!(world.cell_of(GROUND), Some(CellId(0)));
    assert_eq!(world.cell_of("cell_test_b"), Some(CellId(1)));
    let active_objects = snap_a2
        .entities
        .iter()
        .filter(|e| matches!(e.kind, sim::Kind::Object(..)))
        .count();
    assert_eq!(active_objects, stashed_a_count);

    // Enter a third unvisited module C: gets cell 2, next_cell = 3.
    let snap_c = world.install(level_c.clone(), None).expect("install C");
    assert_eq!(snap_c.place.as_ref().map(|p| p.cell), Some(CellId(2)));
    assert_eq!(snap_c.next_cell, 3);
    assert_eq!(world.cell_of("cell_test_c"), Some(CellId(2)));
    assert_eq!(world.module_of(CellId(2)), Some("cell_test_c"));

    // Save and load preserves every cell ID and next_cell.
    let save = Save {
        hz: TickRate::default().hz(),
        level: level_c.id(),
        snapshot: snap_c.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: level_c.power_labels(),
        feat_labels: level_c.feat_labels(),
        mods: Vec::new(),
    };
    let decoded = Save::decode(&save.encode()).expect("decode save");
    assert_eq!(decoded.snapshot.next_cell, 3);
    assert_eq!(decoded.snapshot.cell_of(GROUND), Some(CellId(0)));
    assert_eq!(decoded.snapshot.cell_of("cell_test_b"), Some(CellId(1)));
    assert_eq!(decoded.snapshot.cell_of("cell_test_c"), Some(CellId(2)));
    // Loading into level_c (whose Level::place() has placeholder CellId(0)) succeeds
    // because Place::same_level ignores cell.
    let loaded_world = decoded
        .world(&level_c, 1, None)
        .expect("save loads despite different placeholder cell");
    assert_eq!(loaded_world.cell_of("cell_test_c"), Some(CellId(2)));
    assert_eq!(loaded_world.cell_of(GROUND), Some(CellId(0)));

    // Old pre-2B save fixtures receive deterministic cell IDs on load.
    let dir = approved_tests::workspace().join(sim::fixtures::DIR);
    let mut fixtures_checked = 0;
    for entry in std::fs::read_dir(&dir).expect("fixtures dir") {
        let path = entry.expect("entry").path();
        if path.extension().is_none_or(|ext| ext != "kjkv") {
            continue;
        }
        let name = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .to_string();
        let Some(versions) = sim::fixtures::versions_of(&name) else {
            continue;
        };
        if sim::fixtures::refused(versions) {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read fixture");
        let old = Save::decode(&bytes).expect("old fixture decodes");
        let stash_len = old.snapshot.stash.len() as u32;
        for (idx, stashed) in old.snapshot.stash.iter().enumerate() {
            assert_eq!(stashed.place.cell, CellId(idx as u32), "{name} stash {idx}");
        }
        if let Some(place) = &old.snapshot.place {
            assert_eq!(place.cell, CellId(stash_len), "{name} active cell");
            assert_eq!(old.snapshot.next_cell, stash_len + 1, "{name} next_cell");
        }
        fixtures_checked += 1;
    }
    assert!(fixtures_checked > 0, "checked at least one old fixture");
}
