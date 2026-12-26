//! Phase 2B.3 synced and authority-only mod components: manifest parsing,
//! sparse table storage, stash/companion movement, rewind replacement,
//! corrupt-section desync attribution, save pruning with warnings,
//! `authority_only` isolation, and native-vs-WASM component parity.

use std::sync::Arc;

use sim::components::{CorruptSection, verify_sections_blob};
use sim::hooks::{
    CompRowRef, ComponentDescriptor, ComponentRowMut, ComponentSize, ComponentSync, ComponentTick,
    HookKey, Hooks, ModHooks, MoveActor, MoveMod, SaberMove, StatDelta, read_u32_le, write_u32_le,
};
use sim::{Save, SimWorld, Snapshot, StepReason, TickInput, WorldConfig};

fn component_descriptor(
    mod_id: &str,
    component_id: &str,
    size: ComponentSize,
    sync: ComponentSync,
    mod_index: u32,
    local_index: u16,
) -> ComponentDescriptor {
    ComponentDescriptor {
        mod_id: mod_id.into(),
        component_id: component_id.into(),
        size,
        sync,
        mod_index,
        local_index,
    }
}

struct StaticComponentMods {
    descriptors: Vec<ComponentDescriptor>,
}

impl ModHooks for StaticComponentMods {
    fn hooks(&self) -> Hooks {
        Hooks {
            components: self.descriptors.clone(),
            ..Default::default()
        }
    }

    fn digest(&self) -> [u8; 32] {
        [0x2b; 32]
    }

    fn components(&self) -> &[ComponentDescriptor] {
        &self.descriptors
    }
}

#[test]
fn component_manifest_parsing_and_validation() {
    approved_tests::init_stage_plugins();
    let ok_toml = r#"
[mod]
id = "sith-bleed"
name = "Sith Bleed"
version = "0.1.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
components = true

[components.bleed]
size = 8
sync = "all_peers"

[components.ai_notes]
max = 128
sync = "authority_only"
"#;
    let manifest = record::ModManifest::from_toml(ok_toml).expect("valid component manifest");
    assert_eq!(manifest.components.len(), 2);
    assert_eq!(manifest.components[0].id, "bleed");
    assert_eq!(
        manifest.components[0].size,
        record::ModComponentSize::Fixed(8)
    );
    assert_eq!(
        manifest.components[0].sync,
        record::ModComponentSync::AllPeers
    );
    assert_eq!(manifest.components[1].id, "ai_notes");
    assert_eq!(
        manifest.components[1].size,
        record::ModComponentSize::Variable(128)
    );
    assert_eq!(
        manifest.components[1].sync,
        record::ModComponentSync::AuthorityOnly
    );

    // Missing capability is refused.
    let no_cap = ok_toml.replace("components = true", "components = false");
    assert!(
        record::ModManifest::from_toml(&no_cap).is_err(),
        "components without capabilities.components = true must be refused"
    );

    // Fixed size over 64 bytes is refused.
    let too_big_fixed = ok_toml.replace("size = 8", "size = 65");
    assert!(
        record::ModManifest::from_toml(&too_big_fixed).is_err(),
        "fixed component size > 64 must be refused"
    );

    // Variable max over 512 bytes is refused.
    let too_big_var = ok_toml.replace("max = 128", "max = 513");
    assert!(
        record::ModManifest::from_toml(&too_big_var).is_err(),
        "variable component max > 512 must be refused"
    );

    // Both size and max set on one component is refused.
    let both = ok_toml.replace("size = 8", "size = 8\nmax = 16");
    assert!(
        record::ModManifest::from_toml(&both).is_err(),
        "component with both size and max must be refused"
    );
}

