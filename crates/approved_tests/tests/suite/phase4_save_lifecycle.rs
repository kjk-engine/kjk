//! PR 4.3 acceptance tests: unified world-scoped ModKvStore, per-mod isolated
//! RNG, ColdCx atomic savepoint rollback, Snapshot::authority_hash(), Fit/Strict
//! mid-save lifecycle, pre-Phase-4 LEGACY vs 0 upgrade sentinel, dormant KV,
//! and mandatory pre-strip save backups.

use std::sync::{Arc, Mutex};

use sim::components::ComponentSection;
use sim::hooks::{ComponentDescriptor, ComponentSize, ComponentSync, Hooks, ModHooks};
use sim::kv::{KvSection, validate_profile_quotas};
use sim::{
    ColdCx, DeferredModEvent, KvError, KvNamespaceSpec, KvSync, KvValue, LEGACY_SCHEMA_VERSION,
    Save, SaveLoadError, SaveLoadPolicy, SaveUpgradeHook, SavedModRecord, SimId, SimWorld,
    TickRate, WorldConfig, canon_f32,
};

type UpgradeHookEntry = (u32, String, Arc<dyn SaveUpgradeHook>);
type UpgradeOrderLog = Arc<Mutex<Vec<(String, u32, u32, Option<Vec<u8>>)>>>;

struct TestProfileMods {
    digest: [u8; 32],
    components: Vec<ComponentDescriptor>,
    kv_specs: Vec<KvNamespaceSpec>,
    mod_records: Vec<SavedModRecord>,
    upgrades: Arc<Vec<UpgradeHookEntry>>,
}

impl ModHooks for TestProfileMods {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            components: self.components.clone(),
            kv_specs: self.kv_specs.clone(),
            mod_records: self.mod_records.clone(),
            ..Default::default()
        };
        for (idx, mod_id, hook) in self.upgrades.iter() {
            let h = Arc::clone(hook);
            hooks.save_upgrades.insert(
                *idx,
                (
                    mod_id.clone(),
                    Box::new(move |from: u32, to: u32, cx: &mut ColdCx<'_>| {
                        h.on_save_upgrade(from, to, cx)
                    }),
                ),
            );
        }
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        self.digest
    }

    fn components(&self) -> &[ComponentDescriptor] {
        &self.components
    }

    fn kv_specs(&self) -> &[KvNamespaceSpec] {
        &self.kv_specs
    }

    fn mod_records(&self) -> &[SavedModRecord] {
        &self.mod_records
    }
}

fn comp_desc(
    mod_id: &str,
    mod_index: u32,
    local_index: u16,
    comp_id: &str,
    sync: ComponentSync,
) -> ComponentDescriptor {
    ComponentDescriptor {
        mod_id: mod_id.to_string(),
        component_id: comp_id.to_string(),
        mod_index,
        local_index,
        size: ComponentSize::Fixed(4),
        sync,
    }
}

fn mod_record(id: &str, version: &str, schema_version: u32) -> SavedModRecord {
    SavedModRecord {
        id: id.to_string(),
        version: version.to_string(),
        schema_version,
        digest: *blake3::hash(format!("{id}@{version}#{schema_version}").as_bytes()).as_bytes(),
    }
}

