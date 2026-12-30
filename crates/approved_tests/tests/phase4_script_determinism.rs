//! PR 4.6 Tier-2 Cold Event Scripts (`crates/script_host`, `rhai = "=1.27.0"`)
//! security, op-budget, atomic rollback, `bounty-board` sample, and determinism
//! tests.

use std::collections::BTreeMap;
use std::sync::Arc;

use record::{ModManifest, ModSimImpact, SUPPORTED_ENGINE_API, classify_mod_sim_impact};
use script_host::{
    CALL_OPS_BUDGET, ScriptError, ScriptFilter, ScriptHandle, ScriptModule, ScriptRecordTable,
    ScriptRpcBridge, ScriptRpcOutcome, canonical_dynamic_string,
};
use sim::components::ModComponentTables;
use sim::hooks::{HookKey, Hooks};
use sim::kv::{ModKvStore, WorldColdBackend};
use sim::{SimWorld, SnapshotHash, StepReason, TickInput, WorldConfig};
use sim_core::cold_cx::{
    ColdCx, KvNamespaceSpec, KvSync, KvValue, LEGACY_SCHEMA_VERSION, SaveUpgradeHook,
};
use sim_core::events::EventSubscription;

struct StubRpcBridge;

impl ScriptRpcBridge for StubRpcBridge {
    fn service_has(&self, interface: &str) -> bool {
        interface == "kjk.bounty@1"
    }

    fn service_call(
        &self,
        interface: &str,
        method: &str,
        req_payload: &str,
        fuel_budget: u64,
    ) -> ScriptRpcOutcome {
        if interface != "kjk.bounty@1" {
            return ScriptRpcOutcome {
                status: -1,
                payload: String::new(),
                fuel_consumed: 10,
            };
        }
        let cost = 500u64.min(fuel_budget);
        ScriptRpcOutcome {
            status: 0,
            payload: format!("{method}:{req_payload}:ok"),
            fuel_consumed: cost,
        }
    }
}

#[test]
fn sandbox_rejects_hot_hooks_disabled_ops_omitted_packages_and_bombs() {
    approved_tests::init_stage_plugins();
    // 1. Forbidden hot hooks rejected at load time via `AST::iter_functions()`.
    for forbidden in ["on_tick", "on_update", "on_damage", "kjk_move_tick"] {
        let src = format!("fn {forbidden}(ctx) {{ 1 }}");
        let err = ScriptModule::load("evil", &src, ScriptFilter::default())
            .err()
            .expect("forbidden hot hook must be rejected");
        assert!(
            matches!(err, ScriptError::ForbiddenHook { .. }),
            "expected ForbiddenHook for {forbidden}, got {err:?}"
        );
    }

    // 2. Disabled `**` operator rejected at compile time.
    let err = ScriptModule::load(
        "pow-mod",
        "fn on_trigger(ctx) { 2 ** 10 }",
        ScriptFilter::default(),
    )
    .err()
    .expect("`**` operator must be disabled");
    assert!(matches!(err, ScriptError::Compile(_)), "got {err:?}");

    // 3. Omitted packages (`BasicTimePackage`, `BasicBlobPackage`, `BasicMathPackage`)
    // fail cleanly when called at runtime.
    let mut kv = ModKvStore::new(42, vec![KvNamespaceSpec::default_for("probe")]);
    let mut deferred = Vec::new();
    let mut notices = Vec::new();
    let mut components = ModComponentTables::new(Vec::new());

    for (name, body) in [
        ("time", "timestamp()"),
        ("blob", "blob(8)"),
        ("std_sin", "sin(1.0)"),
    ] {
        let src = format!("fn on_trigger(ctx) {{ {body} }}");
        let module = ScriptModule::load("probe", &src, ScriptFilter::default())
            .expect("parses as function call");
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut deferred,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("probe", 0, 0, false, &mut backend);
        let res = module.on_trigger("t1", 1, &mut cx, None);
        assert!(res.is_err(), "omitted package call `{name}` must fail");
    }

    // 4. Infinite loop halts deterministically under `CALL_OPS_BUDGET = 25_000`.
    let loop_mod = ScriptModule::load(
        "probe",
        "fn on_trigger(ctx) { let i = 0; while true { i += 1; } }",
        ScriptFilter::default(),
    )
    .expect("compiles");
    {
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut deferred,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("probe", 0, 0, false, &mut backend);
        let err = loop_mod
            .on_trigger("t1", 1, &mut cx, None)
            .expect_err("infinite loop must halt");
        assert!(err.to_string().contains("op budget"), "got {err}");
        assert!(loop_mod.last_ops_used() > CALL_OPS_BUDGET);
    }

    // 5. String exponential growth OOM bomb halts under `MAX_STRING_SIZE = 1024`.
    let oom_mod = ScriptModule::load(
        "probe",
        r#"fn on_trigger(ctx) { let s = "aaaaaaaa"; for i in 0..20 { s = s + s; } s }"#,
        ScriptFilter::default(),
    )
    .expect("compiles");
    {
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut deferred,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("probe", 0, 0, false, &mut backend);
        let err = oom_mod
            .on_trigger("t1", 1, &mut cx, None)
            .expect_err("string bomb must be rejected");
        assert!(matches!(err, ScriptError::Runtime { .. }), "got {err:?}");
    }
}

