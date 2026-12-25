//! PR 4.5 acceptance tests: Interface DAG 3-pass solver, `services_digest`,
//! `RecordId::Custom`, 64-bit `TagId`, `CustomRecordPack`, and lossless
//! bounded-wave `ModEventBus` (`Stage::ModEvents`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use record::{
    CustomRecordPack, ModEntry, ModManifest, RecordId, SolveError, solve_order, tag_id,
    validate_interface_id,
};
use sim::hooks::{HookKey, Hooks, ModHooks};
use sim::{
    ColdCx, DeferredModEvent, EventSubscription, KvNamespaceSpec, KvSync, KvValue, SimWorld,
    StepReason, TickInput, WorldConfig,
};
use vfs::Game;

fn parse_entry(toml_src: &str, profile_index: usize) -> ModEntry {
    let manifest = ModManifest::from_toml(toml_src).expect("valid manifest");
    ModEntry {
        root: PathBuf::from(format!("/virtual/{}", manifest.id)),
        manifest,
        profile_index: Some(profile_index),
    }
}

#[test]
fn interface_dag_solver_overrides_and_services_digest() {
    approved_tests::init_stage_plugins();
    let provider = parse_entry(
        r#"
[mod]
id = "quest-core"
name = "Quest Core"
version = "1.0.0"
game = "tsl"
tier = 1
engine_api = "0.1"

[provides]
"kjk.quest@1" = { overridable = true }
"kjk.locked@1" = { overridable = false }
"#,
        1,
    );
    let consumer = parse_entry(
        r#"
[mod]
id = "bounty-addon"
name = "Bounty Addon"
version = "1.0.0"
game = "tsl"
tier = 1
engine_api = "0.1"

[requires]
interfaces = ["kjk.quest@1"]

[optional_requires]
interfaces = ["kjk.optional@1"]
"#,
        0, // Listed BEFORE provider in profile -> DAG must still order provider first!
    );
    let overrider = parse_entry(
        r#"
[mod]
id = "quest-plus"
name = "Quest Plus"
version = "2.0.0"
game = "tsl"
tier = 1
engine_api = "0.1"
overrides = ["kjk.quest@1"]

[provides]
"kjk.quest@1" = true
"#,
        2,
    );

    // 1. Base provider + consumer: provider ordered before consumer despite profile_index.
    let solved_base = solve_order(
        &[consumer.clone(), provider.clone()],
        Some(Game::Kotor2),
        &approved_tests::engine(Some(Game::Kotor2)),
    )
    .expect("solve base");
    let ids: Vec<&str> = solved_base
        .mods
        .iter()
        .map(|m| m.manifest.id.as_str())
        .collect();
    assert_eq!(ids, vec!["quest-core", "bounty-addon"]);
    assert_eq!(
        solved_base.services.get("kjk.quest@1").map(String::as_str),
        Some("quest-core")
    );

    // 2. With explicit overrider: base -> overrider -> consumer; services points to overrider;
    //    services_digest changes cleanly!
    let solved_ov = solve_order(
        &[consumer.clone(), provider.clone(), overrider.clone()],
        Some(Game::Kotor2),
        &approved_tests::engine(Some(Game::Kotor2)),
    )
    .expect("solve with override");
    let ids_ov: Vec<&str> = solved_ov
        .mods
        .iter()
        .map(|m| m.manifest.id.as_str())
        .collect();
    assert_eq!(ids_ov, vec!["quest-core", "quest-plus", "bounty-addon"]);
    assert_eq!(
        solved_ov.services.get("kjk.quest@1").map(String::as_str),
        Some("quest-plus")
    );
    assert_ne!(solved_base.services_digest(), solved_ov.services_digest());

    // 3. Missing required interface refused.
    assert!(matches!(
        solve_order(
            std::slice::from_ref(&consumer),
            Some(Game::Kotor2),
            &approved_tests::engine(Some(Game::Kotor2))
        ),
        Err(SolveError::MissingInterface { .. })
    ));

    // 4. Attempting to override a non-overridable interface refused!
    let bad_override = parse_entry(
        r#"
[mod]
id = "bad-ov"
name = "Bad Override"
version = "1.0.0"
game = "tsl"
tier = 1
engine_api = "0.1"
overrides = ["kjk.locked@1"]

[provides]
"kjk.locked@1" = true
"#,
        3,
    );
    assert!(matches!(
        solve_order(
            &[provider.clone(), bad_override],
            Some(Game::Kotor2),
            &approved_tests::engine(Some(Game::Kotor2))
        ),
        Err(SolveError::NonOverridableInterface { .. })
    ));

    // 5. Duplicate provider without explicit override refused!
    let dup_provider = parse_entry(
        r#"
[mod]
id = "quest-dup"
name = "Quest Dup"
version = "1.0.0"
game = "tsl"
tier = 1
engine_api = "0.1"

[provides]
"kjk.quest@1" = true
"#,
        4,
    );
    assert!(matches!(
        solve_order(
            &[provider, dup_provider],
            Some(Game::Kotor2),
            &approved_tests::engine(Some(Game::Kotor2))
        ),
        Err(SolveError::DuplicateProvider { .. })
    ));
}