#[test]
fn mod_kv_quotas_isolation_canon_f32_and_exported_prefixes() {
    approved_tests::init_stage_plugins();
    // 1. Mount-time profile quota validation rejects > 4 KiB all_peers sum.
    let specs_ok: Vec<KvNamespaceSpec> = (0..4)
        .map(|i| KvNamespaceSpec::default_for(format!("mod_{i}")))
        .collect();
    assert!(validate_profile_quotas(&specs_ok).is_ok());

    let mut specs_over = specs_ok.clone();
    specs_over.push(KvNamespaceSpec::default_for("mod_4"));
    let err = validate_profile_quotas(&specs_over).expect_err("5 * 1 KiB exceeds 4 KiB all_peers");
    assert!(err.contains("all_peers"), "{err}");

    // 2. Live ModKvStore per-mod isolation, exported prefixes, canon_f32, and RNG.
    let mut spec_a = KvNamespaceSpec::default_for("mod_a");
    spec_a.max_keys = 3;
    spec_a.max_bytes = 128;
    spec_a.all_peers_max_bytes = 32;
    spec_a.exported_prefixes = vec!["pub.".to_string()];

    let spec_b = KvNamespaceSpec::default_for("mod_b");
    let mut kv = sim::kv::ModKvStore::new(42, vec![spec_a, spec_b]);

    // Mod A writes exported + private keys and hits its own key limit (3).
    kv.set("mod_a", KvSync::AuthorityOnly, "pub.rank", KvValue::Int(7))
        .unwrap();
    kv.set(
        "mod_a",
        KvSync::AuthorityOnly,
        "secret",
        KvValue::Bool(true),
    )
    .unwrap();
    kv.set("mod_a", KvSync::AllPeers, "hud", KvValue::float(-0.0))
        .unwrap();
    assert_eq!(
        kv.get("mod_a", KvSync::AllPeers, "hud"),
        Some(&KvValue::Float(0))
    );
    assert_eq!(
        kv.set("mod_a", KvSync::AuthorityOnly, "k4", KvValue::Int(1)),
        Err(KvError::QuotaKeysExceeded {
            mod_id: "mod_a".to_string(),
            max: 3,
        })
    );

    // Mod A exhausting its budget NEVER affects Mod B!
    kv.set(
        "mod_b",
        KvSync::AuthorityOnly,
        "ok",
        KvValue::Str("fine".into()),
    )
    .expect("Mod B must remain unaffected by Mod A quota exhaustion");

    // all_peers cap enforced independently on Mod A (32 B limit) and total bytes cap (128 B).
    kv.remove("mod_a", KvSync::AuthorityOnly, "secret");
    assert!(matches!(
        kv.set(
            "mod_a",
            KvSync::AllPeers,
            "big",
            KvValue::Bytes(vec![0xAA; 40])
        ),
        Err(KvError::AllPeersQuotaExceeded { .. })
    ));
    assert!(matches!(
        kv.set(
            "mod_a",
            KvSync::AuthorityOnly,
            "huge",
            KvValue::Bytes(vec![0xBB; 120])
        ),
        Err(KvError::QuotaBytesExceeded { .. })
    ));

    // Cross-mod exported read: allowed for "pub.*", denied for private keys.
    assert_eq!(
        kv.get_exported("mod_a", KvSync::AuthorityOnly, "pub.rank"),
        Some(&KvValue::Int(7))
    );
    assert_eq!(kv.get_exported("mod_a", KvSync::AllPeers, "hud"), None);

    // canon_f32 normalizes -0.0 and distinct NaN bit patterns; non-canonical rejected.
    assert_eq!(canon_f32(-0.0), 0x0000_0000);
    assert_eq!(canon_f32(0.0), 0x0000_0000);
    assert_eq!(canon_f32(f32::from_bits(0x7FC0_1234)), 0x7FC0_0000);
    assert_eq!(canon_f32(f32::from_bits(0xFFC0_9999)), 0x7FC0_0000);
    assert_eq!(
        kv.set(
            "mod_b",
            KvSync::AuthorityOnly,
            "bad_nan",
            KvValue::Float(0x7FC0_1234)
        ),
        Err(KvError::NonCanonicalFloat)
    );

    // Isolated per-mod deterministic RNG: drawing on Mod A never shifts Mod B.
    let mut kv_clean = sim::kv::ModKvStore::new(42, Vec::new());
    let b0_expected = kv_clean.next_rng_u32("mod_b");
    let b1_expected = kv_clean.next_rng_u32("mod_b");
    let _a0 = kv.next_rng_u32("mod_a");
    let _a1 = kv.next_rng_u32("mod_a");
    let _a2 = kv.next_rng_u32("mod_a");
    assert_eq!(kv.next_rng_u32("mod_b"), b0_expected);
    assert_eq!(kv.next_rng_u32("mod_b"), b1_expected);
    assert_eq!(kv.rng_counter("mod_a"), 3);
    assert_eq!(kv.rng_counter("mod_b"), 2);
}