#[test]
fn shared_on_progress_budget_persists_across_nested_calls() {
    approved_tests::init_stage_plugins();
    let src = r#"
        fn burn_half() {
            let acc = 0;
            for i in 0..4000 {
                acc += i;
            }
            acc
        }
    "#;
    let module = ScriptModule::load("budget-mod", src, ScriptFilter::default()).expect("loads");
    let mut kv = ModKvStore::new(7, vec![KvNamespaceSpec::default_for("budget-mod")]);
    let mut deferred = Vec::new();
    let mut notices = Vec::new();
    let mut components = ModComponentTables::new(Vec::new());
    let mut backend = WorldColdBackend {
        kv: &mut kv,
        components: &mut components,
        events: &mut deferred,
        notices: &mut notices,
    };
    let mut cx = ColdCx::new("budget-mod", 0, 0, false, &mut backend);

    let first = module
        .call_hook("burn_half", (), &mut cx, None)
        .expect("first half fits inside 25,000 ops");
    assert_eq!(first.as_int().expect("i64"), 7_998_000);
    let ops_after_first = module.last_ops_used();
    assert!(
        ops_after_first > 8_000 && ops_after_first < CALL_OPS_BUDGET,
        "expected 8k..25k ops, got {ops_after_first}"
    );

    // Calling again WITHOUT resetting the shared `on_progress` counter must
    // exceed `CALL_OPS_BUDGET` even though each call alone fits!
    let mut hit_limit = false;
    for _ in 0..4 {
        if module
            .call_hook_accumulating("burn_half", (), &mut cx, None)
            .is_err()
        {
            hit_limit = true;
            break;
        }
    }
    assert!(
        hit_limit,
        "shared on_progress counter must enforce CALL_OPS_BUDGET across accumulated calls"
    );
}

#[test]
fn cold_cx_atomic_rollback_on_script_fault_and_read_only_dialog_cond() {
    approved_tests::init_stage_plugins();
    let src = r#"
        fn on_trigger(ctx) {
            kv_set("dirty_key", 999);
            kv_set_synced("synced_dirty", "should_rollback");
            let _r = rng_u32();
            emit_event("dirty.topic", "payload");
            emit_notice(7, "notice");
            throw "boom";
        }

        fn on_dialog_cond(ctx) {
            kv_set("illegal", 1);
            true
        }
    "#;
    let module = ScriptModule::load("rollback-mod", src, ScriptFilter::default()).expect("loads");
    let mut kv = ModKvStore::new(123, vec![KvNamespaceSpec::default_for("rollback-mod")]);
    kv.set(
        "rollback-mod",
        KvSync::AuthorityOnly,
        "seed_key",
        KvValue::Int(10),
    )
    .expect("seed");
    let mut deferred = Vec::new();
    let mut notices = Vec::new();
    let mut components = ModComponentTables::new(Vec::new());

    // 1. Fault during `on_trigger` rolls back every KV/RNG/event/notice write.
    {
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut deferred,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("rollback-mod", 0, 0, false, &mut backend);
        let res = module.on_trigger("trap", 1, &mut cx, None);
        assert!(res.is_err(), "throwing script must return Err");
        cx.rollback();
    }
    assert_eq!(
        kv.get("rollback-mod", KvSync::AuthorityOnly, "seed_key"),
        Some(&KvValue::Int(10))
    );
    assert_eq!(
        kv.get("rollback-mod", KvSync::AuthorityOnly, "dirty_key"),
        None,
        "KV mutation must roll back on fault"
    );
    assert_eq!(
        kv.get("rollback-mod", KvSync::AllPeers, "synced_dirty"),
        None,
        "synced KV mutation must roll back on fault"
    );
    assert_eq!(
        kv.rng_counter("rollback-mod"),
        0,
        "RNG counter must roll back"
    );
    assert!(deferred.is_empty(), "emitted event must roll back");
    assert!(notices.is_empty(), "emitted notice must roll back");

    // 2. `on_dialog_cond` requires read-only ColdCx and rejects mutations.
    {
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut deferred,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("rollback-mod", 0, 0, true, &mut backend);
        let res = module.on_dialog_cond("check", 1, &mut cx, None);
        assert!(
            res.is_err(),
            "mutation in read-only on_dialog_cond must fail"
        );
    }
    assert_eq!(
        kv.get("rollback-mod", KvSync::AuthorityOnly, "illegal"),
        None
    );
}

