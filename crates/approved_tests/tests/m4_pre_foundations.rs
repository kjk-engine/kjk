//! Milestone 4 PR 4.0-pre verification tests:
//! - `M4-6` + `M5`: Seam 7+ `SharedSections` / `ModComponentTables` / `ModKvStore`
//!   lazy caching, zero-double-encode `Snapshot::hash()` / `authority_hash()` /
//!   `split()` parity, and exhaustive cache-invalidation matrix.
//! - `M4-16`: Sim bounds bake (`sim-bounds-v1`) + zero-`MDL`/zero-`MDX` baked allowlist.
//! - `S15`: Floating-origin `RenderOrigin` & `ActiveFrameResolver` round-trip proofs.

use sim::components::ModComponentTables;
use sim::kv::ModKvStore;
use sim::{Level, SimId, SimWorld, Snapshot, StepReason, TickInput, WorldConfig, step};
use sim_core::cold_cx::{KvNamespaceSpec, KvSync, KvValue};
use sim_core::hooks::{ComponentDescriptor, ComponentSize, ComponentSync};

fn make_desc(
    mod_index: u32,
    local_index: u16,
    id: &str,
    size: ComponentSize,
    sync: ComponentSync,
) -> ComponentDescriptor {
    ComponentDescriptor {
        mod_index,
        mod_id: format!("mod_{mod_index}"),
        local_index,
        component_id: id.to_string(),
        size,
        sync,
    }
}

fn reference_authority_hash(snap: &Snapshot) -> sim::SnapshotHash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-authority-hash-v1\0");
    let mut state = sim_core::wire::Writer::default();
    let encoded_full = snap.encode();
    // Re-encode state via Parts::hash() (independent reference)
    let state_hash = snap.split().hash();
    hasher.update(&state_hash.0);
    sim::components::encode_sections(&snap.authority_components, &mut state);
    sim::kv::encode_kv_sections(&snap.authority_kv, true, &mut state);
    sim::kv::encode_deferred_events(&snap.deferred_mod_events, &mut state);
    hasher.update(&state.0);
    let _ = encoded_full;
    sim::SnapshotHash(*hasher.finalize().as_bytes())
}

#[test]
fn m4_6_seam7_shared_sections_reuse_and_hash_parity() {
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
    let level = Level::arena();
    let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("arena world");
    let descs = vec![
        make_desc(
            1,
            0,
            "all_peers_big",
            ComponentSize::Variable(512),
            ComponentSync::AllPeers,
        ),
        make_desc(
            1,
            1,
            "auth_big_0",
            ComponentSize::Variable(512),
            ComponentSync::AuthorityOnly,
        ),
        make_desc(
            1,
            2,
            "auth_big_1",
            ComponentSize::Variable(512),
            ComponentSync::AuthorityOnly,
        ),
        make_desc(
            1,
            3,
            "auth_big_2",
            ComponentSize::Variable(512),
            ComponentSync::AuthorityOnly,
        ),
        make_desc(
            1,
            4,
            "auth_big_3",
            ComponentSize::Variable(512),
            ComponentSync::AuthorityOnly,
        ),
    ];
    world.mod_components_mut().set_descriptors(descs);
    // Keep the 300 synthetic entity IDs alive across step()'s dead-entity prune.
    let mut lifetimes = std::collections::BTreeMap::new();
    for local_idx in 1..=4u16 {
        lifetimes.insert((1u32, local_idx), sim_core::hooks::ComponentLifetime::Game);
    }
    world.mod_components_mut().set_lifetimes(&lifetimes);
    world.mod_kv_mut().set_specs(vec![KvNamespaceSpec {
        mod_id: "mod_1".to_string(),
        schema_version: 1,
        max_keys: 512,
        max_bytes: 128 * 1024,
        all_peers_max_bytes: 1024,
        exported_prefixes: Vec::new(),
    }]);

    // Populate live entities with `AllPeers` rows (512 B) + 300 entities x 4 x 512 B = 600 KiB
    // authority-only rows + 64 KiB authority_kv (mirrors `M4-6`).
    let initial = world.snapshot();
    for entity in &initial.entities {
        let mut ap = vec![0x33u8; 512];
        ap[0] = (entity.id.0 & 0xff) as u8;
        world.mod_components_mut().set(0, entity.id, ap);
    }
    for i in 0..300u32 {
        for t in 1..=4usize {
            let mut payload = vec![(i & 0xff) as u8; 512];
            payload[0] = (i >> 8) as u8;
            payload[1] = t as u8;
            world.mod_components_mut().set(t, SimId(1000 + i), payload);
        }
    }
    for k in 0..256u32 {
        let val = vec![(k & 0xff) as u8; 256];
        world
            .mod_kv_mut()
            .set(
                "mod_1",
                KvSync::AuthorityOnly,
                &format!("k_{k:03}"),
                KvValue::Bytes(val),
            )
            .expect("kv set");
    }
    world
        .mod_kv_mut()
        .set("mod_1", KvSync::AllPeers, "mode", KvValue::Int(42))
        .expect("kv all_peers set");

    let snap1 = world.snapshot();
    // Authority encoding must remain lazy until demanded!
    assert!(!snap1.authority_components.has_cached_encoded());
    assert!(!snap1.authority_kv.has_cached_encoded());

    // Hash parity vs Parts::hash and reference authority encoder.
    let h1 = snap1.hash();
    let parts1 = snap1.split();
    assert_eq!(
        h1,
        parts1.hash(),
        "streaming Snapshot::hash must equal Parts::hash"
    );
    assert_eq!(snap1.authority_hash(), reference_authority_hash(&snap1));
    assert!(snap1.authority_components.has_cached_encoded());
    assert!(snap1.authority_kv.has_cached_encoded());

    // Clean tick: Arc::ptr_eq reuse across snapshots for ALL 4 section surfaces!
    let snap2 = step(
        &mut world,
        1,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );
    assert!(snap1.mod_components.ptr_eq(&snap2.mod_components));
    assert!(
        snap1
            .authority_components
            .ptr_eq(&snap2.authority_components)
    );
    assert!(snap1.mod_kv.ptr_eq(&snap2.mod_kv));
    assert!(snap1.authority_kv.ptr_eq(&snap2.authority_kv));
    assert!(snap2.authority_components.has_cached_encoded());

    // Dirty 1 authority row -> authority_components advances immediately while all_peers stays shared!
    let mut updated = vec![0x77u8; 512];
    updated[0] = 0x99;
    world.mod_components_mut().set(1, SimId(1005), updated);
    let snap3 = world.snapshot();
    assert!(snap2.mod_components.ptr_eq(&snap3.mod_components));
    assert!(
        !snap2
            .authority_components
            .ptr_eq(&snap3.authority_components)
    );
    assert_eq!(snap3.hash(), snap3.split().hash());
    assert_eq!(snap3.authority_hash(), reference_authority_hash(&snap3));
    assert_ne!(snap2.authority_hash(), snap3.authority_hash());

    // Direct mutation through DerefMut invalidates cached encoded bytes automatically!
    let mut snap4 = snap3.clone();
    assert!(snap4.authority_kv.has_cached_encoded());
    snap4.authority_kv[0].rng_counter += 1;
    assert!(!snap4.authority_kv.has_cached_encoded());
    assert_eq!(snap4.authority_hash(), reference_authority_hash(&snap4));
    assert_ne!(snap3.authority_hash(), snap4.authority_hash());
}