#[test]
fn cold_cx_atomic_savepoint_rollback() {
    approved_tests::init_stage_plugins();
    let mods = Arc::new(TestProfileMods {
        digest: [1; 32],
        components: vec![comp_desc(
            "mod_a",
            0,
            0,
            "state",
            ComponentSync::AuthorityOnly,
        )],
        kv_specs: vec![KvNamespaceSpec::default_for("mod_a")],
        mod_records: vec![mod_record("mod_a", "1.0.0", 1)],
        upgrades: Arc::new(Vec::new()),
    });
    let level = approved_tests::arena().with_mods(Some(mods));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("world");
    let player_id = world.snapshot().entities[0].id;

    // Seed baseline state.
    world
        .run_cold_tx("mod_a", 0, 0, false, |cx| -> Result<(), String> {
            cx.kv_set(KvSync::AuthorityOnly, "quest", KvValue::Int(10))
                .map_err(|e| e.to_string())?;
            cx.comp_set(0, player_id, vec![1, 2, 3, 4])?;
            Ok(())
        })
        .expect("baseline commit");
    let before_snap = world.snapshot();
    let before_auth_hash = before_snap.authority_hash();

    // Mutate KV, components, RNG, events, and notices — then fail & roll back!
    let err = world
        .run_cold_tx("mod_a", 0, 0, false, |cx| -> Result<(), String> {
            cx.kv_set(KvSync::AuthorityOnly, "quest", KvValue::Int(999))
                .map_err(|e| e.to_string())?;
            cx.kv_set(KvSync::AllPeers, "hud_step", KvValue::Int(2))
                .map_err(|e| e.to_string())?;
            cx.comp_set(0, player_id, vec![9, 9, 9, 9])?;
            let _ = cx.rng_u32().map_err(|e| e.to_string())?;
            cx.emit_event("mod_a.ping", vec![7, 8])?;
            cx.emit_notice(None, 3, vec![42])?;
            Err("simulated fault".to_string())
        })
        .expect_err("transaction must fail");
    assert_eq!(err, "simulated fault");

    let after_snap = world.snapshot();
    assert_eq!(after_snap.authority_hash(), before_auth_hash);
    assert_eq!(
        world.mod_kv().get("mod_a", KvSync::AuthorityOnly, "quest"),
        Some(&KvValue::Int(10))
    );
    assert_eq!(
        world.mod_kv().get("mod_a", KvSync::AllPeers, "hud_step"),
        None
    );
    assert_eq!(world.mod_kv().rng_counter("mod_a"), 0);
    assert_eq!(
        world.mod_components().get(0, player_id),
        Some(&[1, 2, 3, 4][..])
    );
    assert!(world.deferred_mod_events().is_empty());

    // Read-only ColdCx rejects writes.
    let ro_err = world
        .run_cold_tx("mod_a", 0, 0, true, |cx| {
            cx.kv_set(KvSync::AuthorityOnly, "x", KvValue::Bool(true))
        })
        .expect_err("read-only must fail");
    assert_eq!(ro_err, KvError::ReadOnlyContext);
}