#[test]
fn rewind_replaces_component_tables_without_merging() {
    approved_tests::init_stage_plugins();
    let arena = approved_tests::arena();
    let desc = component_descriptor(
        "sith-bleed",
        "bleed",
        ComponentSize::Fixed(8),
        ComponentSync::AllPeers,
        0,
        0,
    );
    let mods = Arc::new(StaticComponentMods {
        descriptors: vec![desc],
    });
    let level = arena.with_mods(Some(mods));
    let mut world = SimWorld::new(
        WorldConfig {
            seats: 2,
            wanderers: 2,
            ..WorldConfig::one_seat()
        },
        level.clone(),
    )
    .expect("arena world");

    let snap0 = world.snapshot();
    let e0 = snap0.entities[0].id;
    let e1 = snap0.entities[1].id;

    world
        .mod_components_mut()
        .set(0, e0, [1, 2, 3, 4, 5, 6, 7, 8].to_vec());
    let snap1 = world.snapshot();

    // Add a second row and overwrite the first row, then rewind to snap1.
    world
        .mod_components_mut()
        .set(0, e0, [9, 9, 9, 9, 9, 9, 9, 9].to_vec());
    world
        .mod_components_mut()
        .set(0, e1, [8, 7, 6, 5, 4, 3, 2, 1].to_vec());
    world.restore_from(&snap1, &level).expect("rewind to snap1");

    assert_eq!(
        world.mod_components().get(0, e0),
        Some(&[1, 2, 3, 4, 5, 6, 7, 8][..])
    );
    assert_eq!(world.mod_components().get(0, e1), None);
    assert_eq!(world.snapshot().hash(), snap1.hash());
}

#[test]
fn corrupt_component_section_names_mod_component_cell_and_tick() {
    approved_tests::init_stage_plugins();
    let ground = approved_tests::proving_ground();
    let desc = component_descriptor(
        "sith-bleed",
        "bleed",
        ComponentSize::Fixed(8),
        ComponentSync::AllPeers,
        0,
        0,
    );
    let mods = Arc::new(StaticComponentMods {
        descriptors: vec![desc],
    });
    let level = ground.with_mods(Some(mods));
    let mut world = SimWorld::new(
        WorldConfig {
            seats: 1,
            wanderers: 1,
            ..WorldConfig::one_seat()
        },
        level.clone(),
    )
    .expect("proving ground world");

    let first_id = world.snapshot().entities[0].id;
    world
        .mod_components_mut()
        .set(0, first_id, [10, 20, 30, 40, 50, 60, 70, 80].to_vec());
    let base_snap = world.snapshot();
    let next_snap = sim::step(
        &mut world,
        1,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );

    let mut frame = Vec::new();
    let base_stepped = net::codec::Stepped::new(&base_snap);
    let next_stepped = net::codec::Stepped::new(&next_snap);
    net::codec::encode_frame(0, &next_stepped, Some(&base_stepped), &mut frame);

    // Corrupt one byte of the client's confirmed baseline mod_components section.
    let mut corrupt_base = (*base_stepped.parts()).clone();
    let mut bytes = corrupt_base.mod_components.to_vec();
    *bytes.last_mut().expect("non-empty component bytes") ^= 0x01;
    corrupt_base.mod_components = Arc::from(bytes);

    let err = net::codec::decode_frame(&frame, Some(&corrupt_base))
        .expect_err("corrupted component baseline must fail frame check");
    match &err {
        net::codec::CodecError::Check {
            tick,
            corrupt_components,
        } => {
            assert_eq!(*tick, 1);
            assert_eq!(
                corrupt_components,
                &vec![CorruptSection {
                    mod_id: "sith-bleed".into(),
                    component_id: "bleed".into(),
                }]
            );
        }
        other => panic!("expected CodecError::Check, got {other:?}"),
    }
    let msg = err.to_string();
    assert!(
        msg.contains("sith-bleed"),
        "error message should name mod: {msg}"
    );
    assert!(
        msg.contains("bleed"),
        "error message should name component: {msg}"
    );

    // Verify verify_parts_components catches split-Parts corruption and
    // verify_sections_blob catches full-blob corruption directly too.
    assert_eq!(
        sim::components::verify_parts_components(
            &corrupt_base.mod_components,
            &corrupt_base.entities,
        ),
        vec![CorruptSection {
            mod_id: "sith-bleed".into(),
            component_id: "bleed".into(),
        }]
    );
    let mut full_blob = sim::components::encode_sections_arc(&base_snap.mod_components).to_vec();
    *full_blob.last_mut().expect("non-empty full blob") ^= 0x01;
    assert_eq!(
        verify_sections_blob(&full_blob),
        vec![CorruptSection {
            mod_id: "sith-bleed".into(),
            component_id: "bleed".into(),
        }]
    );

    // Install check (`Announcement::check_after`) also names mod, component, cell, and tick.
    let ann = sim::Announcement::new(&level, None, &next_snap).expect("announcement");
    let mut wrong_after = next_snap.clone();
    wrong_after.mod_components[0].rows[0].1[0] ^= 0xFF;
    let mismatch = ann
        .check_after(&wrong_after)
        .expect_err("mismatched component must fail check_after");
    match &mismatch {
        sim::Mismatch::State {
            cell,
            tick,
            components,
            ..
        } => {
            assert!(cell.is_some());
            assert_eq!(*tick, 1);
            assert_eq!(
                components.as_ref(),
                &[CorruptSection {
                    mod_id: "sith-bleed".into(),
                    component_id: "bleed".into(),
                }]
            );
        }
        other => panic!("expected Mismatch::State, got {other:?}"),
    }
    let mismatch_text = mismatch.to_string();
    assert!(mismatch_text.contains("sith-bleed"), "{mismatch_text}");
    assert!(mismatch_text.contains("bleed"), "{mismatch_text}");
    assert!(mismatch_text.contains("cell"), "{mismatch_text}");
    assert!(mismatch_text.contains("tick 1"), "{mismatch_text}");
}

