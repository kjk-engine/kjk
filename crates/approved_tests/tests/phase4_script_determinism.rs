//! PR 4.6 Tier-2 Cold Event Scripts (`crates/script_host`, `rhai = "=1.27.0"`)
//! security, op-budget, atomic rollback, `bounty-board` sample, and determinism
//! tests.

use std::collections::BTreeMap;
use std::sync::Arc;

use record::{ModManifest, ModSimImpact, SUPPORTED_ENGINE_API, classify_mod_sim_impact};
use script_host::{
    CALL_OPS_BUDGET, EVENT_OPS_BUDGET, ScriptCaps, ScriptError, ScriptFilter, ScriptHandle,
    ScriptModule, ScriptRecordTable, ScriptRpcBridge, ScriptRpcOutcome, canonical_dynamic_string,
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

    // 4. Infinite loop halts deterministically under `EVENT_OPS_BUDGET = 5_000`.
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
        assert!(loop_mod.last_ops_used() > EVENT_OPS_BUDGET);
        assert_eq!(loop_mod.last_ops_limit(), EVENT_OPS_BUDGET);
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
    let module = ScriptModule::load_with_caps(
        "rollback-mod",
        src,
        ScriptFilter::default(),
        ScriptCaps {
            kv: true,
            interop: true,
            ..ScriptCaps::NONE
        },
    )
    .expect("loads");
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
        let res = module.on_dialog_cond("check", [1, 2], &mut cx, None);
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
    let module = ScriptModule::load_with_caps(
        "rpc-client",
        src,
        ScriptFilter::default(),
        ScriptCaps {
            kv: true,
            interop: true,
            ..ScriptCaps::NONE
        },
    )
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

    let caps = ScriptCaps::from_interfaces(&manifest.requires_interfaces, manifest.capabilities.kv);
    let run_once = || -> (SnapshotHash, SnapshotHash, String) {
        let module = ScriptHandle::new(
            ScriptModule::load_with_caps(&manifest.id, &source, filter.clone(), caps)
                .expect("load bounty-board"),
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
                .on_dialog_cond("has_bounty", [1, 2], &mut cx, None)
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
    let module = ScriptModule::load_with_caps(
        "bin-evt-mod",
        src,
        ScriptFilter::default(),
        ScriptCaps {
            kv: true,
            ..ScriptCaps::NONE
        },
    )
    .expect("loads");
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

#[test]
fn tier2_script_enforces_required_interface_capabilities() {
    approved_tests::init_stage_plugins();
    let mut kv = ModKvStore::new(5, vec![KvNamespaceSpec::default_for("unprivileged")]);
    let mut deferred = Vec::new();
    let mut notices = Vec::new();
    let mut components = ModComponentTables::new(Vec::new());

    let src = r#"
        fn try_trade() { request_trade(1, 1, [#{ to: 1, credits: 10 }]); }
        fn try_hull() { change_craft_hull(1, -25); }
        fn try_object() { create_object(#{ object: "salvage:object/cargo", near: 1 }); }
        fn try_table() { table_set("rows", 1, "abc"); }
        fn try_world() { spawn_encounter("ambush", 1); }
        fn try_interop() { emit_event("x.y", "payload"); }
    "#;
    // Legacy `kv = true` without `[requires].interfaces` grants KV only, not tables/economy/world/vehicle/space/interop.
    let caps = ScriptCaps::from_interfaces(&[] as &[&str], true);
    let module = ScriptModule::load_with_caps("unprivileged", src, ScriptFilter::default(), caps)
        .expect("loads");

    for (hook, expected_cap) in [
        ("try_trade", "kjk.economy@1"),
        ("try_hull", "kjk.vehicle@1"),
        ("try_object", "kjk.space@1"),
        ("try_table", "kjk.store@1"),
        ("try_world", "kjk.world@1"),
        ("try_interop", "kjk.interop@1"),
    ] {
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut deferred,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("unprivileged", 0, 0, false, &mut backend);
        let Err(err) = module.call_hook(hook, (), &mut cx, None) else {
            panic!("{hook} must be denied without {expected_cap}");
        };
        assert!(
            err.to_string().contains(expected_cap),
            "expected {hook} failure to name {expected_cap}, got {err}"
        );
    }
    assert!(deferred.is_empty());
    assert!(notices.is_empty());
}

mod cap_stub {
    use std::collections::BTreeMap;

    use script_host::{ScriptCaps, ScriptError, ScriptFilter, ScriptModule};
    use sim_core::SimId;
    use sim_core::campaign::{Campaign, ModRequest, Owner, PurseId, Stack, Whereabouts};
    use sim_core::cold_cx::{ColdCx, ColdCxBackend, DeferredModEvent, KvError, KvSync, KvValue};
    use sim_core::hooks::PendingModNotice;

    pub struct StubCampaign;

    impl Campaign for StubCampaign {
        fn money(&self, _: PurseId) -> i64 {
            500
        }
        fn purse_of(&self, who: SimId) -> Owner {
            Owner::Holder(who)
        }
        fn items(&self, _: Owner) -> Vec<Stack> {
            Vec::new()
        }
        fn cost(&self, _: &str) -> Option<u32> {
            Some(100)
        }
        fn find(&self, _: &str, _: u32) -> Option<SimId> {
            None
        }
        fn whereabouts(&self, _: SimId) -> Option<Whereabouts> {
            None
        }
        fn quest(&self, _: &str) -> Option<u32> {
            None
        }
        fn global(&self, _: &str) -> Option<KvValue> {
            None
        }
    }

    #[derive(Default)]
    pub struct StubBackend {
        pub kv: BTreeMap<String, KvValue>,
        pub events: Vec<DeferredModEvent>,
        pub notices: Vec<PendingModNotice>,
        pub requests: Vec<ModRequest>,
        pub campaign: Option<StubCampaign>,
    }

    impl ColdCxBackend for StubBackend {
        fn kv_get(&self, _: &str, _: KvSync, key: &str) -> Option<&KvValue> {
            self.kv.get(key)
        }
        fn kv_get_exported(&self, _: &str, _: KvSync, _: &str) -> Option<&KvValue> {
            None
        }
        fn kv_set(
            &mut self,
            _: &str,
            _: KvSync,
            key: &str,
            val: KvValue,
        ) -> Result<Option<KvValue>, KvError> {
            Ok(self.kv.insert(key.to_string(), val))
        }
        fn kv_remove(&mut self, _: &str, _: KvSync, key: &str) -> Option<KvValue> {
            self.kv.remove(key)
        }
        fn comp_table_index(&self, _: u32, _: u16) -> Option<usize> {
            None
        }
        fn comp_get(&self, _: usize, _: SimId) -> Option<&[u8]> {
            None
        }
        fn comp_set_raw(
            &mut self,
            _: usize,
            _: SimId,
            _: Vec<u8>,
        ) -> Result<Option<Vec<u8>>, String> {
            Err("no components".into())
        }
        fn comp_remove_raw(&mut self, _: usize, _: SimId) -> Option<Vec<u8>> {
            None
        }
        fn rng_counter(&self, _: &str) -> u64 {
            0
        }
        fn rng_set_counter(&mut self, _: &str, _: u64) {}
        fn rng_next_u32(&mut self, _: &str) -> u32 {
            7
        }
        fn push_event(&mut self, event: DeferredModEvent) {
            self.events.push(event);
        }
        fn pop_event(&mut self) {
            self.events.pop();
        }
        fn push_notice(&mut self, notice: PendingModNotice) {
            self.notices.push(notice);
        }
        fn pop_notice(&mut self) {
            self.notices.pop();
        }
        fn campaign(&self) -> Option<&dyn Campaign> {
            self.campaign.as_ref().map(|c| c as &dyn Campaign)
        }
        fn push_request(&mut self, request: ModRequest) -> Result<(), String> {
            self.requests.push(request);
            Ok(())
        }
        fn pop_request(&mut self) {
            self.requests.pop();
        }
    }

    pub fn run_trigger(
        src: &str,
        caps: ScriptCaps,
        backend: &mut StubBackend,
    ) -> Result<(), ScriptError> {
        let module = ScriptModule::load_with_caps("cap-test", src, ScriptFilter::default(), caps)?;
        let mut cx = ColdCx::new("cap-test", 0, 0, false, backend);
        let res = module.on_trigger("t", 1, &mut cx, None);
        if res.is_ok() {
            cx.commit();
        }
        res
    }
}

#[test]
fn from_interfaces_maps_capabilities_and_legacy_kv() {
    let legacy = ScriptCaps::from_interfaces(&[] as &[&str], true);
    assert!(legacy.kv);
    assert!(!legacy.tables);
    assert!(!legacy.interop);
    assert!(!legacy.economy);
    assert!(!legacy.world);
    assert!(!legacy.vehicle);
    assert!(!legacy.space);

    let store = ScriptCaps::from_interfaces(&[mod_abi::interop::STORE_CAPABILITY], false);
    assert!(store.kv);
    assert!(store.tables);
    assert!(!store.interop);

    let all = ScriptCaps::from_interfaces(
        &[
            mod_abi::interop::STORE_CAPABILITY,
            mod_abi::interop::INTEROP_CAPABILITY,
            mod_abi::campaign::ECONOMY_CAPABILITY,
            mod_abi::campaign::WORLD_CAPABILITY,
            mod_abi::vehicle::VEHICLE_CAPABILITY,
            mod_abi::space::SPACE_CAPABILITY,
            mod_abi::faction::FACTION_CAPABILITY,
            mod_abi::interact::INTERACT_CAPABILITY,
            mod_abi::screens::SCREENS_CAPABILITY,
        ],
        false,
    );
    assert_eq!(all, ScriptCaps::ALL);
}

#[test]
fn undeclared_capabilities_are_blocked_with_clear_errors() {
    let cases = [
        (
            "kv_set(\"k\", 1);",
            ScriptCaps::NONE,
            mod_abi::interop::STORE_CAPABILITY,
        ),
        (
            "table_len(\"rows\");",
            ScriptCaps::from_interfaces(&[] as &[&str], true),
            mod_abi::interop::STORE_CAPABILITY,
        ),
        (
            "table_set(\"rows\", 1, \"v\");",
            ScriptCaps::from_interfaces(&[] as &[&str], true),
            mod_abi::interop::STORE_CAPABILITY,
        ),
        (
            "emit_event(\"t\", \"p\");",
            ScriptCaps::NONE,
            mod_abi::interop::INTEROP_CAPABILITY,
        ),
        (
            "service_has(\"other@1\");",
            ScriptCaps::NONE,
            mod_abi::interop::INTEROP_CAPABILITY,
        ),
        (
            "service_call(\"other@1\", \"m\", \"\");",
            ScriptCaps::NONE,
            mod_abi::interop::INTEROP_CAPABILITY,
        ),
        (
            "request_trade(1, 1, [#{ to: 1, credits: 10 }]);",
            ScriptCaps::NONE,
            mod_abi::campaign::ECONOMY_CAPABILITY,
        ),
        (
            "read_purse(\"party\", \"credits\");",
            ScriptCaps::NONE,
            mod_abi::campaign::ECONOMY_CAPABILITY,
        ),
        (
            "adjust_store_stock(2, \"blade\", 1);",
            ScriptCaps::NONE,
            mod_abi::campaign::ECONOMY_CAPABILITY,
        ),
        (
            "advance_campaign_clock(60);",
            ScriptCaps::NONE,
            mod_abi::campaign::WORLD_CAPABILITY,
        ),
        (
            "spawn_encounter(\"ambush\", 1);",
            ScriptCaps::NONE,
            mod_abi::campaign::WORLD_CAPABILITY,
        ),
        (
            "change_craft_hull(1, -50);",
            ScriptCaps::NONE,
            mod_abi::vehicle::VEHICLE_CAPABILITY,
        ),
        (
            "create_craft(#{ vehicle: \"v\", near: 1 });",
            ScriptCaps::NONE,
            mod_abi::vehicle::VEHICLE_CAPABILITY,
        ),
        (
            "create_object(#{ object: \"o\", near: 1 });",
            ScriptCaps::NONE,
            mod_abi::space::SPACE_CAPABILITY,
        ),
        (
            "read_ship(1);",
            ScriptCaps::NONE,
            mod_abi::space::SPACE_CAPABILITY,
        ),
        (
            "start_travel(1, \"stop\");",
            ScriptCaps::NONE,
            mod_abi::space::SPACE_CAPABILITY,
        ),
    ];

    for (stmt, caps, expected_cap) in cases {
        let mut backend = cap_stub::StubBackend {
            campaign: Some(cap_stub::StubCampaign),
            ..Default::default()
        };
        let src = format!("fn helper() {{ {stmt} }} fn on_trigger(ctx) {{ helper(); }}");
        let Err(err) = cap_stub::run_trigger(&src, caps, &mut backend) else {
            panic!("`{stmt}` must fail without {expected_cap}");
        };
        let msg = err.to_string();
        assert!(
            msg.contains(expected_cap),
            "expected error for `{stmt}` to name {expected_cap}, got: {msg}"
        );
        assert!(
            backend.requests.is_empty() && backend.events.is_empty() && backend.kv.is_empty(),
            "`{stmt}` must not mutate backend when denied"
        );
    }
}

#[test]
fn declared_capabilities_are_isolated_and_allowed() {
    let mut backend = cap_stub::StubBackend {
        campaign: Some(cap_stub::StubCampaign),
        ..Default::default()
    };

    let econ_only = ScriptCaps::from_interfaces(&[mod_abi::campaign::ECONOMY_CAPABILITY], false);
    cap_stub::run_trigger(
        "fn on_trigger(ctx) { request_trade(1, 1, [#{ to: 1, credits: 10 }]); }",
        econ_only,
        &mut backend,
    )
    .expect("request_trade allowed with kjk.economy@1");
    assert_eq!(backend.requests.len(), 1);

    let err = cap_stub::run_trigger(
        "fn on_trigger(ctx) { change_craft_hull(1, -10); }",
        econ_only,
        &mut backend,
    )
    .expect_err("change_craft_hull must still be blocked with only kjk.economy@1");
    assert!(
        err.to_string()
            .contains(mod_abi::vehicle::VEHICLE_CAPABILITY)
    );

    let vehicle_only = ScriptCaps::from_interfaces(&[mod_abi::vehicle::VEHICLE_CAPABILITY], false);
    cap_stub::run_trigger(
        "fn on_trigger(ctx) { change_craft_hull(1, -10); }",
        vehicle_only,
        &mut backend,
    )
    .expect("change_craft_hull allowed with kjk.vehicle@1");
    assert_eq!(backend.requests.len(), 2);

    let err = cap_stub::run_trigger(
        "fn on_trigger(ctx) { create_object(#{ object: \"o\", near: 1 }); }",
        vehicle_only,
        &mut backend,
    )
    .expect_err("create_object must still be blocked with only kjk.vehicle@1");
    assert!(err.to_string().contains(mod_abi::space::SPACE_CAPABILITY));

    let space_only = ScriptCaps::from_interfaces(&[mod_abi::space::SPACE_CAPABILITY], false);
    cap_stub::run_trigger(
        "fn on_trigger(ctx) { create_object(#{ object: \"o\", near: 1 }); }",
        space_only,
        &mut backend,
    )
    .expect("create_object allowed with kjk.space@1");
    assert_eq!(backend.requests.len(), 3);
}

#[test]
fn manifest_requires_interfaces_gates_rhai_capabilities() {
    use session::mod_scripts::{ScriptMod, compiled};
    use sim_core::events::Subscribed;

    let load_script_from_manifest = |dir_name: &str, manifest_toml: &str, source: &str| {
        let dir = std::env::temp_dir().join(format!(
            "kjk-mod-scripts-cap-{dir_name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp mod dir");
        std::fs::write(dir.join("mod.toml"), manifest_toml).expect("write mod.toml");
        std::fs::write(dir.join("main.rhai"), source).expect("write main.rhai");
        let manifest =
            record::ModManifest::from_file(&dir.join("mod.toml")).expect("parse mod.toml");
        let script = ScriptMod::of(&manifest, &dir, 0)
            .expect("load script")
            .expect("has script");
        let handle = compiled(&script, &Subscribed::default()).expect("compile script");
        let _ = std::fs::remove_dir_all(&dir);
        handle
    };

    let bare_manifest = r#"
[mod]
id = "bare-script"
name = "Bare Script"
version = "0.1.0"
game = "tsl"
tier = 2
engine_api = "0.2"

[capabilities]
scripts = true

[scripts]
entry = "main.rhai"
"#;
    let script = r#"
fn try_trade() { request_trade(1, 1, [#{ to: 1, credits: 10 }]); }
fn try_hull() { change_craft_hull(1, -10); }
fn try_obj() { create_object(#{ object: "o", near: 1 }); }
fn try_table() { table_len("rows"); }
fn try_interop() { emit_event("x", "y"); }
"#;
    let handle = load_script_from_manifest("bare", bare_manifest, script);
    assert_eq!(handle.caps(), ScriptCaps::NONE);

    let mut kv = ModKvStore::new(1, vec![KvNamespaceSpec::default_for("bare-script")]);
    let mut events = Vec::new();
    let mut notices = Vec::new();
    let mut components = ModComponentTables::new(Vec::new());
    for (hook, expected_cap) in [
        ("try_trade", mod_abi::campaign::ECONOMY_CAPABILITY),
        ("try_hull", mod_abi::vehicle::VEHICLE_CAPABILITY),
        ("try_obj", mod_abi::space::SPACE_CAPABILITY),
        ("try_table", mod_abi::interop::STORE_CAPABILITY),
        ("try_interop", mod_abi::interop::INTEROP_CAPABILITY),
    ] {
        let mut backend = WorldColdBackend {
            kv: &mut kv,
            components: &mut components,
            events: &mut events,
            notices: &mut notices,
        };
        let mut cx = ColdCx::new("bare-script", 0, 0, false, &mut backend);
        let Err(err) = handle.call_hook(hook, (), &mut cx, None) else {
            panic!("{hook} must fail without {expected_cap}");
        };
        assert!(
            err.to_string().contains(expected_cap),
            "expected {hook} error to mention {expected_cap}, got {err}"
        );
    }

    let declared_manifest = r#"
[mod]
id = "declared-script"
name = "Declared Script"
version = "0.1.0"
game = "tsl"
tier = 2
engine_api = "0.2"

[requires]
interfaces = ["kjk.store@1", "kjk.economy@1", "kjk.vehicle@1", "kjk.space@1"]

[capabilities]
scripts = true

[scripts]
entry = "main.rhai"
"#;
    let declared = load_script_from_manifest("declared", declared_manifest, script);
    assert!(declared.caps().kv);
    assert!(declared.caps().tables);
    assert!(declared.caps().economy);
    assert!(declared.caps().vehicle);
    assert!(declared.caps().space);
    assert!(!declared.caps().interop);
    assert!(!declared.caps().world);
}