#[test]
fn snapshot_authority_hash_and_net_isolation() {
    approved_tests::init_stage_plugins();
    let mods = Arc::new(TestProfileMods {
        digest: [2; 32],
        components: vec![
            comp_desc("mod_a", 0, 0, "pub_c", ComponentSync::AllPeers),
            comp_desc("mod_a", 0, 1, "priv_c", ComponentSync::AuthorityOnly),
        ],
        kv_specs: vec![KvNamespaceSpec::default_for("mod_a")],
        mod_records: vec![mod_record("mod_a", "1.0.0", 1)],
        upgrades: Arc::new(Vec::new()),
    });
    let level = approved_tests::arena().with_mods(Some(mods));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");
    let player_id = world.snapshot().entities[0].id;

    world
        .run_cold_tx("mod_a", 0, 0, false, |cx| -> Result<(), String> {
            cx.kv_set(KvSync::AllPeers, "stage", KvValue::Int(3))
                .map_err(|e| e.to_string())?;
            cx.kv_set(KvSync::AuthorityOnly, "secret_roll", KvValue::Int(42))
                .map_err(|e| e.to_string())?;
            cx.comp_set(0, player_id, vec![10, 20, 30, 40])?;
            cx.comp_set(1, player_id, vec![50, 60, 70, 80])?;
            let _ = cx.rng_u32().map_err(|e| e.to_string())?;
            cx.emit_event("bounty.spawn", vec![1, 2, 3])?;
            Ok(())
        })
        .expect("commit");

    let snap1 = world.snapshot();
    let parts = snap1.split();
    assert_eq!(parts.hash(), snap1.hash());
    assert_eq!(parts.bytes(), snap1.encode());

    // Round-trip over Snapshot::encode/decode preserves BOTH hashes and authority data.
    let decoded = sim::Snapshot::decode(&snap1.encode()).expect("decode snapshot");
    assert_eq!(decoded.hash(), snap1.hash());
    assert_eq!(decoded.authority_hash(), snap1.authority_hash());
    assert_eq!(decoded.mod_kv, snap1.mod_kv);
    assert_eq!(decoded.authority_kv, snap1.authority_kv);
    assert_eq!(decoded.deferred_mod_events, snap1.deferred_mod_events);

    // Mutating authority-only KV / RNG / deferred events changes authority_hash()
    // while leaving client-visible Snapshot::hash() bit-exact!
    let mut snap2 = snap1.clone();
    snap2.authority_kv[0].rng_counter += 1;
    assert_eq!(snap2.hash(), snap1.hash());
    assert_ne!(snap2.authority_hash(), snap1.authority_hash());

    let mut snap3 = snap1.clone();
    snap3.deferred_mod_events.push(DeferredModEvent {
        emitter_mod_index: 0,
        emitter_priority: 0,
        sequence: 1,
        tick: 0,
        cell: sim::CellId::ROOT,
        actors: [None, None],
        topic: "extra".to_string(),
        payload: vec![9],
    });
    assert_eq!(snap3.hash(), snap1.hash());
    assert_ne!(snap3.authority_hash(), snap1.authority_hash());

    // Over net::codec, client receives all_peers `mod_kv` and `mod_components`
    // and NEVER receives `authority_kv`, `authority_components`, or `deferred_mod_events`.
    let mut delta = Vec::new();
    net::codec::encode(None, &parts, &mut delta);
    let client_parts = net::codec::decode(None, &delta).expect("codec decode");
    assert_eq!(client_parts.hash(), snap1.hash());
    let client_snap = sim::Snapshot::join(&client_parts).expect("join client parts");
    assert_eq!(client_snap.mod_kv, snap1.mod_kv);
    assert_eq!(client_snap.mod_components, snap1.mod_components);
    assert!(client_snap.authority_kv.is_empty());
    assert!(client_snap.authority_components.is_empty());
    assert!(client_snap.deferred_mod_events.is_empty());

    // Save::encode_without_authority strips all authority-only mod surfaces.
    let save = Save {
        hz: TickRate::default().hz(),
        level: level.id(),
        snapshot: snap1.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let peer_copy = Save::decode(&save.encode_without_authority()).expect("decode peer copy");
    assert_eq!(peer_copy.snapshot.mod_kv, snap1.mod_kv);
    assert!(peer_copy.snapshot.authority_kv.is_empty());
    assert!(peer_copy.snapshot.authority_components.is_empty());
    assert!(peer_copy.snapshot.deferred_mod_events.is_empty());
}

#[test]
fn save_lifecycle_fit_strict_downgrade_legacy_and_dormant_kv() {
    approved_tests::init_stage_plugins();
    let rules = Arc::new(rules::RuleBook::defaults());

    // Create save with Mod A (v1.2.1, schema 2) and Mod B (v1.0.0, schema 1).
    let mods_v2 = Arc::new(TestProfileMods {
        digest: [3; 32],
        components: vec![
            comp_desc("mod_a", 0, 0, "comp_a", ComponentSync::AuthorityOnly),
            comp_desc("mod_b", 1, 0, "comp_b", ComponentSync::AllPeers),
        ],
        kv_specs: vec![
            KvNamespaceSpec::default_for("mod_a"),
            KvNamespaceSpec::default_for("mod_b"),
        ],
        mod_records: vec![
            mod_record("mod_a", "1.2.1", 2),
            mod_record("mod_b", "1.0.0", 1),
        ],
        upgrades: Arc::new(Vec::new()),
    });
    let level_v2 = approved_tests::arena().with_mods(Some(mods_v2.clone()));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_v2.clone()).expect("world");
    let player_id = world.snapshot().entities[0].id;
    world
        .run_cold_tx("mod_a", 0, 0, false, |cx| -> Result<(), String> {
            cx.kv_set(KvSync::AuthorityOnly, "progress", KvValue::Int(55))
                .map_err(|e| e.to_string())?;
            cx.comp_set(0, player_id, vec![1, 1, 1, 1])?;
            Ok(())
        })
        .unwrap();
    world
        .run_cold_tx("mod_b", 1, 0, false, |cx| -> Result<(), String> {
            cx.kv_set(
                KvSync::AuthorityOnly,
                "b_secret",
                KvValue::Str("keep_me".into()),
            )
            .map_err(|e| e.to_string())?;
            cx.kv_set(KvSync::AllPeers, "b_hud", KvValue::Int(9))
                .map_err(|e| e.to_string())?;
            cx.comp_set(0, player_id, vec![2, 2, 2, 2])?;
            let _ = cx.rng_u32().map_err(|e| e.to_string())?;
            Ok(())
        })
        .unwrap();

    let save = Save {
        hz: TickRate::default().hz(),
        level: level_v2.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let save_bytes = save.encode();
    let decoded_save = Save::decode(&save_bytes).expect("decode save");
    assert_eq!(decoded_save.mods.len(), 2);

    // 1. Semver patch rollback (1.2.1 -> 1.2.0) with EQUAL schema_version (2 == 2) IS ALLOWED!
    let mods_patch_rollback = Arc::new(TestProfileMods {
        digest: [4; 32],
        components: mods_v2.components.clone(),
        kv_specs: mods_v2.kv_specs.clone(),
        mod_records: vec![
            mod_record("mod_a", "1.2.0", 2),
            mod_record("mod_b", "1.0.0", 1),
        ],
        upgrades: Arc::new(Vec::new()),
    });
    let level_patch = approved_tests::arena().with_mods(Some(mods_patch_rollback));
    assert!(
        decoded_save
            .world_with_policy(
                &level_patch,
                1,
                None,
                Arc::clone(&rules),
                SaveLoadPolicy::Fit
            )
            .is_ok()
    );

    // 2. Schema downgrade (2 -> 1) is REFUSED under BOTH Fit and Strict!
    let mods_downgrade = Arc::new(TestProfileMods {
        digest: [5; 32],
        components: mods_v2.components.clone(),
        kv_specs: mods_v2.kv_specs.clone(),
        mod_records: vec![
            mod_record("mod_a", "1.1.0", 1),
            mod_record("mod_b", "1.0.0", 1),
        ],
        upgrades: Arc::new(Vec::new()),
    });
    let level_downgrade = approved_tests::arena().with_mods(Some(mods_downgrade));
    assert!(matches!(
        decoded_save.world_with_policy(
            &level_downgrade,
            1,
            None,
            Arc::clone(&rules),
            SaveLoadPolicy::Fit
        ),
        Err(SaveLoadError::DowngradeRefused(_))
    ));
    assert!(matches!(
        decoded_save.world_with_policy(
            &level_downgrade,
            1,
            None,
            Arc::clone(&rules),
            SaveLoadPolicy::Strict
        ),
        Err(SaveLoadError::DowngradeRefused(_))
    ));

    // 3. Removing Mod B: Strict refuses; Fit strips Mod B components & all_peers KV,
    //    but keeps Mod B's authority_kv & RNG counter dormant until Mod B returns!
    let mods_only_a = Arc::new(TestProfileMods {
        digest: [6; 32],
        components: vec![comp_desc(
            "mod_a",
            0,
            0,
            "comp_a",
            ComponentSync::AuthorityOnly,
        )],
        kv_specs: vec![KvNamespaceSpec::default_for("mod_a")],
        mod_records: vec![mod_record("mod_a", "1.2.1", 2)],
        upgrades: Arc::new(Vec::new()),
    });
    let level_only_a = approved_tests::arena().with_mods(Some(mods_only_a));
    assert!(matches!(
        decoded_save.world_with_policy(
            &level_only_a,
            1,
            None,
            Arc::clone(&rules),
            SaveLoadPolicy::Strict
        ),
        Err(SaveLoadError::StrictPolicyRefused(_))
    ));
    let mut loaded_only_a = decoded_save
        .world_with_policy(
            &level_only_a,
            1,
            None,
            Arc::clone(&rules),
            SaveLoadPolicy::Fit,
        )
        .expect("Fit load with Mod B removed");
    assert!(
        loaded_only_a
            .components_gone()
            .iter()
            .any(|g| g.contains("mod_b") && g.contains("comp_b")),
        "expected mod_b/comp_b in components_gone: {:?}",
        loaded_only_a.components_gone()
    );
    // Mod B's all_peers KV is not broadcast, while its authority_kv + RNG stay dormant!
    assert_eq!(
        loaded_only_a
            .mod_kv()
            .get("mod_b", KvSync::AllPeers, "b_hud"),
        None
    );
    assert_eq!(
        loaded_only_a
            .mod_kv()
            .get("mod_b", KvSync::AuthorityOnly, "b_secret"),
        Some(&KvValue::Str("keep_me".into()))
    );
    assert_eq!(loaded_only_a.mod_kv().rng_counter("mod_b"), 1);

    // Save without Mod B, then reload with Mod B re-enabled -> dormant KV is back!
    let save_without_b = Save {
        hz: TickRate::default().hz(),
        level: level_only_a.id(),
        snapshot: loaded_only_a.snapshot(),
        script: loaded_only_a.script_state().clone(),
        stances: loaded_only_a.stance_ids(),
        power_labels: loaded_only_a.power_labels(),
        feat_labels: loaded_only_a.feat_labels(),
        mods: loaded_only_a.saved_mods(),
    };
    let reloaded_with_b = save_without_b
        .world_with_policy(&level_v2, 1, None, Arc::clone(&rules), SaveLoadPolicy::Fit)
        .expect("re-enable Mod B");
    assert_eq!(
        reloaded_with_b
            .mod_kv()
            .get("mod_b", KvSync::AuthorityOnly, "b_secret"),
        Some(&KvValue::Str("keep_me".into()))
    );
    assert_eq!(reloaded_with_b.mod_kv().rng_counter("mod_b"), 1);

    // 4. Pre-Phase-4 save (Save::mods empty) passes LEGACY (u32::MAX) for Mod A
    //    (which has existing data in the save) and 0 for Mod C (absent from the save),
    //    executed strictly in ascending sim_mod_index order BEFORE fit_components().
    let mut legacy_save = decoded_save.clone();
    legacy_save.mods.clear();
    let order_log: UpgradeOrderLog = Arc::new(Mutex::new(Vec::new()));
    let log_a = Arc::clone(&order_log);
    let log_c = Arc::clone(&order_log);
    let mods_upgrade = Arc::new(TestProfileMods {
        digest: [7; 32],
        components: vec![
            comp_desc("mod_a", 0, 0, "comp_a", ComponentSync::AuthorityOnly),
            comp_desc("mod_c", 1, 0, "comp_c", ComponentSync::AuthorityOnly),
        ],
        kv_specs: vec![
            KvNamespaceSpec::default_for("mod_a"),
            KvNamespaceSpec::default_for("mod_c"),
        ],
        mod_records: vec![
            mod_record("mod_a", "2.0.0", 3),
            mod_record("mod_c", "1.0.0", 1),
        ],
        upgrades: Arc::new(vec![
            (
                0,
                "mod_a".to_string(),
                Arc::new(move |from: u32, to: u32, cx: &mut ColdCx<'_>| {
                    let row = cx.comp_get(0, player_id).map(<[u8]>::to_vec);
                    log_a.lock().unwrap().push(("mod_a".into(), from, to, row));
                    cx.kv_set(
                        KvSync::AuthorityOnly,
                        "upgraded_to",
                        KvValue::Int(i64::from(to)),
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(())
                }),
            ),
            (
                1,
                "mod_c".to_string(),
                Arc::new(move |from: u32, to: u32, cx: &mut ColdCx<'_>| {
                    log_c.lock().unwrap().push(("mod_c".into(), from, to, None));
                    cx.kv_set(KvSync::AuthorityOnly, "init", KvValue::Bool(true))
                        .map_err(|e| e.to_string())?;
                    Ok(())
                }),
            ),
        ]),
    });
    let level_upgrade = approved_tests::arena().with_mods(Some(mods_upgrade));
    let upgraded_world = legacy_save
        .world_with_policy(
            &level_upgrade,
            1,
            None,
            Arc::clone(&rules),
            SaveLoadPolicy::Fit,
        )
        .expect("upgrade legacy save");
    let recorded = order_log.lock().unwrap().clone();
    assert_eq!(recorded.len(), 2);
    assert_eq!(
        recorded[0],
        (
            "mod_a".into(),
            LEGACY_SCHEMA_VERSION,
            3,
            Some(vec![1, 1, 1, 1])
        )
    );
    assert_eq!(recorded[1], ("mod_c".into(), 0, 1, None));
    assert_eq!(
        upgraded_world
            .mod_kv()
            .get("mod_a", KvSync::AuthorityOnly, "upgraded_to"),
        Some(&KvValue::Int(3))
    );
    assert_eq!(
        upgraded_world
            .mod_kv()
            .get("mod_c", KvSync::AuthorityOnly, "init"),
        Some(&KvValue::Bool(true))
    );
}