#[test]
fn rpc_bridge_and_record_get_work_and_charge_ops() {
    approved_tests::init_stage_plugins();
    let src = r#"
        fn on_trigger(ctx) {
            let has = service_has("kjk.bounty@1");
            let resp = service_call("kjk.bounty@1", "quote", ctx.trigger);
            let rec = record_get("kjk.bounty@1", "quest", "taris_01");
            kv_set("rpc.has", has);
            kv_set("rpc.resp", resp);
            kv_set("rpc.rec", rec);
        }
    "#;
    let mut records: ScriptRecordTable = BTreeMap::new();
    records.insert(
        (
            "kjk.bounty@1".to_string(),
            "quest".to_string(),
            "taris_01".to_string(),
        ),
        "reward=750".to_string(),
    );
    let module = ScriptModule::load("rpc-client", src, ScriptFilter::default())
        .expect("loads")
        .with_records(Arc::new(records));

    let mut kv = ModKvStore::new(99, vec![KvNamespaceSpec::default_for("rpc-client")]);
    let mut deferred = Vec::new();
    let mut notices = Vec::new();
    let mut components = ModComponentTables::new(Vec::new());
    let rpc = StubRpcBridge;
    {
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut deferred,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("rpc-client", 0, 0, false, &mut backend);
        module
            .on_trigger("taris_board", 1, &mut cx, Some(&rpc))
            .expect("rpc call succeeds");
        cx.commit();
    }
    assert_eq!(
        kv.get("rpc-client", KvSync::AuthorityOnly, "rpc.has"),
        Some(&KvValue::Bool(true))
    );
    assert_eq!(
        kv.get("rpc-client", KvSync::AuthorityOnly, "rpc.resp"),
        Some(&KvValue::Str("quote:taris_board:ok".to_string()))
    );
    assert_eq!(
        kv.get("rpc-client", KvSync::AuthorityOnly, "rpc.rec"),
        Some(&KvValue::Str("reward=750".to_string()))
    );
    assert!(module.last_ops_used() >= 50);
}