#[test]
fn record_id_custom_tag_id_and_custom_record_pack() {
    approved_tests::init_stage_plugins();
    assert_eq!(validate_interface_id("KJK.Quest@1").unwrap(), "kjk.quest@1");
    assert!(validate_interface_id("missing_major").is_err());
    assert!(validate_interface_id("kjk.quest@0").is_err());
    assert!(validate_interface_id("nodot@1").is_err());

    let id = RecordId::parse("TSL:custom/KJK.Quest@1/Quest/Taris_Bounty_01")
        .expect("parse RecordId::Custom");
    assert_eq!(
        id,
        RecordId::Custom {
            game: Game::Kotor2,
            interface: "kjk.quest@1".to_string(),
            record_type: "quest".to_string(),
            key: "taris_bounty_01".to_string(),
        }
    );
    assert_eq!(
        id.to_string(),
        "tsl:custom/kjk.quest@1/quest/taris_bounty_01"
    );
    assert_eq!(id.game(), Some(Game::Kotor2));
    assert_eq!(id.module(), None);

    // TagId is deterministic, lowercase-normalized, 64-bit BLAKE3 prefix.
    assert_eq!(tag_id("kjk.quest@1/quest"), tag_id("  KJK.QUEST@1/QUEST "));
    assert_ne!(tag_id("kjk.quest@1/quest"), tag_id("kjk.quest@1/bounty"));

    // CustomRecordPack indexes by (TagId, key) so replacement providers read identical records!
    let mut pack = CustomRecordPack::new();
    pack.insert(
        "kjk.quest@1",
        "quest",
        "taris_bounty_01",
        br#"{"reward":500}"#.to_vec(),
    );
    let tag = CustomRecordPack::record_tag("kjk.quest@1", "quest");
    assert_eq!(
        pack.get(tag, "TARIS_BOUNTY_01"),
        Some(&br#"{"reward":500}"#[..])
    );
    assert_eq!(
        pack.get_named("kjk.quest@1", "quest", "taris_bounty_01"),
        Some(&br#"{"reward":500}"#[..])
    );
}

struct EventTestMods {
    log: Arc<Mutex<Vec<(u16, String, u32)>>>,
}

impl ModHooks for EventTestMods {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            kv_specs: vec![
                KvNamespaceSpec::default_for("chain_mod"),
                KvNamespaceSpec::default_for("faulty_mod"),
            ],
            ..Default::default()
        };
        let log_chain = Arc::clone(&self.log);
        // Chain subscriber: echoes wave `w` -> emits `chain.<n+1>` up to n=6,
        // proving 4 waves run in tick 1 and overflow persists losslessly to tick 2!
        hooks.event_hooks.push(EventSubscription {
            key: HookKey {
                priority: 10,
                mod_index: 0,
                entry: 0,
            },
            mod_id: "chain_mod".to_string(),
            topic_filter: "chain.*".to_string(),
            hook: Box::new(
                move |ev: &DeferredModEvent, wave: u16, cx: &mut ColdCx<'_>| {
                    let step: u32 = ev.payload.first().copied().unwrap_or(0) as u32;
                    log_chain
                        .lock()
                        .unwrap()
                        .push((wave, ev.topic.clone(), step));
                    cx.kv_set(
                        KvSync::AuthorityOnly,
                        "last_step",
                        KvValue::Int(i64::from(step)),
                    )
                    .map_err(|e| e.to_string())?;
                    if step < 6 {
                        cx.emit_event(format!("chain.{}", step + 1), vec![(step + 1) as u8])?;
                    }
                    Ok(())
                },
            ),
        });
        // Faulting subscriber: mutates KV and emits a bogus event, then returns Err ->
        // ColdCx MUST roll back all of its mutations without affecting `chain_mod`!
        hooks.event_hooks.push(EventSubscription {
            key: HookKey {
                priority: 5, // Runs BEFORE chain_mod!
                mod_index: 1,
                entry: 0,
            },
            mod_id: "faulty_mod".to_string(),
            topic_filter: "chain.1".to_string(),
            hook: Box::new(|_ev: &DeferredModEvent, _wave: u16, cx: &mut ColdCx<'_>| {
                cx.kv_set(KvSync::AuthorityOnly, "corrupted", KvValue::Bool(true))
                    .map_err(|e| e.to_string())?;
                cx.emit_event("chain.99", vec![99])?;
                Err("subscriber boom".to_string())
            }),
        });
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x45; 32]
    }
}