#[test]
fn m5_cache_invalidation_matrix() {
    let descs = vec![
        make_desc(1, 0, "ap", ComponentSize::Fixed(4), ComponentSync::AllPeers),
        make_desc(
            1,
            1,
            "au",
            ComponentSize::Fixed(4),
            ComponentSync::AuthorityOnly,
        ),
    ];
    let mut tables = ModComponentTables::new(descs.clone());
    tables.set(0, SimId(10), vec![1, 2, 3, 4]);
    tables.set(1, SimId(10), vec![5, 6, 7, 8]);
    let (ap0, au0) = tables.to_shared_sections();

    // 1. Clone then mutate clone -> original untouched, clone invalidated.
    let mut cloned = tables.clone();
    cloned.set(0, SimId(10), vec![9, 9, 9, 9]);
    let (ap_orig, _) = tables.to_shared_sections();
    let (ap_clone, _) = cloned.to_shared_sections();
    assert!(ap0.ptr_eq(&ap_orig));
    assert!(!ap0.ptr_eq(&ap_clone));
    assert_eq!(ap_clone[0].rows[0].1, vec![9, 9, 9, 9]);

    // 2. Rollback via replace_from_snapshot invalidates cache cleanly.
    let mut restored = cloned.clone();
    restored.replace_from_snapshot(&ap0, &au0);
    let (ap_restored, au_restored) = restored.to_shared_sections();
    assert_eq!(ap_restored, ap0);
    assert_eq!(au_restored, au0);

    // 3. Descriptor reload preserves matching rows and invalidates cache.
    let mut reloaded = tables.clone();
    let reordered = vec![descs[1].clone(), descs[0].clone()];
    reloaded.set_descriptors(reordered);
    let (ap_rel, au_rel) = reloaded.to_shared_sections();
    assert_eq!(ap_rel, ap0);
    assert_eq!(au_rel, au0);

    // 4. Row migration via take_entities invalidates cache cleanly.
    let mut mig = tables.clone();
    let (taken_ap, taken_au) = mig.take_entities(|id| id == SimId(10));
    assert_eq!(taken_ap.len(), 1);
    assert_eq!(taken_au.len(), 1);
    let (ap_after, au_after) = mig.to_shared_sections();
    assert!(ap_after.is_empty());
    assert!(au_after.is_empty());

    // 5. u64::MAX -> 0 generation wrap-around does NOT serve stale cached bytes!
    let mut wrap_tables = tables.clone();
    wrap_tables.set_generations_for_test(0, u64::MAX, u64::MAX);
    let (ap_before_wrap, _) = wrap_tables.to_shared_sections();
    wrap_tables.set(0, SimId(10), vec![42, 42, 42, 42]);
    let (ap_after_wrap, _) = wrap_tables.to_shared_sections();
    assert!(!ap_before_wrap.ptr_eq(&ap_after_wrap));
    assert_eq!(ap_after_wrap[0].rows[0].1, vec![42, 42, 42, 42]);

    // Same wrap-around + clone-then-mutate + rollback checks for ModKvStore.
    let mut kv = ModKvStore::default();
    kv.set("m", KvSync::AuthorityOnly, "a", KvValue::Int(1))
        .unwrap();
    let (_, kv_au0) = kv.to_shared_sections();
    let mut kv_clone = kv.clone();
    kv_clone.next_rng_u32("m");
    let (_, kv_au_clone) = kv_clone.to_shared_sections();
    assert!(!kv_au0.ptr_eq(&kv_au_clone));
    assert_eq!(kv_au_clone[0].rng_counter, 1);

    kv_clone.replace_from_snapshot(&[], &kv_au0);
    let (_, kv_restored) = kv_clone.to_shared_sections();
    assert_eq!(kv_restored, kv_au0);

    kv.set_generations_for_test(u64::MAX, u64::MAX);
    let (_, kv_before_wrap) = kv.to_shared_sections();
    kv.set("m", KvSync::AuthorityOnly, "a", KvValue::Int(99))
        .unwrap();
    let (_, kv_after_wrap) = kv.to_shared_sections();
    assert!(!kv_before_wrap.ptr_eq(&kv_after_wrap));
    assert_eq!(kv_after_wrap[0].entries[0].1, KvValue::Int(99));
}