#[test]
fn save_with_missing_or_resized_component_warns_and_continues() {
    approved_tests::init_stage_plugins();
    let ground = approved_tests::proving_ground();
    let desc = component_descriptor(
        "sith-bleed",
        "bleed",
        ComponentSize::Fixed(8),
        ComponentSync::AllPeers,
        0,
        0,
    );
    let mods = Arc::new(StaticComponentMods {
        descriptors: vec![desc],
    });
    let modded_level = ground.clone().with_mods(Some(mods));
    let mut world = SimWorld::new(
        WorldConfig {
            seats: 1,
            wanderers: 1,
            ..WorldConfig::one_seat()
        },
        modded_level.clone(),
    )
    .expect("modded world");

    let target = world.snapshot().entities[0].id;
    world
        .mod_components_mut()
        .set(0, target, [1, 2, 3, 4, 5, 6, 7, 8].to_vec());
    let save = Save {
        hz: 125,
        level: modded_level.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: Vec::new(),
        power_labels: Vec::new(),
        feat_labels: Vec::new(),
        mods: Vec::new(),
    };
    let encoded = save.encode();
    let decoded = Save::decode(&encoded).expect("decode save");
    assert_eq!(decoded.snapshot.mod_components.len(), 1);

    // Load into a profile without Sith Bleed: warns naming mod & component, continues stepping.
    let mut unmodded = decoded
        .world(&ground, 1, None)
        .expect("save must load without mod");
    assert!(
        unmodded
            .components_gone()
            .iter()
            .any(|w| w.contains("sith-bleed") && w.contains("bleed")),
        "expected warning naming sith-bleed/bleed, got {:?}",
        unmodded.components_gone()
    );
    assert!(unmodded.snapshot().mod_components.is_empty());
    let _ = sim::step(
        &mut unmodded,
        1,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );

    // Load into a profile where the component changed size (8 -> 12): warns and clears.
    let resized_mods = Arc::new(StaticComponentMods {
        descriptors: vec![component_descriptor(
            "sith-bleed",
            "bleed",
            ComponentSize::Fixed(12),
            ComponentSync::AllPeers,
            0,
            0,
        )],
    });
    let resized_level = ground.with_mods(Some(resized_mods));
    let resized_world = decoded
        .world(&resized_level, 1, None)
        .expect("save must load with resized component");
    assert!(
        resized_world
            .components_gone()
            .iter()
            .any(|w| w.contains("sith-bleed") && w.contains("changed size")),
        "expected resize warning, got {:?}",
        resized_world.components_gone()
    );
    assert!(resized_world.mod_components().is_empty());
}