#[test]
fn bounty_board_sample_end_to_end_and_deterministic_digest() {
    approved_tests::init_stage_plugins();
    assert_eq!(SUPPORTED_ENGINE_API, "0.4");

    let mod_dir = approved_tests::workspace().join("samples/mods/bounty-board");
    let manifest =
        ModManifest::from_file(&mod_dir.join("mod.toml")).expect("bounty-board mod.toml");
    assert_eq!(manifest.id, "bounty-board");
    assert_eq!(manifest.engine_api, "0.2");
    assert_eq!(manifest.tier, 2);
    assert_eq!(manifest.schema_version, 2);
    assert!(manifest.redistributable);
    assert!(manifest.capabilities.scripts);
    assert!(manifest.capabilities.kv);
    assert_eq!(
        classify_mod_sim_impact(&manifest, &mod_dir, None),
        ModSimImpact::SimAffecting
    );

    let scripts_sec = manifest.scripts.as_ref().expect("[scripts] section");
    let source = std::fs::read_to_string(mod_dir.join(&scripts_sec.entry)).expect("read .rhai");
    let filter = ScriptFilter {
        topics: scripts_sec.topics.clone(),
        modules: scripts_sec.modules.clone(),
        triggers: scripts_sec.triggers.clone(),
        items: scripts_sec.items.clone(),
        entities: scripts_sec.entities.clone(),
        quests: scripts_sec.quests.clone(),
    };

    let run_once = || -> (SnapshotHash, SnapshotHash, String) {
        let module = ScriptHandle::new(
            ScriptModule::load(&manifest.id, &source, filter.clone()).expect("load bounty-board"),
        );
        // Frozen top-level constants must remain in pooled Scope.
        assert_eq!(module.init_const_count(), 3);

        let kv_spec = manifest.kv.as_ref().expect("[kv]");
        let mut hooks = Hooks {
            kv_specs: vec![KvNamespaceSpec {
                mod_id: manifest.id.clone(),
                max_bytes: kv_spec.max_bytes,
                max_keys: kv_spec.max_keys,
                all_peers_max_bytes: kv_spec.all_peers_max_bytes,
                exported_prefixes: kv_spec.exported_prefixes.clone(),
                schema_version: manifest.schema_version,
            }],
            ..Hooks::default()
        };
        hooks.event_hooks.push(EventSubscription {
            key: HookKey {
                priority: scripts_sec.priority,
                mod_index: 0,
                entry: 0,
            },
            mod_id: manifest.id.clone(),
            topic_filter: "bounty.*".to_string(),
            hook: Box::new(module.clone()),
        });

        let mut world =
            SimWorld::new(WorldConfig::one_seat(), approved_tests::arena()).expect("create world");
        world.set_hooks(hooks);

        // Seed a legacy key to exercise `on_save_upgrade` (LEGACY -> 2).
        world
            .mod_kv_mut()
            .set(
                &manifest.id,
                KvSync::AuthorityOnly,
                "legacy_bounties",
                KvValue::Int(2),
            )
            .expect("seed legacy");

        // 1. SaveUpgradeHook + cold lifecycle hooks executed over `WorldColdBackend`.
        let mut emitted_events = Vec::new();
        let mut emitted_notices = Vec::new();
        let mut components = ModComponentTables::new(Vec::new());
        {
            let mut backend = WorldColdBackend {
                kv: world.mod_kv_mut(),
                components: &mut components,
                events: &mut emitted_events,
                notices: &mut emitted_notices,
            };
            let mut cx = ColdCx::new(&manifest.id, 0, scripts_sec.priority, false, &mut backend);
            module
                .on_save_upgrade(LEGACY_SCHEMA_VERSION, 2, &mut cx)
                .expect("save upgrade succeeds");
            module
                .on_module_enter("taris_lower", &mut cx, None)
                .expect("module enter succeeds");
            // Static filter skips `unrelated_droid` without running Rhai.
            module
                .on_entity_death("unrelated_droid", 77, 1, &mut cx, None)
                .expect("filtered entity skipped");
            module
                .on_entity_death("bounty_target_taris", 88, 1, &mut cx, None)
                .expect("matching bounty target processed");
            module
                .on_quest_stage("bounty_taris_01", 20, &mut cx, None)
                .expect("quest stage processed");
            cx.commit();
        }
        assert_eq!(emitted_events.len(), 1);
        assert_eq!(emitted_events[0].topic, "bounty.claimed");
        assert_eq!(emitted_notices.len(), 1);

        // Queue the emitted event on `SimWorld` so `Stage::ModEvents` drains it
        // back into `bounty_board.rhai::on_event` on tick 1!
        for ev in emitted_events {
            world.deferred_mod_events_mut().push(ev);
        }

        // 2. Read-only dialog condition returns true now that 3 bounties are completed.
        {
            let mut dummy_events = Vec::new();
            let mut dummy_notices = Vec::new();
            let mut backend = WorldColdBackend {
                kv: world.mod_kv_mut(),
                components: &mut components,
                events: &mut dummy_events,
                notices: &mut dummy_notices,
            };
            let mut cx = ColdCx::new(&manifest.id, 0, scripts_sec.priority, true, &mut backend);
            let cond_ok = module
                .on_dialog_cond("has_bounty", 1, &mut cx, None)
                .expect("dialog cond succeeds");
            assert!(cond_ok);
            cx.commit();
        }
        assert_eq!(
            world
                .mod_kv()
                .get(&manifest.id, KvSync::AllPeers, "bounty.public.completed"),
            Some(&KvValue::Int(3))
        );

        // 3. Advance 1 tick so `Stage::ModEvents` delivers `bounty.claimed` -> `on_event`!
        let snap = sim::step(
            &mut world,
            1,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
        assert_eq!(
            world
                .mod_kv()
                .get(&manifest.id, KvSync::AuthorityOnly, "events.seen"),
            Some(&KvValue::Int(1))
        );
        assert_eq!(
            world
                .mod_kv()
                .get(&manifest.id, KvSync::AuthorityOnly, "events.last_topic"),
            Some(&KvValue::Str("bounty.claimed".to_string()))
        );

        // 4. Portable deterministic math corpus digest.
        let math_mod = ScriptModule::load(
            "math-corpus",
            r#"
            fn eval_corpus() {
                let out = [];
                for deg in [-180.0, -45.0, -0.0, 0.0, 30.0, 45.0, 90.0, 135.0, 360.0] {
                    out.push(sin_deg(deg));
                    out.push(cos_deg(deg));
                }
                out.push(atan2_deg(1.0, 1.0));
                out.push(atan2_deg(-1.0, 0.0));
                out.push(canon_f32(-0.0));
                out.push(sqrt_f(2.0));
                out.push(floor_i(3.9));
                out.push(round_i(2.5));
                out
            }
            "#,
            ScriptFilter::default(),
        )
        .expect("math corpus compiles");
        let math_val = {
            let mut dummy_events = Vec::new();
            let mut dummy_notices = Vec::new();
            let mut backend = WorldColdBackend {
                kv: world.mod_kv_mut(),
                components: &mut components,
                events: &mut dummy_events,
                notices: &mut dummy_notices,
            };
            let mut cx = ColdCx::new(&manifest.id, 0, 0, true, &mut backend);
            let v = math_mod
                .call_hook("eval_corpus", (), &mut cx, None)
                .expect("math corpus runs");
            cx.commit();
            v
        };
        let corpus_text = canonical_dynamic_string(&math_val);
        let corpus_digest = blake3::hash(corpus_text.as_bytes()).to_hex().to_string();

        (snap.hash(), snap.authority_hash(), corpus_digest)
    };

    let (h1, a1, c1) = run_once();
    let (h2, a2, c2) = run_once();
    assert_eq!(h1, h2, "Snapshot::hash() must be bit-identical across runs");
    assert_eq!(
        a1, a2,
        "Snapshot::authority_hash() must be bit-identical across runs"
    );
    assert_eq!(
        c1, c2,
        "portable trig/math corpus digest must be bit-identical"
    );

    if let Ok(path) = std::env::var("KJK_SCRIPT_DIGESTS") {
        let report = format!("snapshot {h1:?}\nauthority {a1:?}\nmath_corpus {c1}\n");
        std::fs::write(&path, report).expect("write KJK_SCRIPT_DIGESTS");
    }
}

#[test]
fn seam6_rhai_binary_event_payload_lossless_and_utf8_guarded() {
    approved_tests::init_stage_plugins();
    use sim_core::cold_cx::{DeferredModEvent, MAX_EVENT_PAYLOAD_BYTES};
    use sim_core::events::EventHook;

    let src = r#"
        fn on_event(ctx) {
            kv_set("evt.utf8", ctx.payload_utf8);
            kv_set("evt.text_len", ctx.payload.len());
            if ctx.payload.len() <= 200 {
                kv_set("evt.text", ctx.payload);
            } else {
                kv_set("evt.text", ctx.payload.sub_string(0, 16));
            }
            kv_set("evt.len", ctx.payload_bytes.len());
            kv_set("evt.b0", ctx.payload_bytes[0]);
            kv_set("evt.b1", ctx.payload_bytes[1]);
            kv_set("evt.blast", ctx.payload_bytes[ctx.payload_bytes.len() - 1]);
        }
    "#;
    let module = ScriptModule::load("bin-evt-mod", src, ScriptFilter::default()).expect("loads");
    let mut kv = ModKvStore::new(7, vec![KvNamespaceSpec::default_for("bin-evt-mod")]);
    let mut deferred = Vec::new();
    let mut notices = Vec::new();
    let mut components = ModComponentTables::new(Vec::new());

    // 1. Worst-case 512-byte non-UTF-8 binary payload (every 0xFF expands to
    // 3-byte U+FFFD = 1,536 B > MAX_STRING_SIZE = 1,024 if untruncated!).
    let mut bin_payload = vec![0xFFu8; MAX_EVENT_PAYLOAD_BYTES];
    bin_payload[1] = 0x00;
    bin_payload[MAX_EVENT_PAYLOAD_BYTES - 1] = 0xAB;
    let bin_evt = DeferredModEvent {
        topic: "bin.packet".into(),
        payload: bin_payload,
        emitter_mod_index: 2,
        emitter_priority: 0,
        sequence: 11,
        tick: 100,
        cell: sim::CellId(3),
        actors: [Some(sim::SimId(7)), None],
    };
    {
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut deferred,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("bin-evt-mod", 0, 0, false, &mut backend);
        module
            .on_event(&bin_evt, 0, &mut cx)
            .expect("512-byte invalid UTF-8 payload must NOT fail MAX_STRING_SIZE");
        cx.commit();
    }
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.utf8"),
        Some(&KvValue::Bool(false))
    );
    match kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.text_len") {
        Some(&KvValue::Int(n)) => {
            assert!(
                n > 0 && n <= 960,
                "lossy payload length must stay bounded under MAX_STRING_SIZE (got {n})"
            );
        }
        other => panic!("expected KvValue::Int for evt.text_len, got {other:?}"),
    }
    match kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.text") {
        Some(KvValue::Str(s)) => {
            assert!(!s.is_empty(), "lossy payload prefix must remain readable");
        }
        other => panic!("expected KvValue::Str, got {other:?}"),
    }
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.len"),
        Some(&KvValue::Int(MAX_EVENT_PAYLOAD_BYTES as i64))
    );
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.b0"),
        Some(&KvValue::Int(0xFF))
    );
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.b1"),
        Some(&KvValue::Int(0x00))
    );
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.blast"),
        Some(&KvValue::Int(0xAB))
    );

    // 2. cp1252-like accented text preserves readable lossy text AND exact bytes (`Medium #9`).
    let cp1252_evt = DeferredModEvent {
        topic: "tlk.line".into(),
        payload: b"Caf\xE9".to_vec(),
        emitter_mod_index: 2,
        emitter_priority: 0,
        sequence: 12,
        tick: 101,
        cell: sim::CellId(0),
        actors: [None, None],
    };
    {
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut deferred,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("bin-evt-mod", 0, 0, false, &mut backend);
        module
            .on_event(&cp1252_evt, 0, &mut cx)
            .expect("cp1252 lossy payload succeeds");
        cx.commit();
    }
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.utf8"),
        Some(&KvValue::Bool(false))
    );
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.text"),
        Some(&KvValue::Str("Caf\u{FFFD}".to_string()))
    );
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.blast"),
        Some(&KvValue::Int(0xE9))
    );

    // 3. Valid UTF-8 payload keeps `ctx.payload` exact AND populates `payload_bytes`.
    let utf8_evt = DeferredModEvent {
        topic: "text.packet".into(),
        payload: b"hello".to_vec(),
        emitter_mod_index: 2,
        emitter_priority: 0,
        sequence: 13,
        tick: 102,
        cell: sim::CellId(0),
        actors: [None, None],
    };
    {
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut deferred,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("bin-evt-mod", 0, 0, false, &mut backend);
        module
            .on_event(&utf8_evt, 0, &mut cx)
            .expect("UTF-8 event succeeds");
        cx.commit();
    }
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.utf8"),
        Some(&KvValue::Bool(true))
    );
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.text"),
        Some(&KvValue::Str("hello".to_string()))
    );
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.len"),
        Some(&KvValue::Int(5))
    );
    assert_eq!(
        kv.get("bin-evt-mod", KvSync::AuthorityOnly, "evt.b0"),
        Some(&KvValue::Int(i64::from(b'h')))
    );
}