#[test]
fn m4_16_baked_allowlist_forbids_mdl_and_mdx() {
    use fmt_odyssey::ResType;
    assert!(!session::recording_source::is_sim_baked_allowed_restype(
        ResType::MDL
    ));
    assert!(!session::recording_source::is_sim_baked_allowed_restype(
        ResType::MDX
    ));
    assert!(!session::recording_source::is_sim_baked_allowed_restype(
        ResType::TPC
    ));
    assert!(!session::recording_source::is_sim_baked_allowed_restype(
        ResType::TGA
    ));
    assert!(!session::recording_source::is_sim_baked_allowed_restype(
        ResType::TXI
    ));
    assert!(!session::recording_source::is_sim_baked_allowed_restype(
        ResType::WAV
    ));
    assert!(!session::recording_source::is_sim_baked_allowed_restype(
        ResType::BIK
    ));
    assert!(session::recording_source::is_sim_baked_allowed_restype(
        ResType::WOK
    ));
    assert!(session::recording_source::is_sim_baked_allowed_restype(
        ResType::NCS
    ));
}

/// PR 4.0-pre / `H11` / `S15`: guard against regressing swept Action/JA, RTwP,
/// and FX presentation files back to raw `game_to_bevy()` world-point
/// multiplication instead of `RenderOrigin`-aware `to_bevy_world` /
/// `to_game_world`.
#[test]
fn s15_render_origin_sweep_allowlist_guard() {
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root");
    let swept_zero_raw_files = [
        "crates/game/src/bark_view.rs",
        "crates/game/src/floaty_view.rs",
        "crates/game/src/loose_view.rs",
        "crates/game/src/sim_blades.rs",
        "crates/game/src/cast.rs",
        "crates/game/src/ui_view.rs",
        "crates/game_action_hud/src/duel_view.rs",
        "crates/game_effects/src/body_marks.rs",
        "crates/game_effects/src/severing.rs",
    ];
    for rel in swept_zero_raw_files {
        let src = std::fs::read_to_string(repo_root.join(rel))
            .unwrap_or_else(|e| panic!("read {rel}: {e}"));
        assert!(
            !src.contains("game_to_bevy("),
            "{rel} reintroduced a raw game_to_bevy() call; use to_bevy_world / to_game_world"
        );
    }
    // Also verify `ActiveFrameResolver` replaced `&FlatFrames` in spawn/rain/scene.
    for rel in [
        "crates/game_render/src/spawn.rs",
        "crates/game_render/src/rain.rs",
        "crates/game/src/scene.rs",
    ] {
        let src = std::fs::read_to_string(repo_root.join(rel))
            .unwrap_or_else(|e| panic!("read {rel}: {e}"));
        assert!(
            !src.contains("&FlatFrames"),
            "{rel} reintroduced hardcoded &FlatFrames; use ActiveFrameResolver"
        );
    }
}