#[test]
fn authority_only_components_stay_off_wire_and_hidden_from_saber_move() {
    approved_tests::init_stage_plugins();
    let arena = approved_tests::arena();
    let synced_desc = component_descriptor(
        "test-mod",
        "synced",
        ComponentSize::Fixed(4),
        ComponentSync::AllPeers,
        0,
        0,
    );
    let auth_desc = component_descriptor(
        "test-mod",
        "secret",
        ComponentSize::Variable(32),
        ComponentSync::AuthorityOnly,
        0,
        1,
    );

    struct MoveSeesOnlyAllPeers;
    impl SaberMove for MoveSeesOnlyAllPeers {
        fn eval_move(&self, _actor: &MoveActor, _out: &mut MoveMod) {}
        fn eval_move_with_components(
            &self,
            _actor: &MoveActor,
            comp_rows: &[CompRowRef<'_>],
            out: &mut MoveMod,
        ) {
            // Must see local_index 0 (`synced`), must NEVER see local_index 1 (`secret`).
            assert!(
                comp_rows.iter().all(|r| r.comp_index == 0),
                "SaberMove saw an authority_only component row: {comp_rows:?}"
            );
            if comp_rows.iter().any(|r| r.comp_index == 0) {
                out.damage_permille = 1500;
            }
        }
    }

    let mut hooks = Hooks {
        components: vec![synced_desc.clone(), auth_desc.clone()],
        ..Default::default()
    };
    hooks
        .saber_move
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(MoveSeesOnlyAllPeers),
        )
        .unwrap();

    let mut world = SimWorld::new(
        WorldConfig {
            seats: 1,
            wanderers: 0,
            ..WorldConfig::one_seat()
        },
        arena.clone(),
    )
    .expect("arena");
    world.set_hooks(hooks);

    let e0 = world.snapshot().entities[0].id;
    world.mod_components_mut().set(0, e0, vec![1, 2, 3, 4]);
    world
        .mod_components_mut()
        .set(1, e0, b"host-only-secret".to_vec());

    // SaberMove evaluation sees synced (0) and never sees authority_only (1).
    let unlocks = sim::combat::saber::styles::StyleUnlocks::new();
    let site = sim::hooks::MoveSite {
        hooks: &world.hooks().saber_move,
        styles: &[],
        unlocks: &unlocks,
        input_ranges: &[],
        components: Some(world.mod_components()),
    };
    let result = site
        .eval(
            e0,
            Some(sim::combat::saber::Style::Medium),
            0,
            sim::combat::saber::Move::A_TL2BR,
            0,
        )
        .expect("MoveSite saw synced component");
    assert_eq!(result.damage_permille, 1500);

    // Snapshot::encode/decode preserves authority_components (saves & replays).
    let host_snap = world.snapshot();
    assert_eq!(host_snap.mod_components.len(), 1);
    assert_eq!(host_snap.authority_components.len(), 1);
    let roundtrip = Snapshot::decode(&host_snap.encode()).expect("decode full snapshot");
    assert_eq!(
        roundtrip.authority_components,
        host_snap.authority_components
    );

    // Over net::codec, client receives `mod_components` but NEVER `authority_components`,
    // yet host and client snapshot hashes match bit for bit!
    let mut delta = Vec::new();
    let host_parts = host_snap.split();
    net::codec::encode(None, &host_parts, &mut delta);
    let client_parts = net::codec::decode(None, &delta).expect("decode net parts");
    let client_snap = Snapshot::join(&client_parts).expect("join client parts");

    assert_eq!(client_snap.mod_components, host_snap.mod_components);
    assert!(
        client_snap.authority_components.is_empty(),
        "authority_only components must never reach clients"
    );
    assert_eq!(
        client_parts.hash(),
        host_parts.hash(),
        "host and client Parts::hash must agree even with authority_only rows on host"
    );
    assert_eq!(client_snap.hash(), host_snap.hash());

    // Co-op save copies (`Save::encode_without_authority` + `saves::copies::pack`)
    // must strip BOTH active and stashed `authority_only` rows while keeping
    // `all_peers` rows and leaving the host's own `Save::encode()` intact.
    let mut save_snap = host_snap.clone();
    save_snap.stash = sim::Stash::new(vec![sim::Stashed {
        place: sim::Place {
            game: "tsl".into(),
            module: "102per".into(),
            digest: [0x55; 32],
            players: 2,
            cell: sim::CellId(7),
        },
        entities: Vec::new(),
        spawned: Vec::new(),
        roster: None,
        mod_components: host_snap.mod_components.to_vec(),
        authority_components: host_snap.authority_components.to_vec(),
        awaited: Vec::new(),
        crafts: Vec::new(),
    }]);
    let save = Save {
        hz: sim::TickRate::default().hz(),
        level: arena.id(),
        snapshot: save_snap,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let host_disk = Save::decode(&save.encode()).expect("decode host save");
    assert_eq!(host_disk.snapshot.authority_components.len(), 1);
    assert_eq!(
        host_disk.snapshot.stash.to_vec()[0]
            .authority_components
            .len(),
        1
    );

    let copy_bytes = save.encode_without_authority();
    let meta = saves::Meta::default();
    let received = saves::copies::Received {
        host: "host-1".into(),
        from: "Exile".into(),
        slot: "quick".into(),
        build: "test".into(),
    };
    let packed = saves::copies::pack(&meta, &copy_bytes, &received);
    let (_, _, unpacked_world) = saves::copies::unpack(&packed).expect("unpack copy");
    let copy_save = Save::decode(&unpacked_world).expect("decode copy save");
    assert!(
        copy_save.snapshot.authority_components.is_empty(),
        "co-op save copy must not carry active authority_only rows"
    );
    assert!(
        copy_save.snapshot.stash.to_vec()[0]
            .authority_components
            .is_empty(),
        "co-op save copy must not carry stashed authority_only rows"
    );
    assert_eq!(copy_save.snapshot.mod_components, host_snap.mod_components);
    assert_eq!(
        copy_save.snapshot.stash.to_vec()[0]
            .mod_components
            .as_slice(),
        host_snap.mod_components.as_slice()
    );
}

#[test]
fn component_tick_native_parity_and_removal() {
    approved_tests::init_stage_plugins();
    let arena = approved_tests::arena();
    let desc = component_descriptor(
        "bleed-test",
        "bleed",
        ComponentSize::Fixed(8),
        ComponentSync::AllPeers,
        0,
        0,
    );

    struct NativeTick;
    impl ComponentTick for NativeTick {
        fn tick_component(
            &self,
            now_ms: u64,
            dt_ms: u32,
            comp_index: u16,
            _stride: u16,
            rows: &mut [ComponentRowMut],
            deltas: &mut [StatDelta],
        ) {
            if comp_index != 0 {
                return;
            }
            let prev_now = now_ms.saturating_sub(u64::from(dt_ms));
            for (row, delta) in rows.iter_mut().zip(deltas.iter_mut()) {
                let start = u64::from(read_u32_le(&row.bytes, 0).unwrap());
                let end = u64::from(read_u32_le(&row.bytes, 4).unwrap());
                if now_ms >= end {
                    row.remove = true;
                } else if now_ms > start
                    && (now_ms - start) / 1000 > prev_now.saturating_sub(start) / 1000
                {
                    delta.vitality = -400;
                }
            }
        }
    }

    let mut hooks = Hooks {
        components: vec![desc],
        ..Default::default()
    };
    hooks
        .component_tick
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(NativeTick),
        )
        .unwrap();

    let mut world = SimWorld::new(
        WorldConfig {
            seats: 1,
            wanderers: 0,
            ..WorldConfig::one_seat()
        },
        arena,
    )
    .expect("arena");
    world.set_hooks(hooks);

    let e0 = world.snapshot().entities[0].id;
    let start_hp = world.snapshot().entities[0].fighter.unwrap().hp;
    let mut row = [0u8; 8];
    write_u32_le(&mut row, 0, 0);
    write_u32_le(&mut row, 4, 2000);
    world.mod_components_mut().set(0, e0, row.to_vec());

    // Step 2.1 seconds at 8ms (263 ticks): should tick once at 1000ms (-400 HP)
    // and remove the row at 2000ms.
    let mut snap = world.snapshot();
    for tick in 1..=263u64 {
        snap = sim::step(
            &mut world,
            tick,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
    }
    let end_hp = snap.entities[0].fighter.unwrap().hp;
    assert_eq!(
        start_hp - end_hp,
        400,
        "expected 1 bleed tick of 400 hundredths"
    );
    assert!(
        snap.mod_components.is_empty(),
        "bleed row should be removed once now_ms >= end_ms"
    );
}

#[test]
fn component_tick_truncates_fixed_stride_and_preserves_wrong_lengths() {
    approved_tests::init_stage_plugins();
    let fixed6 = component_descriptor(
        "odd-mod",
        "six",
        ComponentSize::Fixed(6),
        ComponentSync::AllPeers,
        0,
        0,
    );
    let var10 = component_descriptor(
        "odd-mod",
        "var",
        ComponentSize::Variable(10),
        ComponentSync::AllPeers,
        0,
        1,
    );
    let mut tables = sim::components::ModComponentTables::new(vec![fixed6, var10]);
    let e1 = sim::SimId(10);
    let e2 = sim::SimId(20);
    tables.set(0, e1, vec![1, 2, 3, 4, 5, 6]);
    tables.set(0, e2, vec![9, 8, 7, 6, 5, 4]);
    tables.set(1, e1, vec![0xAA; 4]);

    // Fixed(6): stride is 8. A guest writing back the full 8-byte slot is
    // truncated to 6 bytes and kept; a guest writing 3 bytes keeps the old row.
    let mut rows = tables.copy_rows_for_tick(0);
    rows[0].bytes = vec![10, 20, 30, 40, 50, 60, 0, 0];
    rows[1].bytes = vec![1, 2, 3];
    tables.commit_tick_rows(0, rows);
    assert_eq!(tables.get(0, e1), Some(&[10, 20, 30, 40, 50, 60][..]));
    assert_eq!(
        tables.get(0, e2),
        Some(&[9, 8, 7, 6, 5, 4][..]),
        "wrong length must preserve previous row instead of deleting it"
    );

    // Variable(10): a guest writing 12 bytes (stride 12 > max 10) keeps old row.
    let mut vrows = tables.copy_rows_for_tick(1);
    vrows[0].bytes = vec![0xBB; 12];
    tables.commit_tick_rows(1, vrows);
    assert_eq!(
        tables.get(1, e1),
        Some(&[0xAA; 4][..]),
        "over-max variable row must preserve previous row"
    );
}

#[test]
fn advance_only_prunes_despawned_component_rows_and_snapshot_is_readonly() {
    approved_tests::init_stage_plugins();
    let arena = approved_tests::arena();
    let desc = component_descriptor(
        "prune-mod",
        "tag",
        ComponentSize::Fixed(4),
        ComponentSync::AllPeers,
        0,
        0,
    );
    let mut world = SimWorld::new(
        WorldConfig {
            seats: 1,
            wanderers: 0,
            ..WorldConfig::one_seat()
        },
        arena,
    )
    .expect("arena");
    world.set_hooks(Hooks {
        components: vec![desc],
        ..Default::default()
    });
    let live_id = world.snapshot().entities[0].id;
    let ghost_id = sim::SimId(999_999);
    world.mod_components_mut().set(0, live_id, vec![1, 2, 3, 4]);
    world
        .mod_components_mut()
        .set(0, ghost_id, vec![9, 9, 9, 9]);

    // Calling `snapshot()` does NOT mutate or prune component tables.
    let _ = world.snapshot();
    assert_eq!(
        world.mod_components().get(0, ghost_id),
        Some(&[9, 9, 9, 9][..])
    );

    // Stepping with `advance_only` (no `snapshot()` call) prunes the ghost row.
    world.advance_only(1, &TickInput::default(), 8, StepReason::Authority);
    assert_eq!(
        world.mod_components().get(0, live_id),
        Some(&[1, 2, 3, 4][..])
    );
    assert_eq!(
        world.mod_components().get(0, ghost_id),
        None,
        "advance_only must prune component rows for absent entities"
    );
}

#[test]
fn mod_components_move_with_module_stash_and_return() {
    approved_tests::init_stage_plugins();
    let ground = approved_tests::proving_ground();
    let desc = component_descriptor(
        "sith-bleed",
        "bleed",
        ComponentSize::Fixed(8),
        ComponentSync::AllPeers,
        0,
        0,
    );
    let mods = Arc::new(StaticComponentMods {
        descriptors: vec![desc],
    });
    let level_a = ground.with_mods(Some(Arc::clone(&mods) as Arc<dyn ModHooks>));
    let mut world = SimWorld::new(
        WorldConfig {
            seats: 1,
            wanderers: 0,
            ..WorldConfig::one_seat()
        },
        level_a.clone(),
    )
    .expect("module a");

    let snap_a = world.snapshot();
    let avatar_id = snap_a
        .entities
        .iter()
        .find(|e| matches!(e.kind, sim::Kind::Avatar(_)))
        .expect("avatar")
        .id;
    let obj_id = snap_a
        .entities
        .iter()
        .find(|e| matches!(e.kind, sim::Kind::Object(..)))
        .expect("object")
        .id;

    world
        .mod_components_mut()
        .set(0, avatar_id, [1, 1, 1, 1, 2, 2, 2, 2].to_vec());
    world
        .mod_components_mut()
        .set(0, obj_id, [3, 3, 3, 3, 4, 4, 4, 4].to_vec());

    // Build a second module with a different name so leaving module A stashes it.
    let mut mod_b_data = (**level_a.module().expect("module")).clone();
    mod_b_data.name = "proving_ground_b".into();
    let level_b = level_a
        .clone()
        .with_module(mod_b_data)
        .with_mods(Some(mods));

    world.install(level_b, None).expect("install module b");
    let snap_b = world.snapshot();
    // Avatar kept its row across the transition; module A's object moved into stash.
    assert_eq!(
        world.mod_components().get(0, avatar_id),
        Some(&[1, 1, 1, 1, 2, 2, 2, 2][..])
    );
    assert_eq!(world.mod_components().get(0, obj_id), None);
    let stashed_a = snap_b
        .stash
        .iter()
        .find(|s| s.place.module == level_a.place().unwrap().module)
        .expect("module a stashed");
    assert_eq!(stashed_a.mod_components.len(), 1);
    assert_eq!(
        stashed_a.mod_components[0].rows,
        vec![(obj_id, vec![3, 3, 3, 3, 4, 4, 4, 4])]
    );

    // Return to module A: both avatar's and module A object's rows are present.
    world.install(level_a, None).expect("return to module a");
    assert_eq!(
        world.mod_components().get(0, avatar_id),
        Some(&[1, 1, 1, 1, 2, 2, 2, 2][..])
    );
    assert_eq!(
        world.mod_components().get(0, obj_id),
        Some(&[3, 3, 3, 3, 4, 4, 4, 4][..])
    );
}

#[cfg(feature = "wasm")]
#[test]
fn sith_bleed_component_tick_cost_40_and_160() {
    approved_tests::init_stage_plugins();
    use std::time::Instant;
    use wasm_host::{Guest, GuestHandle, Host, WasmComponentTick, validate};

    let Some(bytes) = approved_tests::sith_bleed_module(env!("CARGO_TARGET_TMPDIR")) else {
        return;
    };
    let host = Host::with_cache(None).expect("wasm host");
    let validated = validate("sith-bleed", &bytes).expect("valid sith-bleed");
    let handle = GuestHandle::new(
        Guest::load_with(&host, &validated, &[10.0, 282.0]).expect("load sith-bleed"),
    );
    let hook = WasmComponentTick::new(&handle).expect("component tick export");

    for count in [40usize, 160usize] {
        let mut rows: Vec<ComponentRowMut> = (1..=count as u32)
            .map(|id| {
                let mut buf = [0u8; 8];
                sim::hooks::write_u64_le(&mut buf, 0, 12_016);
                ComponentRowMut {
                    entity: id,
                    bytes: buf.to_vec(),
                    remove: false,
                }
            })
            .collect();
        let mut deltas = vec![StatDelta::default(); count];
        // Warm up.
        hook.tick_component(1016, 8, 0, 8, &mut rows, &mut deltas);
        assert!(deltas.iter().all(|d| d.vitality == -400));

        let iters = 200u32;
        let t0 = Instant::now();
        for step in 0..iters {
            deltas.fill(StatDelta::default());
            hook.tick_component(500 + u64::from(step) * 8, 8, 0, 8, &mut rows, &mut deltas);
        }
        let us_per_step = t0.elapsed().as_secs_f64() * 1e6 / f64::from(iters);
        println!(
            "sith_bleed kjk_component_tick ({count} bleeding chars): {us_per_step:.1} us/step"
        );
    }
    assert_eq!(handle.faults(), 0);
}