#[test]
fn lossless_mod_event_bus_bounded_waves_deferral_and_rollback() {
    approved_tests::init_stage_plugins();
    let log = Arc::new(Mutex::new(Vec::new()));
    let mods = Arc::new(EventTestMods {
        log: Arc::clone(&log),
    });
    let level = approved_tests::arena().with_mods(Some(mods));
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");

    // Seed initial event `chain.1` before tick 1.
    world.deferred_mod_events_mut().push(DeferredModEvent {
        emitter_mod_index: 0,
        emitter_priority: 0,
        sequence: 0,
        tick: 0,
        cell: sim::CellId::ROOT,
        actors: [None, None],
        topic: "chain.1".to_string(),
        payload: vec![1],
    });

    // Tick 1: executes waves 0, 1, 2, 3 (steps 1, 2, 3, 4); step 5 is DEFERRED to tick 2!
    let snap1 = sim::step(
        &mut world,
        1,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );
    assert_eq!(
        world
            .mod_kv()
            .get("chain_mod", KvSync::AuthorityOnly, "last_step"),
        Some(&KvValue::Int(4))
    );
    // Faulty subscriber's writes were atomically rolled back!
    assert_eq!(
        world
            .mod_kv()
            .get("faulty_mod", KvSync::AuthorityOnly, "corrupted"),
        None
    );
    // Step 5 is persisted in Snapshot::deferred_mod_events (not dropped!).
    assert_eq!(snap1.deferred_mod_events.len(), 1);
    assert_eq!(snap1.deferred_mod_events[0].topic, "chain.5");

    // Tick 2: drains remaining deferred steps 5 and 6!
    let snap2 = sim::step(
        &mut world,
        2,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );
    assert_eq!(
        world
            .mod_kv()
            .get("chain_mod", KvSync::AuthorityOnly, "last_step"),
        Some(&KvValue::Int(6))
    );
    assert!(snap2.deferred_mod_events.is_empty());

    let recorded = log.lock().unwrap().clone();
    assert_eq!(
        recorded,
        vec![
            (0, "chain.1".into(), 1),
            (1, "chain.2".into(), 2),
            (2, "chain.3".into(), 3),
            (3, "chain.4".into(), 4),
            (0, "chain.5".into(), 5),
            (1, "chain.6".into(), 6),
        ]
    );

    // Rewind to snap1 and re-step tick 2 -> bit-exact authority_hash()!
    world.restore_from(&snap1, &level).expect("restore snap1");
    let snap2_replayed = sim::step(
        &mut world,
        2,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );
    assert_eq!(snap2_replayed.authority_hash(), snap2.authority_hash());
}