#[test]
fn mandatory_pre_strip_backup_and_abort_on_failure() {
    approved_tests::init_stage_plugins();
    let dir = std::env::temp_dir().join(format!("kjk-pr43-backup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let saves_root = dir.join("saves");
    let backups_root = dir.join("save-backups");
    std::fs::create_dir_all(&saves_root).unwrap();

    let mods = Arc::new(TestProfileMods {
        digest: [8; 32],
        components: vec![comp_desc("mod_x", 0, 0, "cx", ComponentSync::AuthorityOnly)],
        kv_specs: vec![KvNamespaceSpec::default_for("mod_x")],
        mod_records: vec![mod_record("mod_x", "1.0.0", 1)],
        upgrades: Arc::new(Vec::new()),
    });
    let level_with_x = approved_tests::arena().with_mods(Some(mods));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_with_x.clone()).unwrap();
    let player_id = world.snapshot().entities[0].id;
    world
        .run_cold_tx("mod_x", 0, 0, false, |cx| {
            cx.comp_set(0, player_id, vec![7, 7, 7, 7])
        })
        .unwrap();

    let save = Save {
        hz: TickRate::default().hz(),
        level: level_with_x.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let meta = saves::Meta {
        name: "Modded Save".into(),
        module: "arena".into(),
        area: "Arena".into(),
        saved: 1_700_000_000,
        seats: 1,
        mods: save
            .mods
            .iter()
            .map(saves::SavedModMeta::from_record)
            .collect(),
        ..saves::Meta::default()
    };
    let save_id = saves::write_encoded(&saves_root, Some("0001"), &save.encode(), &meta, None)
        .expect("write save");

    let rules = Arc::new(rules::RuleBook::defaults());
    let vanilla_level = approved_tests::arena();

    // 1. If backup destination cannot be created (e.g., blocked by a regular file),
    //    load_for_level MUST abort and never load or strip!
    let blocked_backups = dir.join("not-a-directory");
    std::fs::write(&blocked_backups, b"blocker").unwrap();
    let err = saves::load_for_level(
        &saves_root,
        &blocked_backups,
        &save_id,
        &vanilla_level,
        1,
        None,
        Arc::clone(&rules),
        SaveLoadPolicy::Fit,
    )
    .err()
    .expect("load must abort when mandatory pre-strip backup fails");
    assert!(
        err.to_string()
            .contains("mandatory pre-strip backup failed"),
        "unexpected error: {err}"
    );

    // 2. With a valid backups directory, load_for_level creates
    //    `save-backups/mod-strip-0001-<YYYYMMDD>-1/` with exact save bytes!
    let (loaded_world, loaded_meta, backup_path) = saves::load_for_level(
        &saves_root,
        &backups_root,
        &save_id,
        &vanilla_level,
        1,
        None,
        Arc::clone(&rules),
        SaveLoadPolicy::Fit,
    )
    .expect("load with backup");
    let backup = backup_path.expect("removed mod must trigger backup");
    let folder_name = backup.file_name().unwrap().to_string_lossy();
    assert!(
        folder_name.starts_with("mod-strip-0001-") && folder_name.ends_with("-1"),
        "unexpected backup folder name: {folder_name}"
    );
    assert_eq!(
        std::fs::read(backup.join("save.kjkv")).unwrap(),
        std::fs::read(saves_root.join("0001/save.kjkv")).unwrap()
    );
    assert_eq!(loaded_meta.mods.len(), 1);
    assert_eq!(loaded_meta.mods[0].id, "mod_x");
    assert!(
        loaded_world
            .components_gone()
            .iter()
            .any(|g| g.contains("mod_x") && g.contains("cx"))
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifest_schema_version_and_kv_parsing() {
    approved_tests::init_stage_plugins();
    let ok = r#"
[mod]
id = "bounty-board"
name = "Bounty Board"
version = "1.0.0"
schema_version = 2
game = "k1"
tier = 1
engine_api = "0.1"

[capabilities]
kv = true

[kv]
max_bytes = 16384
max_keys = 128
all_peers_max_bytes = 512
exported_prefixes = ["public."]
"#;
    let m = record::ModManifest::from_toml(ok).expect("valid manifest with schema_version & kv");
    assert_eq!(m.schema_version, 2);
    assert!(m.capabilities.kv);
    let kv = m.kv.as_ref().expect("kv spec");
    assert_eq!(kv.max_bytes, 16384);
    assert_eq!(kv.max_keys, 128);
    assert_eq!(kv.all_peers_max_bytes, 512);
    assert_eq!(kv.exported_prefixes, vec!["public."]);

    // Missing capabilities.kv = true must be rejected.
    let missing_cap = ok.replace("kv = true", "kv = false");
    assert!(record::ModManifest::from_toml(&missing_cap).is_err());

    // Over-limit all_peers_max_bytes (> 1024) must be rejected.
    let over_ap = ok.replace("all_peers_max_bytes = 512", "all_peers_max_bytes = 2048");
    assert!(record::ModManifest::from_toml(&over_ap).is_err());
}

// Keep unused imports clean if needed.
#[allow(dead_code)]
fn _kv_section_type_check(_: KvSection, _: ComponentSection, _: SimId) {}
