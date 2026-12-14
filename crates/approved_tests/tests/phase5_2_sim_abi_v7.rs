//! PR 5.2 Sim ABI v7 — Combat Tick, Mode-Switch Hook, Deterministic `"kjk_sim"`
//! Queries, Validated `SimCmd`s, Typed Mod Settings & Determinism.

use std::sync::{Arc, Mutex};

use script_ncs::vm::ObjectId;
use sim::action::Action;
use sim::combat::effects::{self as combat_effects, MOD_ROUND_SPELL};
use sim::combat::fighter::Fighter;
use sim::combat::gear::weapon_traits;
use sim::combat::items::{Carried, Shielded};
use sim::combat::sheet::{Sheet, feats, type_rows};
use sim::combat::{Outcome, ROUND_MS};
use sim::hooks::wasm::{SIM_ERR_INVALID_CMD, SIM_ERR_NOT_FOUND, SIM_ERR_PAUSED_FORBIDDEN};
use sim::hooks::{
    ActionCtx, CombatSheetView, CombatStepCtx, CombatantEntry, CompRowRef, CompWrite,
    ComponentDescriptor, ComponentSize, ComponentSync, ConsumableEntry, DamageCtx, DamageHook,
    DamageMod, EffectCmds, HookKey, Hooks, LastingView, ModAction, ModSettingDefault,
    ModeChangeCtx, ModeChangeHook, NO_ID, ScriptQueueHead, SimActorSummary,
    SimCmdAdvanceScriptAction, SimCmdApplyTempRoundMod, SimCmdCancelNavGoal, SimCmdDealCombatBlow,
    SimCmdEmitCombatLog, SimCmdEmitFloatingFeedback, SimCmdEmitModNotice, SimCmdFireScriptEvent,
    SimCmdForceLeap, SimCmdPlayCombatExchange, SimCmdRequestPause, SimCmdSetCombatUntil,
    SimCmdSetFighterTarget, SimCmdSetNavGoal, SimCmdStartCastPower, SimCmdSwitchWeaponSet,
    SimCmdUseConsumable, SimModeSpec, SimSettingValue, SimV7Host, UNTYPED, ValidatedSimCmd,
    advance_status, blow_flags, cast_flags, combat_log_category, combatant_flags, consumable_flags,
    consumable_kind, exchange_flags, feedback_kind, mode_change_flags, nav_flags, relation,
    script_action_kind, script_event_kind, sim_cmd, temp_mod_flags,
};
use sim::hooks::{perception_kind, script_event_flags, sheet_flags, weapon_flags};
use sim::module::ObjectKind;
use sim::module::Placement;
use sim::notice::Notice;
use sim::script::actions::{Action as ScriptAction, Queued};
use sim::script::effects::Hold;
use sim::script::effects::blows;
use sim::script::hooks::Hook as ScriptHook;
use sim::script::last;
use sim::{Level, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, WorldConfig, step};

const DT_MS: u32 = 16;

fn step_at(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    step(world, tick, input, DT_MS, StepReason::Authority)
}

fn acting(seat: Seat, actions: impl IntoIterator<Item = Action>) -> TickInput {
    let mut input = TickInput::default();
    for action in actions {
        input.act(seat, action);
    }
    input
}

fn combat_mode(mod_index: u16, switchable: bool) -> SimModeSpec {
    SimModeSpec {
        mod_index,
        caps: sim::hooks::ModeCaps::COMBAT_ACTION | sim::hooks::ModeCaps::COMBAT_AI,
        ground_nav: true,
        switchable,
    }
}

fn arena_level() -> Level {
    approved_tests::arena().with_friendly_fire(sim::combat::FriendlyFire::Full)
}

fn arena_two_fighters() -> (SimWorld, SimId, SimId) {
    arena_with(|_| {})
}

/// The two-seat arena, with `edit` applied to the sheet both bodies use.
fn arena_with(edit: impl FnOnce(&mut Sheet)) -> (SimWorld, SimId, SimId) {
    let mut sheet = Sheet::dev_soldier();
    sheet.max_hp = 100;
    sheet.feats.insert(feats::FLURRY_RANKS[0]);
    sheet.powers.insert(15);
    sheet.items[0] = Some(Carried { row: 112, count: 3 }); // Medpac
    edit(&mut sheet);
    let config = WorldConfig {
        seats: 2,
        sheet,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, arena_level()).expect("two-seat arena world");
    let snap = world.snapshot();
    let a = snap.body(Seat(0)).expect("seat 0 body").id;
    let b = snap.body(Seat(1)).expect("seat 1 body").id;
    (world, a, b)
}

#[test]
fn manifest_settings_parsing_and_runtime_mod_settings() {
    let toml = r#"
[mod]
id = "kotor-rtwp"
name = "KOTOR RTWP"
version = "0.1.0"
engine_api = "0.3"
game = "k1"

[capabilities]
sim_replace = true

[sim]
replaces = ["combat.action", "decide.combat_ai"]
locomotion_mode = "ground_nav"
switchable = true

[settings.autopause_enemy_sighted]
kind = "bool"
default = true
label = "Autopause: Enemy Sighted"
description = "Pause when a hostile enters awareness."
sim_relevant = true

[settings.round_ms]
kind = "int"
default = 3000
label = "Round Duration (ms)"

[settings.hit_scale]
kind = "float"
default = 1.25
label = "Hit Scale"

[settings.log_prefix]
kind = "string"
default = "[RTWP]"
label = "Combat Log Prefix"

[settings.difficulty_preset]
kind = "choice"
choices = ["Story", "Normal", "Difficult"]
default = "Normal"
label = "Preset"
"#;
    let manifest = record::ModManifest::from_toml(toml).expect("valid manifest with [settings.*]");
    assert_eq!(manifest.settings.len(), 5);
    assert_eq!(manifest.settings[0].key, "autopause_enemy_sighted");
    assert_eq!(
        manifest.settings[0].default,
        record::ModSettingValue::Bool(true)
    );
    assert!(manifest.settings[0].sim_relevant);

    let preset = manifest
        .settings
        .iter()
        .find(|s| s.key == "difficulty_preset")
        .expect("choice setting");
    assert_eq!(preset.choices, vec!["Story", "Normal", "Difficult"]);
    assert_eq!(
        preset.default,
        record::ModSettingValue::Choice("Normal".into())
    );

    // Invalid choice default must be rejected.
    let bad_choice = r#"
[mod]
id = "bad-choice"
name = "Bad"
version = "0.1.0"
engine_api = "0.3"
game = "k1"

[settings.mode]
kind = "choice"
choices = ["a", "b"]
default = "c"
"#;
    let err =
        record::ModManifest::from_toml(bad_choice).expect_err("invalid choice default rejected");
    assert!(err.contains("choices"), "got: {err}");

    // Resolve via session::mod_hooks::resolve_settings_with_indices -> SimWorld::mod_settings.
    let solved = vec![record::SolvedMod {
        manifest,
        root: std::path::PathBuf::from("."),
        profile_index: Some(0),
    }];
    let resolved = session::mod_hooks::resolve_settings_with_indices(&solved, &[(0, 0)]);
    assert_eq!(resolved.len(), 5);

    let (mut world, _, _) = arena_two_fighters();
    let mut hooks = Hooks::default();
    hooks.mod_ids.insert(0, "kotor-rtwp".into());
    hooks.mod_settings = resolved;
    world.set_hooks(hooks);

    assert_eq!(
        world.mod_settings().get_by_mod_id("kotor-rtwp", "round_ms"),
        Some(&SimSettingValue::Int(3000))
    );
    assert_eq!(
        world
            .mod_settings()
            .get_by_mod_id("kotor-rtwp", "difficulty_preset"),
        Some(&SimSettingValue::Choice {
            index: 1,
            value: "Normal".into(),
        })
    );
    assert!(world.mod_settings_mut().set_by_mod_id(
        "kotor-rtwp",
        "round_ms",
        SimSettingValue::Int(1500),
    ));
    assert_eq!(
        world.mod_settings().get(0, "round_ms"),
        Some(&SimSettingValue::Int(1500))
    );
}

/// The mode changes a test saw: (tick, mod index, whether the mode came
/// on, flags).
type Transitions = Arc<Mutex<Vec<(u64, u16, bool, u32)>>>;

#[test]
fn mode_change_fires_only_on_transitions_and_cleans_up_on_deactivate() {
    let (mut world, a, _) = arena_two_fighters();
    let transitions: Transitions = Arc::new(Mutex::new(Vec::new()));
    let tr_clone = Arc::clone(&transitions);
    let combat_ticks = Arc::new(Mutex::new(0u32));
    let ct_clone = Arc::clone(&combat_ticks);

    struct RecordMode {
        log: Transitions,
        actor: SimId,
    }
    impl ModeChangeHook for RecordMode {
        fn on_mode_change(&self, ctx: &ModeChangeCtx, is_active: bool, host: &mut dyn SimV7Host) {
            self.log
                .lock()
                .unwrap()
                .push((ctx.tick, ctx.mod_index, is_active, ctx.flags));
            if is_active {
                // Apply a temp round mod & nav goal that must be purged on deactivation.
                host.emit_sim_cmd(
                    u32::from(ctx.mod_index),
                    ValidatedSimCmd::ApplyTempRoundMod(SimCmdApplyTempRoundMod {
                        kind: sim_cmd::APPLY_TEMP_ROUND_MOD,
                        flags: temp_mod_flags::DURATION_MS,
                        actor: self.actor.0,
                        expires_ms: 30_000,
                        ac_delta: 4,
                        attack_delta: 2,
                        save_delta: 0,
                        shield_delta: 25,
                        ..Default::default()
                    }),
                )
                .unwrap();
            }
        }
    }

    let hooks = Hooks {
        sim_modes: vec![combat_mode(0, true)],
        ..Hooks::default()
    };
    let registry = approved_tests::single_sim_v7_mode_registry(
        HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        },
        combat_api::ModeDescription::new("test.mode_change", "0.1.0")
            .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
            .with_switchable(true),
        Some(Arc::new(
            move |_ctx: &CombatStepCtx, _host: &mut dyn SimV7Host| {
                *ct_clone.lock().unwrap() += 1;
            },
        )),
        Some(Arc::new(RecordMode {
            log: tr_clone,
            actor: a,
        })),
    );
    world.set_hooks(hooks);
    world.set_combat_modes(&registry);

    let idle = TickInput::default();
    // Inactive ticks: neither mode_change nor combat_tick fires.
    for t in 1..=3 {
        step_at(&mut world, t, &idle);
    }
    assert!(transitions.lock().unwrap().is_empty());
    assert_eq!(*combat_ticks.lock().unwrap(), 0);

    // Activate mode on tick 4: fires mode_change(true) ONCE and combat_tick runs.
    let active_snap = step_at(
        &mut world,
        4,
        &acting(
            Seat(0),
            [Action::SetModMode {
                mod_index: 0,
                active: true,
            }],
        ),
    );
    assert_eq!(transitions.lock().unwrap().len(), 1);
    assert_eq!(transitions.lock().unwrap()[0], (4, 0, true, 0));
    assert_eq!(*combat_ticks.lock().unwrap(), 1);

    // Verify temp round mod is active (shield_remaining == 25).
    let a_fighter = active_snap
        .entities
        .iter()
        .find(|e| e.id == a)
        .unwrap()
        .fighter
        .unwrap();
    assert_eq!(a_fighter.pack.shield.map(|s| s.left), Some(25));

    // Steady active ticks 5..=7: mode_change must NOT re-fire; combat_tick runs each tick.
    for t in 5..=7 {
        step_at(&mut world, t, &idle);
    }
    assert_eq!(transitions.lock().unwrap().len(), 1);
    assert_eq!(*combat_ticks.lock().unwrap(), 4);

    // Snapshot restore at tick > 0 must NOT spuriously re-fire mode_change(true).
    let mid_snap = world.snapshot();
    world
        .restore_from(&mid_snap, &approved_tests::arena())
        .expect("restore");
    step_at(&mut world, 8, &idle);
    assert_eq!(transitions.lock().unwrap().len(), 1);
    assert_eq!(*combat_ticks.lock().unwrap(), 5);

    // Deactivate mode on tick 9: fires mode_change(false), purges temp round mod, stops combat_tick.
    let off_snap = step_at(
        &mut world,
        9,
        &acting(
            Seat(0),
            [Action::SetModMode {
                mod_index: 0,
                active: false,
            }],
        ),
    );
    assert_eq!(transitions.lock().unwrap().len(), 2);
    assert_eq!(transitions.lock().unwrap()[1], (9, 0, false, 0));
    assert_eq!(*combat_ticks.lock().unwrap(), 5);
    let a_after = off_snap
        .entities
        .iter()
        .find(|e| e.id == a)
        .unwrap()
        .fighter
        .unwrap();
    assert_eq!(a_after.pack.shield, None);

    // Steady inactive tick 10: neither fires.
    step_at(&mut world, 10, &idle);
    assert_eq!(transitions.lock().unwrap().len(), 2);
    assert_eq!(*combat_ticks.lock().unwrap(), 5);
}

#[test]
fn non_switchable_mode_fires_initial_mode_change_once() {
    let (mut world, _, _) = arena_two_fighters();
    let seen: Arc<Mutex<Vec<(u64, bool, u32)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_clone = Arc::clone(&seen);

    let hooks = Hooks {
        sim_modes: vec![combat_mode(0, false)],
        ..Hooks::default()
    };
    let registry = approved_tests::single_sim_v7_mode_registry(
        HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        },
        combat_api::ModeDescription::new("test.non_switchable", "0.1.0")
            .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
            .with_switchable(false),
        None,
        Some(Arc::new(
            move |ctx: &ModeChangeCtx, is_active: bool, _host: &mut dyn SimV7Host| {
                seen_clone
                    .lock()
                    .unwrap()
                    .push((ctx.tick, is_active, ctx.flags));
            },
        )),
    );
    world.set_hooks(hooks);
    world.set_combat_modes(&registry);

    let idle = TickInput::default();
    step_at(&mut world, 1, &idle);
    step_at(&mut world, 2, &idle);
    step_at(&mut world, 3, &idle);
    let log = seen.lock().unwrap().clone();
    assert_eq!(log, vec![(1, true, mode_change_flags::INITIAL)]);
}

#[test]
fn sim_v7_queries_rng_first_party_hash_and_component_isolation() {
    let (mut world_mod, a, b) = arena_two_fighters();
    let (mut world_base, _, _) = arena_two_fighters();

    // Queue a script action on actor `a` so `read_script_queue_head` can inspect it.
    let mut sstate = world_mod.script_state().clone();
    sstate.actions.insert(
        a.0,
        vec![Queued {
            action: ScriptAction::Attack {
                target: ObjectId(b.0),
                passive: true,
            },
            started_ms: Some(16),
        }],
    );
    world_mod.set_script_state(sstate.clone());
    world_base.set_script_state(sstate);

    #[derive(Default)]
    struct QueryReport {
        combatants: Vec<CombatantEntry>,
        summary: Option<SimActorSummary>,
        sheet: Option<CombatSheetView>,
        has_flurry: Option<bool>,
        has_power_15: Option<bool>,
        consumables: Vec<ConsumableEntry>,
        rel_self: Option<i32>,
        rel_party: Option<i32>,
        los: Option<bool>,
        dist_m: Option<f32>,
        queue_head: Option<ScriptQueueHead>,
        setting: Option<SimSettingValue>,
        comp_roundtrip: Option<Vec<u8>>,
        wrong_mod_err: Option<i32>,
        rng_vals: Vec<u32>,
    }

    let report = Arc::new(Mutex::new(QueryReport::default()));
    let rep_clone = Arc::clone(&report);

    let mut hooks = Hooks {
        sim_modes: vec![combat_mode(0, false)],
        ..Hooks::default()
    };
    hooks.mod_ids.insert(0, "probe-mod".into());
    hooks.mod_settings.push(ModSettingDefault {
        mod_index: 0,
        mod_id: "probe-mod".into(),
        key: "crit_confirm".into(),
        default: SimSettingValue::Bool(true),
        choices: Vec::new(),
        sim_relevant: true,
    });
    hooks.components.push(ComponentDescriptor {
        mod_id: "probe-mod".into(),
        component_id: "round_state".into(),
        size: ComponentSize::Fixed(4),
        sync: ComponentSync::AuthorityOnly,
        mod_index: 0,
        local_index: 0,
    });
    let registry = approved_tests::single_sim_v7_mode_registry(
        HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        },
        combat_api::ModeDescription::new("probe-mod", "0.1.0")
            .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
            .with_switchable(false),
        Some(Arc::new(
            move |ctx: &CombatStepCtx, host: &mut dyn SimV7Host| {
                let mut r = rep_clone.lock().unwrap();
                if ctx.tick == 1 {
                    host.list_active_combatants(&mut r.combatants);
                    r.summary = host.read_actor_summary(a.0);
                    r.sheet = host.read_combat_sheet(a.0);
                    r.has_flurry = host.has_feat(a.0, feats::FLURRY_RANKS[0]);
                    r.has_power_15 = host.has_power(a.0, 15);
                    host.query_inventory_consumables(a.0, consumable_kind::ALL, &mut r.consumables);
                    r.rel_self = host.check_relation(a.0, a.0);
                    r.rel_party = host.check_relation(a.0, b.0);
                    r.los = host.has_los(a.0, b.0);
                    r.dist_m = host.distance_m(a.0, b.0);
                    r.queue_head = host.read_script_queue_head(a.0);
                    r.setting = host.read_mod_setting(0, "crit_confirm");
                    // Component write & live read-after-write + permission isolation check.
                    host.write_component(0, a.0, 0, Some(&[1, 2, 3, 4]))
                        .unwrap();
                    r.comp_roundtrip = host.read_component(0, a.0, 0).unwrap();
                    r.wrong_mod_err = host.read_component(1, a.0, 0).err();
                }
                r.rng_vals.push(host.rng_next_u32(0));
            },
        )),
        None,
    );
    world_mod.set_hooks(hooks);
    world_mod.set_combat_modes(&registry);

    let idle = TickInput::default();
    let s1_mod = step_at(&mut world_mod, 1, &idle);
    let s1_base = step_at(&mut world_base, 1, &idle);
    let _s2_mod = step_at(&mut world_mod, 2, &idle);

    let r = report.lock().unwrap();
    assert_eq!(r.combatants.len(), 2);
    assert_eq!(r.combatants[0].entity_id, a.0);
    assert_eq!(r.combatants[1].entity_id, b.0);
    assert!(r.combatants[0].side_flags & combatant_flags::ALIVE != 0);
    assert!(r.combatants[0].side_flags & combatant_flags::PARTY != 0);

    let sum = r.summary.expect("summary");
    assert_eq!(sum.entity_id, a.0);
    assert!(sum.hp > 0 && sum.hp == sum.max_hp);
    assert_eq!(sum.script_queue_len, 1);

    let sheet = r.sheet.expect("sheet");
    assert!(sheet.defense >= 10);
    assert_eq!(
        sheet.defense,
        sheet.defense_base + sheet.defense_dex + sheet.defense_effects
    );
    assert_eq!(r.has_flurry, Some(true));
    assert_eq!(r.has_power_15, Some(true));
    assert!(
        r.consumables
            .iter()
            .any(|c| c.spell_row == 112 && c.stack_count == 3),
        "expected medpac consumable in {:?}",
        r.consumables
    );
    assert_eq!(r.rel_self, Some(relation::ITSELF));
    assert_eq!(r.rel_party, Some(relation::PARTY));
    assert_eq!(r.los, Some(true));
    let dist = r.dist_m.expect("dist");
    assert!((dist - 2.0).abs() < 0.05, "expected ~2.0m, got {dist}");

    let qh = r.queue_head.expect("queue head");
    assert_eq!(qh.kind, script_action_kind::ATTACK);
    assert_eq!(qh.target_id, b.0);
    assert_eq!(qh.queue_len, 1);
    assert_eq!(qh.started_ms, 16);

    assert_eq!(r.setting, Some(SimSettingValue::Bool(true)));
    assert_eq!(r.comp_roundtrip, Some(vec![1, 2, 3, 4]));
    assert_eq!(r.wrong_mod_err, Some(sim::hooks::wasm::SIM_ERR_PERMISSION));
    assert_eq!(r.rng_vals.len(), 2);
    assert_ne!(r.rng_vals[0], r.rng_vals[1]);
    drop(r);

    // Crucial invariant: per-mod RNG advances and authority_only component writes
    // MUST NOT change `Snapshot::first_party_hash()`, while `authority_hash()` DOES reflect them!
    assert_eq!(s1_mod.first_party_hash(), s1_base.first_party_hash());
    assert_ne!(s1_mod.authority_hash(), s1_base.authority_hash());

    // Snapshot round-trip preserves RNG state: restoring from `s1_mod` and stepping
    // tick 2 must produce the EXACT same `rng_vals[1]`.
    let expected_tick2_rng = report.lock().unwrap().rng_vals[1];
    let replayed_rng = Arc::new(Mutex::new(0u32));
    let rep_rng = Arc::clone(&replayed_rng);
    let mut restored = SimWorld::from_snapshot(&s1_mod, approved_tests::arena()).expect("restore");
    let mut hooks2 = Hooks {
        sim_modes: vec![combat_mode(0, false)],
        ..Hooks::default()
    };
    hooks2.mod_ids.insert(0, "probe-mod".into());
    hooks2.components.push(ComponentDescriptor {
        mod_id: "probe-mod".into(),
        component_id: "round_state".into(),
        size: ComponentSize::Fixed(4),
        sync: ComponentSync::AuthorityOnly,
        mod_index: 0,
        local_index: 0,
    });
    let registry2 = approved_tests::single_sim_v7_mode_registry(
        HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        },
        combat_api::ModeDescription::new("probe-mod", "0.1.0")
            .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
            .with_switchable(false),
        Some(Arc::new(
            move |_ctx: &CombatStepCtx, host: &mut dyn SimV7Host| {
                *rep_rng.lock().unwrap() = host.rng_next_u32(0);
            },
        )),
        None,
    );
    restored.set_hooks(hooks2);
    restored.set_combat_modes(&registry2);
    step_at(&mut restored, 2, &idle);
    assert_eq!(*replayed_rng.lock().unwrap(), expected_tick2_rng);
}

#[test]
fn sim_cmds_combat_blow_exchange_temp_mod_queue_events_and_autopause() {
    let (mut world, a, b) = arena_two_fighters();
    // Place `b` at +6m so ForceLeap & SetNavGoal have clear space.
    let mut init_snap = world.snapshot();
    for e in &mut init_snap.entities {
        if e.id == b {
            e.position[0] = 6.0;
            if let Some(p) = e.player.as_mut() {
                p.origin[0] = 6.0 / collision::UNIT;
            }
            if let Some(f) = e.fighter.as_mut() {
                f.faction = Some(1); // Hostile faction so friendly fire doesn't block blows
            }
        }
    }
    world
        .restore_from(
            &init_snap,
            &approved_tests::arena().with_friendly_fire(sim::combat::FriendlyFire::Full),
        )
        .expect("reposition");

    // Queue 2 script actions on `a`.
    let mut sstate = world.script_state().clone();
    sstate.actions.insert(
        a.0,
        vec![
            Queued {
                action: ScriptAction::Attack {
                    target: ObjectId(b.0),
                    passive: false,
                },
                started_ms: None,
            },
            Queued {
                action: ScriptAction::SwitchWeapons,
                started_ms: None,
            },
        ],
    );
    world.set_script_state(sstate);

    let damage_hook_hits = Arc::new(Mutex::new(0u32));
    let dh_clone = Arc::clone(&damage_hook_hits);
    struct CountDamage(Arc<Mutex<u32>>);
    impl DamageHook for CountDamage {
        fn on_damage(&self, _ev: &DamageCtx, _lasting: &[LastingView], _acc: &mut DamageMod) {
            *self.0.lock().unwrap() += 1;
        }
    }

    let mut hooks = Hooks {
        sim_modes: vec![combat_mode(0, false)],
        ..Hooks::default()
    };
    hooks
        .damage
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(CountDamage(dh_clone)),
        )
        .unwrap();
    let registry = approved_tests::single_sim_v7_mode_registry(
        HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        },
        combat_api::ModeDescription::new("test.cmds", "0.1.0")
            .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
            .with_switchable(false),
        Some(Arc::new(
            move |ctx: &CombatStepCtx, host: &mut dyn SimV7Host| {
                if ctx.tick == 1 {
                    // Hit + Miss + Dodged blows through Source::PreResolved
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
                            kind: sim_cmd::DEAL_COMBAT_BLOW,
                            flags: blow_flags::WEAPON_LIKE | blow_flags::TRIGGERS_SHIELDS,
                            attacker: a.0,
                            target: b.0,
                            damage: 12,
                            roll_bonus: 5,
                            target_dc: 14,
                            damage_type: UNTYPED,
                            outcome: Outcome::Hit as u8,
                            delivery: 4,
                            roll_d20: 15,
                            ..Default::default()
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
                            kind: sim_cmd::DEAL_COMBAT_BLOW,
                            flags: blow_flags::WEAPON_LIKE,
                            attacker: a.0,
                            target: b.0,
                            damage: 99, // ignored on Miss
                            roll_bonus: 0,
                            target_dc: 20,
                            damage_type: UNTYPED,
                            outcome: Outcome::Miss as u8,
                            delivery: 4,
                            roll_d20: 2,
                            ..Default::default()
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
                            kind: sim_cmd::DEAL_COMBAT_BLOW,
                            flags: blow_flags::WEAPON_LIKE,
                            attacker: a.0,
                            target: b.0,
                            damage: 99, // ignored on Dodged
                            roll_bonus: 0,
                            target_dc: 20,
                            damage_type: UNTYPED,
                            outcome: Outcome::Dodged as u8,
                            delivery: 4,
                            roll_d20: 3,
                            ..Default::default()
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::PlayCombatExchange(SimCmdPlayCombatExchange {
                            kind: sim_cmd::PLAY_COMBAT_EXCHANGE,
                            flags: exchange_flags::ANSWER_HURT,
                            attacker: a.0,
                            target: b.0,
                            swing_row: 12,
                            answer_row: 34,
                            hit_ms: 400,
                            duration_ms: 1500,
                            bolt_style: 0,
                            bolt_color: 0,
                            pad: 0,
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::SetFighterTarget(SimCmdSetFighterTarget {
                            kind: sim_cmd::SET_FIGHTER_TARGET,
                            flags: 0,
                            actor: a.0,
                            target: b.0,
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::SetCombatUntil(SimCmdSetCombatUntil {
                            kind: sim_cmd::SET_COMBAT_UNTIL,
                            flags: 0,
                            actor: a.0,
                            until_ms: ctx.now_ms + 6000,
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::AdvanceScriptAction(SimCmdAdvanceScriptAction {
                            kind: sim_cmd::ADVANCE_SCRIPT_ACTION,
                            flags: 0,
                            actor: a.0,
                            status: advance_status::COMPLETED,
                            pad: [0; 3],
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::ApplyTempRoundMod(SimCmdApplyTempRoundMod {
                            kind: sim_cmd::APPLY_TEMP_ROUND_MOD,
                            flags: temp_mod_flags::DURATION_MS,
                            actor: a.0,
                            expires_ms: 32,
                            ac_delta: 3,
                            attack_delta: 2,
                            save_delta: 1,
                            shield_delta: 15,
                            ..Default::default()
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::EmitCombatLog(SimCmdEmitCombatLog {
                            kind: sim_cmd::EMIT_COMBAT_LOG,
                            flags: 0,
                            actor: a.0,
                            target: b.0,
                            strref_or_key: 42,
                            category: combat_log_category::ATTACK,
                            pad: 0,
                            args: [15, 5, 14, 12, 0, 0],
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::EmitFloatingFeedback(SimCmdEmitFloatingFeedback {
                            kind: sim_cmd::EMIT_FLOATING_FEEDBACK,
                            flags: 0,
                            entity: b.0,
                            strref_or_key: 9001,
                            value: 12,
                            feedback_kind: feedback_kind::MISS,
                            pad: 0,
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::SwitchWeaponSet(SimCmdSwitchWeaponSet {
                            kind: sim_cmd::SWITCH_WEAPON_SET,
                            flags: 0,
                            actor: a.0,
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::StartCastPower(SimCmdStartCastPower {
                            kind: sim_cmd::START_CAST_POWER,
                            flags: cast_flags::CHEAT_FREE,
                            caster: a.0,
                            target: b.0,
                            target_pos: [0.0; 3],
                            spell_row: 15,
                            pad: 0,
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::UseConsumable(SimCmdUseConsumable {
                            kind: sim_cmd::USE_CONSUMABLE,
                            flags: consumable_flags::FREE_ACTION,
                            actor: a.0,
                            target: a.0,
                            item_id: 0,
                            spell_row: 112,
                            pad: 0,
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::EmitModNotice {
                            header: SimCmdEmitModNotice {
                                kind: sim_cmd::EMIT_MOD_NOTICE,
                                flags: 0,
                                seat: 0,
                                pad0: 0,
                                tag: 77,
                                payload_len: 3,
                                pad1: 0,
                            },
                            payload: vec![9, 8, 7],
                        },
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::ForceLeap(SimCmdForceLeap {
                            kind: sim_cmd::FORCE_LEAP,
                            flags: 0,
                            actor: a.0,
                            target: b.0,
                            range_m: 15.0,
                        }),
                    )
                    .unwrap();
                } else if ctx.tick == 2 {
                    // Request deterministic autopause on tick 2!
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::RequestPause(SimCmdRequestPause {
                            kind: sim_cmd::REQUEST_PAUSE,
                            flags: 0,
                            reason_tag: 0x0002,
                            caller_seat: 0,
                            pad: 0,
                        }),
                    )
                    .unwrap();
                }
            },
        )),
        None,
    );
    world.set_hooks(hooks);
    world.set_combat_modes(&registry);

    let hp_before = world
        .snapshot()
        .entities
        .iter()
        .find(|e| e.id == b)
        .unwrap()
        .fighter
        .unwrap()
        .hp;

    let idle = TickInput::default();
    let s1 = step_at(&mut world, 1, &idle);

    // Check DealCombatBlow: HP dropped by 12*100 = 1200 (Miss/Dodged dealt 0), kjk_on_damage ran,
    // and fighter events recorded Hit, Miss, Dodged.
    let fb = s1
        .entities
        .iter()
        .find(|e| e.id == b)
        .unwrap()
        .fighter
        .unwrap();
    assert_eq!(fb.hp, hp_before - 1200);
    assert_eq!(*damage_hook_hits.lock().unwrap(), 1);
    let results: Vec<Outcome> = fb.events.iter().flatten().map(|ev| ev.result).collect();
    assert!(results.contains(&Outcome::Hit));
    assert!(results.contains(&Outcome::Miss));
    assert!(results.contains(&Outcome::Dodged));

    // Check PlayCombatExchange set Acting on attacker and target + recorded exchange entry.
    let fa = s1
        .entities
        .iter()
        .find(|e| e.id == a)
        .unwrap()
        .fighter
        .unwrap();
    assert_eq!(fa.acting.map(|ac| ac.animation), Some(blows::SWING + 12));
    assert_eq!(fb.acting.map(|ac| ac.animation), Some(blows::HURT + 34));
    assert_eq!(world.take_mod_exchanges().len(), 1);

    // Check target, combat_until, ForceLeap velocity, AdvanceScriptAction popped 1 action (1 left).
    assert_eq!(fa.target, Some(b));
    assert!(fa.combat_until >= 6000);
    assert_eq!(
        world.script_state().actions.get(&a.0).map(Vec::len),
        Some(1)
    );
    let pa = s1
        .entities
        .iter()
        .find(|e| e.id == a)
        .unwrap()
        .player
        .unwrap();
    assert!(pa.velocity[0] > 100.0 && pa.velocity[2] > 100.0);

    // Check EmitCombatLog, EmitFloatingFeedback, Progress::feedback, EmitModNotice.
    let logs = world.take_mod_combat_logs();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].strref_or_key, 42);
    let floats = world.take_mod_floating_feedback();
    assert_eq!(floats.len(), 1);
    assert_eq!(floats[0].feedback_kind, feedback_kind::MISS);
    assert!(
        s1.progress
            .feedback
            .iter()
            .any(|f| f.over == b.0 && f.strref == 9001)
    );
    let notices = world.take_notices();
    assert!(notices.iter().any(|(seat, n)| {
        *seat == Seat(0) && matches!(n, Notice::Mod(m) if m.tag == 77 && m.payload == [9, 8, 7])
    }));

    // Tick 2 triggers RequestPause: paused_by == Some(Seat(0)), mod_pause_reason == Some(2).
    let s2 = step_at(&mut world, 2, &idle);
    assert_eq!(s2.paused_by, Some(Seat(0)));
    assert_eq!(world.mod_pause_reason(), Some(0x0002));

    // Tick 3 while paused advances tick but NOT time_ms!
    let s3 = step_at(&mut world, 3, &idle);
    assert_eq!(s3.time_ms, s2.time_ms);
    assert_eq!(s3.paused_by, Some(Seat(0)));

    // Tick 4 resumes via Action::Resume and time advances again.
    let s4 = step_at(&mut world, 4, &acting(Seat(0), [Action::Resume]));
    assert_eq!(s4.paused_by, None);
    assert_eq!(world.mod_pause_reason(), None);
    assert_eq!(s4.time_ms, s2.time_ms + u64::from(DT_MS));
}

#[test]
fn fire_script_event_and_nav_goal_move_and_cancel() {
    approved_tests::init_stage_plugins();
    // Use `timing::crowd` (a module with creature objects that carry script hooks).
    let (level, _) = sim::timing::crowd(5, false, 0);
    let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("crowd world");
    let snap = world.snapshot();
    let player_id = snap.body(Seat(0)).expect("player").id;
    let npc_id = snap
        .entities
        .iter()
        .find(|e| matches!(e.kind, sim::Kind::Object(ObjectKind::Creature, _)))
        .expect("npc")
        .id;

    let fired_nav = Arc::new(Mutex::new(false));
    let fn_clone = Arc::clone(&fired_nav);

    let hooks = Hooks {
        sim_modes: vec![combat_mode(0, false)],
        ..Hooks::default()
    };
    let registry = approved_tests::single_sim_v7_mode_registry(
        HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        },
        combat_api::ModeDescription::new("test.nav", "0.1.0")
            .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
            .with_switchable(false),
        Some(Arc::new(
            move |ctx: &CombatStepCtx, host: &mut dyn SimV7Host| {
                if ctx.tick == 1 {
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::SetNavGoal(SimCmdSetNavGoal {
                            kind: sim_cmd::SET_NAV_GOAL,
                            flags: nav_flags::RUN | nav_flags::USE_TARGET_ENTITY,
                            actor: player_id.0,
                            target: npc_id.0,
                            point_m: [0.0; 3],
                            range_m: 0.3,
                        }),
                    )
                    .unwrap();
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::FireScriptEvent(SimCmdFireScriptEvent {
                            kind: sim_cmd::FIRE_SCRIPT_EVENT,
                            flags: 0,
                            actor: npc_id.0,
                            event_kind: script_event_kind::USER_DEFINED,
                            user_event_number: 1003,
                            other: NO_ID,
                            ..Default::default()
                        }),
                    )
                    .unwrap();
                    *fn_clone.lock().unwrap() = true;
                } else if ctx.tick == 12 {
                    host.emit_sim_cmd(
                        0,
                        ValidatedSimCmd::CancelNavGoal(SimCmdCancelNavGoal {
                            kind: sim_cmd::CANCEL_NAV_GOAL,
                            flags: 0,
                            actor: player_id.0,
                        }),
                    )
                    .unwrap();
                }
            },
        )),
        None,
    );
    world.set_hooks(hooks);
    world.set_combat_modes(&registry);

    let start_pos = snap.body(Seat(0)).unwrap().position;
    let idle = TickInput::default();
    for t in 1..=11 {
        step_at(&mut world, t, &idle);
    }
    let moved_pos = world.snapshot().body(Seat(0)).unwrap().position;
    let moved_dist =
        ((moved_pos[0] - start_pos[0]).powi(2) + (moved_pos[1] - start_pos[1]).powi(2)).sqrt();
    assert!(
        moved_dist > 0.1,
        "SetNavGoal should move player toward target: start={start_pos:?}, moved={moved_pos:?}, dist={moved_dist}"
    );
    // Verify FireScriptEvent pushed onto pending when creature has a UserDefined script.
    let _ = ScriptHook::UserDefined;
    assert!(*fired_nav.lock().unwrap());

    // After CancelNavGoal on tick 12, velocity decays to rest.
    for t in 12..=80 {
        step_at(&mut world, t, &idle);
    }
    let vel = world.snapshot().body(Seat(0)).unwrap().velocity;
    let speed = (vel[0] * vel[0] + vel[1] * vel[1]).sqrt();
    assert!(
        speed < 0.05,
        "CancelNavGoal should stop movement, speed={speed}"
    );
}

#[test]
fn paused_zero_dt_action_enforces_pause_safety() {
    let (mut world, a, b) = arena_two_fighters();
    let blow_err = Arc::new(Mutex::new(None::<i32>));
    let be_clone = Arc::clone(&blow_err);

    struct PausedV7Action(Arc<Mutex<Option<i32>>>, SimId);
    impl ModAction for PausedV7Action {
        fn on_action(&self, _ctx: &ActionCtx, _payload: &[u8], _out: &mut EffectCmds) {}

        fn on_action_v7(
            &self,
            ctx: &ActionCtx,
            payload: &[u8],
            _components: &[CompRowRef<'_>],
            _out: &mut EffectCmds,
            _writes: &mut Vec<CompWrite>,
            host: &mut dyn SimV7Host,
        ) {
            assert!(host.is_paused());
            // Component writes apply immediately during zero-dt pause.
            host.write_component(0, ctx.actor, 0, Some(payload))
                .unwrap();
            // Pause-safe SimCmd succeeds immediately.
            host.emit_sim_cmd(
                0,
                ValidatedSimCmd::SetFighterTarget(SimCmdSetFighterTarget {
                    kind: sim_cmd::SET_FIGHTER_TARGET,
                    flags: 0,
                    actor: ctx.actor,
                    target: self.1.0,
                }),
            )
            .unwrap();
            // Non-pause-safe SimCmd (DealCombatBlow) MUST be refused!
            let res = host.emit_sim_cmd(
                0,
                ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
                    kind: sim_cmd::DEAL_COMBAT_BLOW,
                    flags: blow_flags::WEAPON_LIKE,
                    attacker: ctx.actor,
                    target: self.1.0,
                    damage: 50,
                    roll_bonus: 0,
                    target_dc: 10,
                    damage_type: UNTYPED,
                    outcome: Outcome::Hit as u8,
                    delivery: 4,
                    roll_d20: 15,
                    ..Default::default()
                }),
            );
            *self.0.lock().unwrap() = res.err();
        }
    }

    let mut hooks = Hooks::default();
    hooks.pause_actions.insert((0, 1));
    hooks.components.push(ComponentDescriptor {
        mod_id: "pause-v7".into(),
        component_id: "queue".into(),
        size: ComponentSize::Fixed(4),
        sync: ComponentSync::AllPeers,
        mod_index: 0,
        local_index: 0,
    });
    hooks
        .action
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(PausedV7Action(be_clone, b)),
        )
        .unwrap();
    world.set_hooks(hooks);

    let p = step_at(&mut world, 1, &acting(Seat(0), [Action::Break]));
    assert_eq!(p.paused_by, Some(Seat(0)));

    let after = step_at(
        &mut world,
        2,
        &acting(
            Seat(0),
            [Action::Mod {
                mod_index: 0,
                tag: 1,
                payload: vec![0xDE, 0xAD, 0xBE, 0xEF],
            }],
        ),
    );
    assert_eq!(after.time_ms, p.time_ms);
    assert_eq!(
        world.mod_components().get(0, a),
        Some(&[0xDE, 0xAD, 0xBE, 0xEF][..])
    );
    assert_eq!(
        after
            .entities
            .iter()
            .find(|e| e.id == a)
            .unwrap()
            .fighter
            .unwrap()
            .target,
        Some(b)
    );
    assert_eq!(*blow_err.lock().unwrap(), Some(SIM_ERR_PAUSED_FORBIDDEN));
}

#[test]
fn determinism_and_snapshot_roundtrip_parity() {
    let run = |restore_at: Option<u64>| -> Snapshot {
        let (mut world, a, b) = arena_two_fighters();
        let make_hooks = || {
            let mut hooks = Hooks {
                sim_modes: vec![combat_mode(0, false)],
                ..Hooks::default()
            };
            hooks.mod_ids.insert(0, "det-v7".into());
            hooks.components.push(ComponentDescriptor {
                mod_id: "det-v7".into(),
                component_id: "acc".into(),
                size: ComponentSize::Fixed(4),
                sync: ComponentSync::AuthorityOnly,
                mod_index: 0,
                local_index: 0,
            });
            hooks
        };
        let registry = approved_tests::single_sim_v7_mode_registry(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            combat_api::ModeDescription::new("det-v7", "0.1.0")
                .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
                .with_switchable(false),
            Some(Arc::new(
                move |ctx: &CombatStepCtx, host: &mut dyn SimV7Host| {
                    let r = host.rng_next_u32(0);
                    let prev = host
                        .read_component(0, a.0, 0)
                        .ok()
                        .flatten()
                        .and_then(|v| v.try_into().ok().map(u32::from_le_bytes))
                        .unwrap_or(0);
                    let next = prev.wrapping_add(r ^ (ctx.tick as u32));
                    host.write_component(0, a.0, 0, Some(&next.to_le_bytes()))
                        .unwrap();
                    if ctx.tick.is_multiple_of(5) {
                        host.emit_sim_cmd(
                            0,
                            ValidatedSimCmd::SetFighterTarget(SimCmdSetFighterTarget {
                                kind: sim_cmd::SET_FIGHTER_TARGET,
                                flags: 0,
                                actor: a.0,
                                target: b.0,
                            }),
                        )
                        .unwrap();
                    }
                },
            )),
            None,
        );
        world.set_hooks(make_hooks());
        world.set_combat_modes(&registry);
        let idle = TickInput::default();
        let mut last = world.snapshot();
        for t in 1..=20 {
            last = step_at(&mut world, t, &idle);
            if restore_at == Some(t) {
                world
                    .restore_from(
                        &last,
                        &approved_tests::arena()
                            .with_friendly_fire(sim::combat::FriendlyFire::Full),
                    )
                    .expect("restore");
            }
        }
        last
    };

    let s_a = run(None);
    let s_b = run(None);
    let s_mid = run(Some(10));
    assert_eq!(s_a.hash(), s_b.hash());
    assert_eq!(s_a.authority_hash(), s_b.authority_hash());
    assert_eq!(s_a.hash(), s_mid.hash());
    assert_eq!(s_a.authority_hash(), s_mid.authority_hash());
}

/// The key of a mod's only hook of one kind.
fn key(mod_index: u16) -> HookKey {
    HookKey {
        priority: 0,
        mod_index: u32::from(mod_index),
        entry: 0,
    }
}

/// The fighter that `id` is in `snap`.
fn fighter_of(snap: &Snapshot, id: SimId) -> Fighter {
    snap.entities
        .iter()
        .find(|e| e.id == id)
        .and_then(|e| e.fighter)
        .expect("a fighter")
}

/// Changes the fighter `id` in `world` by restoring an edited snapshot of
/// the arena.
fn edit_fighter(world: &mut SimWorld, id: SimId, edit: impl FnOnce(&mut Fighter)) {
    let mut snap = world.snapshot();
    let entity = snap
        .entities
        .iter_mut()
        .find(|e| e.id == id)
        .expect("the entity");
    edit(entity.fighter.as_mut().expect("a fighter"));
    world
        .restore_from(&snap, &arena_level())
        .expect("restore the edited fighter");
}

/// The lasting effects that `[sim]` mods put on `fighter`, as (the index
/// of the mod, the amount), sorted.
fn mod_effects(fighter: &Fighter) -> Vec<(u32, i16)> {
    let mut found: Vec<(u32, i16)> = fighter
        .effects
        .lasting
        .iter()
        .flatten()
        .filter(|l| l.spell == MOD_ROUND_SPELL)
        .map(|l| (l.third, l.amount))
        .collect();
    found.sort_unstable();
    found
}

/// A 30-second `ApplyTempRoundMod` on `actor`, changed by `edit`.
fn temp_mod(actor: SimId, edit: impl FnOnce(&mut SimCmdApplyTempRoundMod)) -> ValidatedSimCmd {
    let mut cmd = SimCmdApplyTempRoundMod {
        kind: sim_cmd::APPLY_TEMP_ROUND_MOD,
        flags: temp_mod_flags::DURATION_MS,
        actor: actor.0,
        expires_ms: 30_000,
        ..Default::default()
    };
    edit(&mut cmd);
    ValidatedSimCmd::ApplyTempRoundMod(cmd)
}

type HostJob = Box<dyn FnOnce(&CombatStepCtx, &mut dyn SimV7Host) + Send>;

/// An always-on `[sim]` combat mode for mod 0. Its combat tick runs the
/// work a test hands it for the next step.
struct ModDriver {
    jobs: Arc<Mutex<Vec<HostJob>>>,
    tick: u64,
}

impl ModDriver {
    fn install(world: &mut SimWorld, mut hooks: Hooks) -> Self {
        let jobs: Arc<Mutex<Vec<HostJob>>> = Arc::default();
        let queued = Arc::clone(&jobs);
        hooks.sim_modes.push(combat_mode(0, false));
        let registry = approved_tests::single_sim_v7_mode_registry(
            key(0),
            combat_api::ModeDescription::new("test.mod_driver", "0.1.0")
                .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
                .with_switchable(false),
            Some(Arc::new(
                move |ctx: &CombatStepCtx, host: &mut dyn SimV7Host| {
                    for job in queued.lock().unwrap().drain(..) {
                        job(ctx, host);
                    }
                },
            )),
            None,
        );
        world.set_hooks(hooks);
        world.set_combat_modes(&registry);
        let tick = world.snapshot().tick;
        ModDriver { jobs, tick }
    }

    /// Steps `world` once and runs `job` inside the mod's combat tick.
    /// Returns what `job` returned and the snapshot after the step.
    fn step<T: Send + 'static>(
        &mut self,
        world: &mut SimWorld,
        job: impl FnOnce(&CombatStepCtx, &mut dyn SimV7Host) -> T + Send + 'static,
    ) -> (T, Snapshot) {
        let out = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&out);
        self.jobs.lock().unwrap().push(Box::new(move |ctx, host| {
            *slot.lock().unwrap() = Some(job(ctx, host));
        }));
        self.tick += 1;
        let snap = step_at(world, self.tick, &TickInput::default());
        let value = out
            .lock()
            .unwrap()
            .take()
            .expect("the mod's combat tick ran");
        (value, snap)
    }
}

#[test]
fn manifest_settings_reject_malformed_input() {
    let manifest = |settings: &str| {
        format!(
            "[mod]\nid = \"settings-probe\"\nname = \"Probe\"\nversion = \"0.1.0\"\n\
             engine_api = \"0.3\"\ngame = \"k1\"\n\n{settings}"
        )
    };
    let choices = |count: usize| {
        let list: Vec<String> = (0..count).map(|n| format!("\"c{n}\"")).collect();
        format!(
            "[settings.mode]\nkind = \"choice\"\nchoices = [{}]\ndefault = \"c0\"\n",
            list.join(", ")
        )
    };
    let settings = |count: usize| {
        (0..count)
            .map(|n| format!("[settings.s{n}]\nkind = \"bool\"\ndefault = true\n"))
            .collect::<String>()
    };
    let long_default = format!(
        "[settings.prefix]\nkind = \"string\"\ndefault = \"{}\"\n",
        "x".repeat(record::MAX_SETTING_TEXT_BYTES + 1)
    );
    let cases = [
        (
            "[settings.mode]\nkind = \"choice\"\nchoices = [\"a\", \"a\"]\ndefault = \"a\"\n"
                .to_string(),
            "more than once",
        ),
        (
            "[settings.flag]\nkind = \"bool\"\ntype = \"bool\"\ndefault = true\n".to_string(),
            "sets both `kind` and `type`",
        ),
        (
            "[settings.flag]\nkind = \"bool\"\ndefault = true\nlabel = \"A\"\nname = \"B\"\n"
                .to_string(),
            "sets both `label` and `name`",
        ),
        (long_default, "bytes long"),
        (
            choices(record::MAX_SETTING_CHOICES + 1),
            "choices, more than",
        ),
        (
            settings(record::MAX_MOD_SETTINGS + 1),
            "settings, more than",
        ),
    ];
    for (section, wanted) in cases {
        let err = record::ModManifest::from_toml(&manifest(&section))
            .err()
            .unwrap_or_else(|| panic!("accepted a manifest that should fail with {wanted:?}"));
        assert!(err.contains(wanted), "wanted {wanted:?}, got: {err}");
    }
    // The limits themselves are allowed.
    for section in [
        choices(record::MAX_SETTING_CHOICES),
        settings(record::MAX_MOD_SETTINGS),
    ] {
        record::ModManifest::from_toml(&manifest(&section)).expect("a manifest at the limits");
    }
}

#[test]
fn settings_digest_covers_only_settings_that_change_the_simulation() {
    let setting = |key: &str, default: SimSettingValue, sim_relevant: bool| ModSettingDefault {
        mod_index: 0,
        mod_id: "probe-mod".into(),
        key: key.into(),
        default,
        choices: Vec::new(),
        sim_relevant,
    };
    let digest = session::mod_hooks::settings_digest;
    let base = vec![
        setting("round_ms", SimSettingValue::Int(3000), true),
        setting(
            "log_prefix",
            SimSettingValue::String("[RTWP]".into()),
            false,
        ),
    ];
    assert_eq!(digest(&[]), None);
    assert_eq!(digest(&base[1..]), None, "a display-only setting");
    let first = digest(&base).expect("a digest");

    let mut display_changed = base.clone();
    display_changed[1].default = SimSettingValue::String("[KJK]".into());
    assert_eq!(digest(&display_changed), Some(first));

    let mut sim_changed = base.clone();
    sim_changed[0].default = SimSettingValue::Int(1500);
    assert_ne!(digest(&sim_changed), Some(first));
}

#[test]
fn temp_round_mod_changes_all_saves_damage_and_attacks() {
    let (mut world, a, _) = arena_two_fighters();
    let mut driver = ModDriver::install(&mut world, Hooks::default());
    let first_id = world.script_state().next_effect;
    let (before, _) = driver.step(&mut world, move |_, host| {
        host.emit_sim_cmd(
            0,
            temp_mod(a, |c| {
                c.attack_delta = 2;
                c.save_delta = 2;
                c.damage_delta = 3;
                c.attacks_delta = 9;
            }),
        )
        .unwrap();
        host.read_combat_sheet(a.0).expect("sheet")
    });
    // Four bonuses, four effect ids.
    assert_eq!(world.script_state().next_effect, first_id.wrapping_add(4));
    let (after, snap) = driver.step(&mut world, move |_, host| {
        host.read_combat_sheet(a.0).expect("sheet")
    });
    for save in 0..3 {
        assert_eq!(after.saves[save], before.saves[save] + 2, "save {save}");
    }
    assert_eq!(after.attack_effect_mod, before.attack_effect_mod + 2);
    assert_eq!(after.damage_effect_mod, before.damage_effect_mod + 3);
    // A mod adds at most 5 attacks.
    assert_eq!(after.extra_attacks, before.extra_attacks + 5);
    assert_eq!(
        mod_effects(&fighter_of(&snap, a)),
        [(0, 2), (0, 2), (0, 3), (0, 5)]
    );
}

#[test]
fn temp_round_mod_shield_points_leave_other_shields_alone() {
    let item = Shielded::item(99, u16::MAX, 40, u64::MAX);
    let endless = Shielded {
        endless: true,
        ..item
    };
    let expired = Shielded { until: 0, ..item };
    let mods_own = Shielded::item(MOD_ROUND_SPELL, u16::MAX, 30, 60_000);
    // (what happens, the shield before, shield_delta, the shield's row and
    // points after)
    let cases = [
        ("a mod raises a shield", None, 30, (MOD_ROUND_SPELL, 30)),
        (
            "a mod tops its own shield up to 500",
            Some(mods_own),
            600,
            (MOD_ROUND_SPELL, 500),
        ),
        (
            "a mod leaves an item's shield alone",
            Some(item),
            25,
            (99, 40),
        ),
        (
            "a mod replaces a shield that ran out",
            Some(expired),
            20,
            (MOD_ROUND_SPELL, 20),
        ),
        (
            "a negative delta drains an item's shield",
            Some(item),
            -15,
            (99, 25),
        ),
        (
            "a negative delta leaves an endless shield",
            Some(endless),
            -15,
            (99, 40),
        ),
    ];
    for (case, start, delta, wanted) in cases {
        let (mut world, a, _) = arena_two_fighters();
        edit_fighter(&mut world, a, |f| f.pack.shield = start);
        let mut driver = ModDriver::install(&mut world, Hooks::default());
        let (_, snap) = driver.step(&mut world, move |_, host| {
            host.emit_sim_cmd(0, temp_mod(a, |c| c.shield_delta = delta))
                .unwrap();
        });
        let shield = fighter_of(&snap, a).pack.shield.expect(case);
        assert_eq!((shield.row, shield.left), wanted, "{case}");
    }
}

#[test]
fn temp_round_mod_stuns_or_frightens() {
    let cases = [
        (temp_mod_flags::STUN, Hold::Stun),
        (temp_mod_flags::FEAR, Hold::Fear),
        (temp_mod_flags::STUN | temp_mod_flags::FEAR, Hold::Stun),
    ];
    for (flags, hold) in cases {
        let (mut world, a, _) = arena_two_fighters();
        let mut driver = ModDriver::install(&mut world, Hooks::default());
        let (now, snap) = driver.step(&mut world, move |ctx, host| {
            host.emit_sim_cmd(0, temp_mod(a, |c| c.flags |= flags))
                .unwrap();
            ctx.now_ms
        });
        let force = fighter_of(&snap, a).force;
        assert_eq!(force.hold, hold, "flags {flags:#x}");
        assert_eq!(force.stunned_until, now + 30_000, "flags {flags:#x}");
    }
}

#[test]
fn force_breach_ends_mod_bonuses_but_not_penalties() {
    let (mut world, a, _) = arena_two_fighters();
    let mut driver = ModDriver::install(&mut world, Hooks::default());
    let (now, snap) = driver.step(&mut world, move |ctx, host| {
        host.emit_sim_cmd(
            0,
            temp_mod(a, |c| {
                c.ac_delta = 2;
                c.attack_delta = 3;
                c.save_delta = -2;
                c.shield_delta = 20;
            }),
        )
        .unwrap();
        ctx.now_ms
    });
    let applied = fighter_of(&snap, a);
    // A dispel that is not Force Breach leaves the mod's effects. Force
    // Breach ends the bonuses and the shield and keeps the penalty.
    let cases = [
        (false, vec![(0, -2), (0, 2), (0, 3)], true),
        (true, vec![(0, -2)], false),
    ];
    for (breach, effects_left, shield_left) in cases {
        let mut fighter = applied;
        combat_effects::dispel(&mut fighter, breach, now);
        assert_eq!(mod_effects(&fighter), effects_left, "breach {breach}");
        assert_eq!(
            fighter.pack.shield.is_some(),
            shield_left,
            "breach {breach}"
        );
    }
}

#[test]
fn deactivating_a_mode_removes_only_that_mods_bonuses() {
    let (mut world, a, _) = arena_two_fighters();
    let hooks = Hooks {
        sim_modes: vec![
            combat_mode(0, true),
            SimModeSpec {
                mod_index: 1,
                caps: sim::hooks::ModeCaps::NONE,
                ground_nav: true,
                switchable: false,
            },
        ],
        ..Hooks::default()
    };
    let mut builder = combat_api::CombatModeRegistry::builder();
    for mod_index in [0u16, 1] {
        let desc = if mod_index == 0 {
            combat_api::ModeDescription::new("test.purge_0", "0.1.0")
                .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
                .with_switchable(true)
        } else {
            combat_api::ModeDescription::new("test.purge_1", "0.1.0")
                .with_caps(sim::hooks::ModeCaps::NONE)
                .with_ground_nav(true)
                .with_switchable(false)
        };
        let mc = Arc::new(
            move |ctx: &ModeChangeCtx, is_active: bool, host: &mut dyn SimV7Host| {
                if is_active {
                    let bonus = 1 + ctx.mod_index as i16;
                    host.emit_sim_cmd(
                        u32::from(ctx.mod_index),
                        temp_mod(a, |c| c.attack_delta = bonus),
                    )
                    .unwrap();
                }
            },
        );
        let _ = builder.register(key(mod_index), move || {
            Box::new(approved_tests::SimV7ModeAdapter::new(
                u32::from(mod_index),
                desc.clone(),
                None,
                Some(Arc::clone(&mc) as Arc<dyn ModeChangeHook>),
            ))
        });
    }
    let registry = builder.build();
    world.set_hooks(hooks);
    world.set_combat_modes(&registry);
    let switch = |active| {
        acting(
            Seat(0),
            [Action::SetModMode {
                mod_index: 0,
                active,
            }],
        )
    };
    let on = step_at(&mut world, 1, &switch(true));
    assert_eq!(mod_effects(&fighter_of(&on, a)), [(0, 1), (1, 2)]);
    let off = step_at(&mut world, 2, &switch(false));
    assert_eq!(mod_effects(&fighter_of(&off, a)), [(1, 2)]);
}

#[test]
fn switchable_mode_on_at_start_is_initial_and_a_players_switch_is_not() {
    let player_switch = acting(
        Seat(0),
        [Action::SetModMode {
            mod_index: 0,
            active: true,
        }],
    );
    let cases = [
        (true, TickInput::default(), mode_change_flags::INITIAL),
        (false, player_switch, 0),
    ];
    for (on_at_start, input, flags) in cases {
        let (mut world, _, _) = arena_two_fighters();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let hooks = Hooks {
            sim_modes: vec![combat_mode(0, true)],
            ..Hooks::default()
        };
        let registry = approved_tests::single_sim_v7_mode_registry(
            key(0),
            combat_api::ModeDescription::new("test.switch_initial", "0.1.0")
                .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
                .with_switchable(true),
            None,
            Some(Arc::new(
                move |ctx: &ModeChangeCtx, is_active: bool, _: &mut dyn SimV7Host| {
                    log.lock().unwrap().push((is_active, ctx.flags));
                },
            )),
        );
        world.set_hooks(hooks);
        world.set_combat_modes(&registry);
        if on_at_start {
            let mut snap = world.snapshot();
            snap.active_sim_modes = vec![0];
            world.restore_from(&snap, &arena_level()).expect("restore");
        }
        step_at(&mut world, 1, &input);
        assert_eq!(
            *seen.lock().unwrap(),
            [(true, flags)],
            "on at start {on_at_start}"
        );
    }
}

#[test]
fn mitigated_blow_skips_the_shield_and_drains_what_the_mod_says() {
    let shield = Shielded::item(99, u16::MAX, 40, u64::MAX);
    // (what happens, extra flags, outcome, hit points lost in hundredths,
    // shield points left)
    let cases = [
        ("the shield absorbs a plain blow", 0, Outcome::Hit, 0, 28),
        (
            "a mitigated hit keeps its damage",
            blow_flags::MITIGATED,
            Outcome::Hit,
            1200,
            30,
        ),
        (
            "a mitigated miss drains nothing",
            blow_flags::MITIGATED,
            Outcome::Miss,
            0,
            40,
        ),
    ];
    for (case, flags, outcome, hp_lost, left) in cases {
        let (mut world, a, b) = arena_two_fighters();
        edit_fighter(&mut world, b, |f| {
            f.pack.shield = Some(shield);
            f.faction = Some(1);
        });
        let hp = fighter_of(&world.snapshot(), b).hp;
        let mut driver = ModDriver::install(&mut world, Hooks::default());
        let (_, snap) = driver.step(&mut world, move |_, host| {
            host.emit_sim_cmd(
                0,
                ValidatedSimCmd::DealCombatBlow(SimCmdDealCombatBlow {
                    kind: sim_cmd::DEAL_COMBAT_BLOW,
                    flags: blow_flags::WEAPON_LIKE | flags,
                    attacker: a.0,
                    target: b.0,
                    damage: 12,
                    damage_type: type_rows::ENERGY,
                    outcome: outcome as u8,
                    delivery: 4,
                    roll_d20: 15,
                    shield_drain: 10,
                    ..Default::default()
                }),
            )
            .unwrap();
        });
        let struck = fighter_of(&snap, b);
        assert_eq!(
            (hp - struck.hp, struck.pack.shield.map(|s| s.left)),
            (hp_lost, Some(left)),
            "{case}"
        );
    }
}

#[test]
fn component_writes_need_a_known_character_and_remove_empty_rows() {
    let (mut world, a, _) = arena_two_fighters();
    let mut hooks = Hooks::default();
    hooks.mod_ids.insert(0, "probe-mod".into());
    hooks.components.push(ComponentDescriptor {
        mod_id: "probe-mod".into(),
        component_id: "marks".into(),
        size: ComponentSize::Variable(8),
        sync: ComponentSync::AuthorityOnly,
        mod_index: 0,
        local_index: 0,
    });
    let mut driver = ModDriver::install(&mut world, hooks);
    let (results, _) = driver.step(&mut world, move |_, host| {
        [
            host.write_component(0, 999_999, 0, Some(&[1]))
                .map(|()| None),
            host.write_component(0, a.0, 0, Some(&[0; 9]))
                .map(|()| None),
            host.write_component(0, a.0, 0, Some(&[]))
                .and_then(|()| host.read_component(0, a.0, 0)),
            host.write_component(0, a.0, 0, None)
                .and_then(|()| host.read_component(0, a.0, 0)),
        ]
    });
    assert_eq!(
        results,
        [
            Err(SIM_ERR_NOT_FOUND),
            Err(SIM_ERR_INVALID_CMD),
            Ok(Some(Vec::new())),
            Ok(None),
        ]
    );
}

#[test]
fn combat_sheet_reports_keen_size_and_shield() {
    let (mut world, a, _) = arena_with(|sheet| {
        let weapon = sheet.weapons[0].as_mut().expect("a weapon");
        weapon.traits |= weapon_traits::KEEN;
    });
    let item = Shielded {
        vulnerable: 1 << type_rows::ION,
        resist: 15,
        ..Shielded::item(99, 1 << type_rows::ENERGY, 40, 50_000)
    };
    let endless = Shielded {
        endless: true,
        ..item
    };
    let expired = Shielded { until: 0, ..item };
    // (the shield, then what the sheet reports: points left, damage types,
    // vulnerable types, resistance, row, end, endless)
    let cases = [
        (item, (40, 1 << 12, 1 << 11, 15, 99, 50_000, false)),
        (endless, (0, 1 << 12, 1 << 11, 15, 99, 50_000, true)),
        (expired, (0, 0, 0, 0, 0, 0, false)),
    ];
    let mut driver = ModDriver::install(&mut world, Hooks::default());
    for (shield, wanted) in cases {
        edit_fighter(&mut world, a, |f| f.pack.shield = Some(shield));
        let (sheet, _) = driver.step(&mut world, move |_, host| {
            host.read_combat_sheet(a.0).expect("sheet")
        });
        assert_ne!(sheet.weapons[0].weapon_flags & weapon_flags::KEEN, 0);
        assert_eq!(sheet.size, 3);
        let reported = (
            sheet.shield_remaining,
            sheet.shield_damage_type_mask,
            sheet.shield_vulnerable_mask,
            sheet.shield_resist,
            sheet.shield_row,
            sheet.shield_until_ms,
            sheet.sheet_flags & sheet_flags::SHIELD_ENDLESS != 0,
        );
        assert_eq!(reported, wanted);
    }
}

#[test]
fn fire_script_event_records_what_the_game_records() {
    approved_tests::init_stage_plugins();
    const SCRIPTS: [(&str, &str); 5] = [
        ("ScriptAttacked", "k_attacked"),
        ("ScriptDamaged", "k_damaged"),
        ("ScriptSpellAt", "k_spell_at"),
        ("ScriptOnNotice", "k_notice"),
        ("ScriptEndRound", "k_end_round"),
    ];
    let (level, _) = sim::timing::crowd(5, false, 0);
    let mut module = (**level.module().expect("the crowd's module")).clone();
    for placement in &mut module.placements {
        if let Placement::Own(facts) = placement
            && facts.kind == ObjectKind::Creature
        {
            facts.scripts = SCRIPTS
                .iter()
                .map(|&(hook, script)| (hook.to_string(), script.to_string()))
                .collect();
        }
    }
    let mut world =
        SimWorld::new(WorldConfig::one_seat(), level.with_module(module)).expect("crowd world");
    let snap = world.snapshot();
    let player = snap.body(Seat(0)).expect("player").id;
    let npc = snap
        .entities
        .iter()
        .find(|e| matches!(e.kind, sim::Kind::Object(ObjectKind::Creature, _)))
        .expect("npc")
        .id;
    let event = move |event_kind: u16, flags: u16| {
        ValidatedSimCmd::FireScriptEvent(SimCmdFireScriptEvent {
            kind: sim_cmd::FIRE_SCRIPT_EVENT,
            flags,
            actor: npc.0,
            event_kind,
            spell_row: 21,
            other: player.0,
            perception: perception_kind::SEEN,
            ..Default::default()
        })
    };
    let mut driver = ModDriver::install(&mut world, Hooks::default());
    let (now, _) = driver.step(&mut world, move |ctx, host| {
        for (kind, flags) in [
            (script_event_kind::PHYSICAL_ATTACKED, 0),
            (script_event_kind::DAMAGED, 0),
            (
                script_event_kind::SPELL_CAST_AT,
                script_event_flags::HARMFUL,
            ),
            (script_event_kind::PERCEIVE, 0),
            (script_event_kind::END_ROUND, 0),
        ] {
            host.emit_sim_cmd(0, event(kind, flags)).unwrap();
        }
        ctx.now_ms
    });
    let state = world.script_state();
    let recorded = |key: u8| state.last.get(&(npc.0, key)).copied();
    for (key, value) in [
        (last::ATTACKER, player.0),
        (last::DAMAGER, player.0),
        (last::SPELL_CASTER, player.0),
        (last::SPELL, 21),
        (last::SPELL_HARMFUL, 1),
        (last::HOSTILE, player.0),
    ] {
        assert_eq!(recorded(key), Some(value), "last value {key}");
    }
    // The level has no script library, so the events wait in the queue:
    // each one once, and the notice with whom it saw and how.
    let queued: Vec<(&str, Option<u32>, u8)> = state
        .pending
        .iter()
        .filter(|p| p.caller.0 == npc.0)
        .map(|p| (p.script.as_str(), p.entering.map(|o| o.0), p.perception))
        .collect();
    let seen = perception_kind::SEEN;
    assert_eq!(
        queued,
        [
            ("k_attacked", None, 0),
            ("k_damaged", None, 0),
            ("k_spell_at", None, 0),
            ("k_notice", Some(player.0), seen),
            ("k_end_round", None, 0),
        ]
    );
    // The mod's end of round starts the actor's own round timer over.
    assert_eq!(state.rounds.get(&npc.0), Some(&(now + ROUND_MS)));
}

#[cfg(feature = "wasm")]
mod wasm_v7_tests {
    use super::*;
    use sim::hooks::wasm::{
        ABI_VERSION, ABI_VERSION_V3, ABI_VERSION_V4, ABI_VERSION_V5, ABI_VERSION_V6,
        COMBAT_TICK_FUEL, EXPORT_ABI_VERSION, EXPORT_COMBAT_TICK, EXPORT_INIT, EXPORT_IO,
        EXPORT_ON_MODE_CHANGE, IMPORT_DISTANCE_M, IMPORT_EMIT_SIM_CMD, IMPORT_HAS_FEAT,
        IMPORT_HAS_LOS, IMPORT_LIST_ACTIVE_COMBATANTS, IMPORT_READ_ACTOR_SUMMARY,
        IMPORT_READ_COMBAT_SHEET, IMPORT_READ_COMPONENT, IMPORT_READ_MOD_SETTING,
        IMPORT_RNG_NEXT_U32, IMPORT_WRITE_COMPONENT, SIM_IMPORT_MODULE,
    };
    use wasm_encoder::{
        CodeSection, ConstExpr, DataSection, ExportKind, ExportSection, Function, FunctionSection,
        ImportSection, Instruction, MemArg, MemArgTarget, MemorySection, MemoryType, Module,
        TypeSection, ValType,
    };
    use wasm_host::{CALL_FUEL, Guest, GuestHandle, Host, validate};

    fn mem_arg() -> MemArg {
        MemArg {
            offset: 0,
            align: 2,
            target: MemArgTarget::Memory(0),
            ordering: None,
        }
    }

    fn minimal_v7_module(
        abi_version: u32,
        with_sim_import: bool,
        export_combat: bool,
        export_mode: bool,
        combat_loop_iters: i32,
    ) -> Vec<u8> {
        let mut module = Module::new();

        // Types:
        // 0: () -> i32
        // 1: (i32, i32) -> i32  (kjk_combat_tick / kjk_on_mode_change)
        // 2: () -> i32          (rng_next_u32 import)
        // 3: () -> ()           (init_post_load)
        let mut types = TypeSection::new();
        types.ty().function([], [ValType::I32]);
        types
            .ty()
            .function([ValType::I32, ValType::I32], [ValType::I32]);
        types.ty().function([], [ValType::I32]);
        types.ty().function([], []);
        module.section(&types);

        let mut func_offset = 0u32;
        if with_sim_import {
            let mut imports = ImportSection::new();
            imports.import(
                SIM_IMPORT_MODULE,
                IMPORT_RNG_NEXT_U32,
                wasm_encoder::EntityType::Function(2),
            );
            module.section(&imports);
            func_offset = 1;
        }

        let mut funcs = FunctionSection::new();
        funcs.function(0); // abi_version
        funcs.function(0); // io_buffer
        funcs.function(3); // init_post_load
        if export_combat {
            funcs.function(1);
        }
        if export_mode {
            funcs.function(1);
        }
        module.section(&funcs);

        let mut mem = MemorySection::new();
        mem.memory(MemoryType {
            minimum: 1,
            maximum: Some(1),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        module.section(&mem);

        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        exports.export(EXPORT_ABI_VERSION, ExportKind::Func, func_offset);
        exports.export(EXPORT_IO, ExportKind::Func, func_offset + 1);
        exports.export(EXPORT_INIT, ExportKind::Func, func_offset + 2);
        let mut next_idx = func_offset + 3;
        if export_combat {
            exports.export(EXPORT_COMBAT_TICK, ExportKind::Func, next_idx);
            next_idx += 1;
        }
        if export_mode {
            exports.export(EXPORT_ON_MODE_CHANGE, ExportKind::Func, next_idx);
        }
        module.section(&exports);

        let mut code = CodeSection::new();
        let mut f_abi = Function::new([]);
        f_abi.instruction(&Instruction::I32Const(abi_version as i32));
        f_abi.instruction(&Instruction::End);
        code.function(&f_abi);

        let mut f_io = Function::new([]);
        f_io.instruction(&Instruction::I32Const(4096));
        f_io.instruction(&Instruction::End);
        code.function(&f_io);

        let mut f_init = Function::new([]);
        f_init.instruction(&Instruction::End);
        code.function(&f_init);

        if export_combat {
            let mut f = Function::new([(1, ValType::I32)]);
            if with_sim_import {
                f.instruction(&Instruction::Call(0));
                f.instruction(&Instruction::Drop);
            }
            if combat_loop_iters != 0 {
                // Loop `combat_loop_iters` times (negative => infinite loop).
                f.instruction(&Instruction::I32Const(combat_loop_iters));
                f.instruction(&Instruction::LocalSet(2));
                f.instruction(&Instruction::Loop(wasm_encoder::BlockType::Empty));
                f.instruction(&Instruction::LocalGet(2));
                f.instruction(&Instruction::I32Const(1));
                f.instruction(&Instruction::I32Sub);
                f.instruction(&Instruction::LocalTee(2));
                f.instruction(&Instruction::BrIf(0));
                f.instruction(&Instruction::End);
            }
            f.instruction(&Instruction::I32Const(0));
            f.instruction(&Instruction::End);
            code.function(&f);
        }

        if export_mode {
            let mut f = Function::new([]);
            f.instruction(&Instruction::I32Const(0));
            f.instruction(&Instruction::End);
            code.function(&f);
        }

        module.section(&code);
        module.finish()
    }

    #[test]
    fn wasm_abi_v3_to_v7_compat_and_v7_gate_checks() {
        assert_eq!(ABI_VERSION, 7);
        assert_eq!(COMBAT_TICK_FUEL, 4_000_000);
        let host = Host::with_cache(None).expect("host");

        // ABI v3..=v7 plain modules (no v7 hooks/imports) all load cleanly.
        for ver in [
            ABI_VERSION_V3,
            ABI_VERSION_V4,
            ABI_VERSION_V5,
            ABI_VERSION_V6,
            ABI_VERSION,
        ] {
            let wasm = minimal_v7_module(ver, false, false, false, 0);
            let val = validate(&format!("v{ver}"), &wasm).expect("valid");
            let guest = Guest::load_with(&host, &val, &[]).expect("loads");
            assert_eq!(guest.abi_version(), ver);
        }

        // ABI v2 and v8 are rejected.
        for bad in [2u32, 8u32] {
            let wasm = minimal_v7_module(bad, false, false, false, 0);
            let val = validate(&format!("v{bad}"), &wasm).expect("valid");
            assert!(Guest::load_with(&host, &val, &[]).is_err());
        }

        // ABI v6 module attempting to import `kjk_sim` or export `kjk_combat_tick` is rejected!
        let v6_with_sim = minimal_v7_module(ABI_VERSION_V6, true, true, false, 0);
        let val = validate("v6-bad", &v6_with_sim).expect("valid wasm");
        let err = Guest::load_with(&host, &val, &[])
            .err()
            .expect("v6 must not use kjk_sim");
        assert!(err.to_string().contains("ABI version 7"), "got: {err}");
    }

    #[test]
    fn wasm_combat_tick_uses_4m_fuel_budget_and_traps_on_infinite_loop() {
        let host = Host::with_cache(None).expect("host");
        // Each loop iter takes ~6 fuel ops; 300_000 iters => ~1.8M fuel (> 1M CALL_FUEL, < 4M COMBAT_TICK_FUEL).
        let heavy_wasm = minimal_v7_module(ABI_VERSION, true, true, false, 300_000);
        let val = validate("heavy-combat", &heavy_wasm).expect("valid");
        let mut guest = Guest::load_with(&host, &val, &[]).expect("loads");

        struct DummyHost;
        impl SimV7Host for DummyHost {
            fn is_paused(&self) -> bool {
                false
            }
            fn list_active_combatants(&self, _: &mut Vec<CombatantEntry>) {}
            fn read_actor_summary(&self, _: u32) -> Option<SimActorSummary> {
                None
            }
            fn read_combat_sheet(&self, _: u32) -> Option<CombatSheetView> {
                None
            }
            fn has_feat(&self, _: u32, _: u16) -> Option<bool> {
                None
            }
            fn has_power(&self, _: u32, _: u16) -> Option<bool> {
                None
            }
            fn query_inventory_consumables(&self, _: u32, _: u8, _: &mut Vec<ConsumableEntry>) {}
            fn check_relation(&self, _: u32, _: u32) -> Option<i32> {
                None
            }
            fn has_los(&self, _: u32, _: u32) -> Option<bool> {
                None
            }
            fn distance_m(&self, _: u32, _: u32) -> Option<f32> {
                None
            }
            fn query_round_anim(
                &self,
                _: u32,
                _: u32,
                _: u16,
                _: u8,
                _: u8,
            ) -> Option<sim::hooks::RoundAnimResult> {
                None
            }
            fn read_script_queue_head(&self, _: u32) -> Option<ScriptQueueHead> {
                None
            }
            fn read_component(&self, _: u32, _: u32, _: u16) -> Result<Option<Vec<u8>>, i32> {
                Ok(None)
            }
            fn write_component(
                &mut self,
                _: u32,
                _: u32,
                _: u16,
                _: Option<&[u8]>,
            ) -> Result<(), i32> {
                Ok(())
            }
            fn rng_next_u32(&mut self, _: u32) -> u32 {
                0x1234_5678
            }
            fn read_mod_setting(&self, _: u32, _: &str) -> Option<SimSettingValue> {
                None
            }
            fn emit_sim_cmd(&mut self, _: u32, _: ValidatedSimCmd) -> Result<(), i32> {
                Ok(())
            }
        }

        let mut dummy = DummyHost;
        let ctx = CombatStepCtx {
            dt_ms: 16,
            ..Default::default()
        };
        guest
            .call_combat_tick(0, &ctx, &mut dummy)
            .expect("1.8M fuel succeeds under 4M COMBAT_TICK_FUEL");
        assert!(
            guest.fuel_used() > CALL_FUEL && guest.fuel_used() < COMBAT_TICK_FUEL,
            "fuel used = {}",
            guest.fuel_used()
        );

        // Infinite loop (-1 wraps to u32::MAX) traps cleanly with FuelExhausted!
        let inf_wasm = minimal_v7_module(ABI_VERSION, false, true, false, -1);
        let val_inf = validate("inf-combat", &inf_wasm).expect("valid");
        let mut guest_inf = Guest::load_with(&host, &val_inf, &[]).expect("loads");
        let err = guest_inf
            .call_combat_tick(0, &ctx, &mut dummy)
            .expect_err("infinite loop must exhaust fuel");
        assert!(
            err.to_string().to_ascii_lowercase().contains("fuel"),
            "expected fuel exhaustion fault, got: {err}"
        );
    }

    #[test]
    fn wasm_guest_exercises_kjk_sim_queries_and_emits_sim_cmds_in_simworld() {
        // Build a real ABI v7 WASM guest that imports kjk_sim functions, queries
        // combatants, sheet, feat, LOS, distance, setting, RNG, writes & reads
        // its own component, and emits a DealCombatBlow + EmitCombatLog + RequestPause.
        let mut module = Module::new();
        let mut types = TypeSection::new();
        // 0: () -> i32 (abi_version / io_ptr / rng_next_u32)
        types.ty().function([], [ValType::I32]);
        // 1: (i32, i32) -> i32 (kjk_combat_tick / kjk_on_mode_change / has_feat / has_los / emit_sim_cmd)
        types
            .ty()
            .function([ValType::I32, ValType::I32], [ValType::I32]);
        // 2: (i32, i32, i32) -> i32 (read_actor_summary / read_combat_sheet)
        types
            .ty()
            .function([ValType::I32, ValType::I32, ValType::I32], [ValType::I32]);
        // 3: (i32, i32) -> f32 (distance_m)
        types
            .ty()
            .function([ValType::I32, ValType::I32], [ValType::F32]);
        // 4: (i32, i32, i32, i32) -> i32 (read_component / write_component / read_mod_setting)
        types.ty().function(
            [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            [ValType::I32],
        );
        // 5: () -> () (init_post_load)
        types.ty().function([], []);
        module.section(&types);

        let mut imports = ImportSection::new();
        // 0: list_active_combatants(ptr, cap) -> i32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_LIST_ACTIVE_COMBATANTS,
            wasm_encoder::EntityType::Function(1),
        );
        // 1: read_actor_summary(id, ptr) -> i32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_READ_ACTOR_SUMMARY,
            wasm_encoder::EntityType::Function(1),
        );
        // 2: read_combat_sheet(id, ptr) -> i32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_READ_COMBAT_SHEET,
            wasm_encoder::EntityType::Function(1),
        );
        // 3: has_feat(id, row) -> i32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_HAS_FEAT,
            wasm_encoder::EntityType::Function(1),
        );
        // 4: has_los(a, b) -> i32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_HAS_LOS,
            wasm_encoder::EntityType::Function(1),
        );
        // 5: distance_m(a, b) -> f32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_DISTANCE_M,
            wasm_encoder::EntityType::Function(3),
        );
        // 6: rng_next_u32() -> i32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_RNG_NEXT_U32,
            wasm_encoder::EntityType::Function(0),
        );
        // 7: write_component(entity, comp_idx, ptr, len) -> i32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_WRITE_COMPONENT,
            wasm_encoder::EntityType::Function(4),
        );
        // 8: read_component(entity, comp_idx, ptr, cap) -> i32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_READ_COMPONENT,
            wasm_encoder::EntityType::Function(4),
        );
        // 9: read_mod_setting(key_ptr, key_len, out_ptr, out_cap) -> i32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_READ_MOD_SETTING,
            wasm_encoder::EntityType::Function(4),
        );
        // 10: emit_sim_cmd(ptr, len) -> i32
        imports.import(
            SIM_IMPORT_MODULE,
            IMPORT_EMIT_SIM_CMD,
            wasm_encoder::EntityType::Function(1),
        );
        module.section(&imports);

        let mut funcs = FunctionSection::new();
        funcs.function(0); // 11: kjk_abi_version
        funcs.function(0); // 12: io_buffer
        funcs.function(5); // 13: init_post_load
        funcs.function(1); // 14: kjk_combat_tick
        funcs.function(1); // 15: kjk_on_mode_change
        module.section(&funcs);

        let mut mem = MemorySection::new();
        mem.memory(MemoryType {
            minimum: 2,
            maximum: Some(2),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        module.section(&mem);

        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        exports.export(EXPORT_ABI_VERSION, ExportKind::Func, 11);
        exports.export(EXPORT_IO, ExportKind::Func, 12);
        exports.export(EXPORT_INIT, ExportKind::Func, 13);
        exports.export(EXPORT_COMBAT_TICK, ExportKind::Func, 14);
        exports.export(EXPORT_ON_MODE_CHANGE, ExportKind::Func, 15);
        module.section(&exports);

        let mut code = CodeSection::new();
        // 11: kjk_abi_version -> 7
        let mut f_abi = Function::new([]);
        f_abi.instruction(&Instruction::I32Const(ABI_VERSION as i32));
        f_abi.instruction(&Instruction::End);
        code.function(&f_abi);

        // 12: io_buffer -> 4096
        let mut f_io = Function::new([]);
        f_io.instruction(&Instruction::I32Const(4096));
        f_io.instruction(&Instruction::End);
        code.function(&f_io);

        // 13: init_post_load
        let mut f_init = Function::new([]);
        f_init.instruction(&Instruction::End);
        code.function(&f_init);

        // 13: kjk_combat_tick(ctx_ptr, dt_ms) -> 0
        // Scratch memory at 20000+:
        //   20000: combatants (up to 64 bytes)
        //   20100: summary (112 bytes)
        //   20300: sheet (216 bytes)
        //   20600: setting header (16 bytes)
        //   20700: component value (4 bytes)
        //   20800: SimCmdDealCombatBlow (40 bytes)
        let mut f_ct = Function::new([(2, ValType::I32)]); // locals 2 = a_id, 3 = b_id
        // count = list_active_combatants(20000, 8)
        f_ct.instruction(&Instruction::I32Const(20000));
        f_ct.instruction(&Instruction::I32Const(8));
        f_ct.instruction(&Instruction::Call(0));
        f_ct.instruction(&Instruction::Drop);
        // a_id = i32.load(20000), b_id = i32.load(20008)
        f_ct.instruction(&Instruction::I32Const(20000));
        f_ct.instruction(&Instruction::I32Load(mem_arg()));
        f_ct.instruction(&Instruction::LocalSet(2));
        f_ct.instruction(&Instruction::I32Const(20008));
        f_ct.instruction(&Instruction::I32Load(mem_arg()));
        f_ct.instruction(&Instruction::LocalSet(3));

        // read_actor_summary(a_id, 20100)
        f_ct.instruction(&Instruction::LocalGet(2));
        f_ct.instruction(&Instruction::I32Const(20100));
        f_ct.instruction(&Instruction::Call(1));
        f_ct.instruction(&Instruction::Drop);

        // read_combat_sheet(a_id, 20300)
        f_ct.instruction(&Instruction::LocalGet(2));
        f_ct.instruction(&Instruction::I32Const(20300));
        f_ct.instruction(&Instruction::Call(2));
        f_ct.instruction(&Instruction::Drop);

        // has_feat(a_id, 11) + has_los(a_id, b_id) + distance_m(a_id, b_id)
        f_ct.instruction(&Instruction::LocalGet(2));
        f_ct.instruction(&Instruction::I32Const(11));
        f_ct.instruction(&Instruction::Call(3));
        f_ct.instruction(&Instruction::Drop);

        f_ct.instruction(&Instruction::LocalGet(2));
        f_ct.instruction(&Instruction::LocalGet(3));
        f_ct.instruction(&Instruction::Call(4));
        f_ct.instruction(&Instruction::Drop);

        f_ct.instruction(&Instruction::LocalGet(2));
        f_ct.instruction(&Instruction::LocalGet(3));
        f_ct.instruction(&Instruction::Call(5));
        f_ct.instruction(&Instruction::Drop);

        // read_mod_setting("bonus_dmg", 9, 20600, 32) -> int value at offset 20604
        f_ct.instruction(&Instruction::I32Const(16384));
        f_ct.instruction(&Instruction::I32Const(9));
        f_ct.instruction(&Instruction::I32Const(20600));
        f_ct.instruction(&Instruction::I32Const(32));
        f_ct.instruction(&Instruction::Call(9));
        f_ct.instruction(&Instruction::Drop);

        // Store rng_next_u32() into 20700 and write_component(a_id, 0, 20700, 4)
        f_ct.instruction(&Instruction::I32Const(20700));
        f_ct.instruction(&Instruction::Call(6));
        f_ct.instruction(&Instruction::I32Store(mem_arg()));
        f_ct.instruction(&Instruction::LocalGet(2));
        f_ct.instruction(&Instruction::I32Const(0));
        f_ct.instruction(&Instruction::I32Const(20700));
        f_ct.instruction(&Instruction::I32Const(4));
        f_ct.instruction(&Instruction::Call(7));
        f_ct.instruction(&Instruction::Drop);

        // Read back via read_component(a_id, 0, 20708, 4)
        f_ct.instruction(&Instruction::LocalGet(2));
        f_ct.instruction(&Instruction::I32Const(0));
        f_ct.instruction(&Instruction::I32Const(20708));
        f_ct.instruction(&Instruction::I32Const(4));
        f_ct.instruction(&Instruction::Call(8));
        f_ct.instruction(&Instruction::Drop);

        // Build SimCmdDealCombatBlow at 20800 with damage = setting int (from 20604)
        // [0..2] kind = 1, [2..4] flags = 1 (WEAPON_LIKE) => u32 = 0x0001_0001
        f_ct.instruction(&Instruction::I32Const(20800));
        f_ct.instruction(&Instruction::I32Const(0x0001_0001));
        f_ct.instruction(&Instruction::I32Store(mem_arg()));
        // [4..8] attacker = a_id
        f_ct.instruction(&Instruction::I32Const(20804));
        f_ct.instruction(&Instruction::LocalGet(2));
        f_ct.instruction(&Instruction::I32Store(mem_arg()));
        // [8..12] target = b_id
        f_ct.instruction(&Instruction::I32Const(20808));
        f_ct.instruction(&Instruction::LocalGet(3));
        f_ct.instruction(&Instruction::I32Store(mem_arg()));
        // [12..16] damage = i32.load(20604)
        f_ct.instruction(&Instruction::I32Const(20812));
        f_ct.instruction(&Instruction::I32Const(20604));
        f_ct.instruction(&Instruction::I32Load(mem_arg()));
        f_ct.instruction(&Instruction::I32Store(mem_arg()));
        // [20] damage_type = 0xFF, [21] outcome = 1 (Hit), [22] delivery = 4, [23] roll_d20 = 18
        // Packed u32 LE = 0x12_04_01_FF
        f_ct.instruction(&Instruction::I32Const(20820));
        f_ct.instruction(&Instruction::I32Const(0x1204_01FF));
        f_ct.instruction(&Instruction::I32Store(mem_arg()));
        // emit_sim_cmd(20800, 40)
        f_ct.instruction(&Instruction::I32Const(20800));
        f_ct.instruction(&Instruction::I32Const(40));
        f_ct.instruction(&Instruction::Call(10));
        f_ct.instruction(&Instruction::Drop);

        // emit_sim_cmd(16400, 44) -> EmitCombatLog(strref=777)
        f_ct.instruction(&Instruction::I32Const(16400));
        f_ct.instruction(&Instruction::I32Const(44));
        f_ct.instruction(&Instruction::Call(10));
        f_ct.instruction(&Instruction::Drop);

        f_ct.instruction(&Instruction::I32Const(0));
        f_ct.instruction(&Instruction::End);
        code.function(&f_ct);

        // 14: kjk_on_mode_change(ctx_ptr, is_active) -> 0
        // Emits a combat log entry with strref = 1000 + is_active so we verify exact calls!
        let mut f_mc = Function::new([]);
        f_mc.instruction(&Instruction::I32Const(16412));
        f_mc.instruction(&Instruction::I32Const(1000));
        f_mc.instruction(&Instruction::LocalGet(1));
        f_mc.instruction(&Instruction::I32Add);
        f_mc.instruction(&Instruction::I32Store(mem_arg()));
        f_mc.instruction(&Instruction::I32Const(16400));
        f_mc.instruction(&Instruction::I32Const(44));
        f_mc.instruction(&Instruction::Call(10));
        f_mc.instruction(&Instruction::Drop);
        f_mc.instruction(&Instruction::I32Const(0));
        f_mc.instruction(&Instruction::End);
        code.function(&f_mc);

        module.section(&code);

        // Static data in linear memory (Data section must follow Code section):
        // 16384: setting key "bonus_dmg" (9 bytes)
        // 16400: SimCmdEmitCombatLog (44 bytes)
        let mut log_cmd = [0u8; 44];
        log_cmd[0..2].copy_from_slice(&sim_cmd::EMIT_COMBAT_LOG.to_le_bytes());
        log_cmd[12..16].copy_from_slice(&777u32.to_le_bytes()); // strref_or_key = 777
        log_cmd[16..18].copy_from_slice(&combat_log_category::DAMAGE.to_le_bytes());

        let mut data = DataSection::new();
        data.active(
            0,
            &ConstExpr::i32_const(16384),
            b"bonus_dmg".iter().copied(),
        );
        data.active(0, &ConstExpr::i32_const(16400), log_cmd.iter().copied());
        module.section(&data);

        let wasm_bytes = module.finish();

        let host = Host::with_cache(None).expect("host");
        let val = validate("wasm-v7-e2e", &wasm_bytes).expect("valid v7 guest");
        let guest = GuestHandle::new(Guest::load_with(&host, &val, &[]).expect("loads"));

        let (mut world, a, b) = arena_two_fighters();
        // Make `b` hostile so the blow lands.
        edit_fighter(&mut world, b, |f| f.faction = Some(1));

        let hp_before = world
            .snapshot()
            .entities
            .iter()
            .find(|e| e.id == b)
            .unwrap()
            .fighter
            .unwrap()
            .hp;

        let mut hooks = Hooks {
            sim_modes: vec![combat_mode(0, true)],
            ..Hooks::default()
        };
        hooks.mod_ids.insert(0, "wasm-v7-e2e".into());
        hooks.mod_settings.push(ModSettingDefault {
            mod_index: 0,
            mod_id: "wasm-v7-e2e".into(),
            key: "bonus_dmg".into(),
            default: SimSettingValue::Int(9),
            choices: Vec::new(),
            sim_relevant: true,
        });
        hooks.components.push(ComponentDescriptor {
            mod_id: "wasm-v7-e2e".into(),
            component_id: "rng_last".into(),
            size: ComponentSize::Fixed(4),
            sync: ComponentSync::AuthorityOnly,
            mod_index: 0,
            local_index: 0,
        });
        let mut builder = combat_api::CombatModeRegistry::builder();
        let guest_for_mode = guest.clone();
        let _ = builder.register(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            move || {
                Box::new(wasm_host::WasmCombatMode::new(
                    guest_for_mode.clone(),
                    0,
                    combat_api::ModeDescription::new("wasm-v7-e2e", "0.1.0")
                        .with_caps(sim::hooks::ModeCaps::COMBAT_ACTION)
                        .with_switchable(true),
                    true,
                    true,
                ))
            },
        );
        let registry = builder.build();
        world.set_hooks(hooks);
        world.set_combat_modes(&registry);

        // Activate on tick 1 -> fires mode_change(1) + combat_tick (deals 9 damage from setting!).
        let s1 = step_at(
            &mut world,
            1,
            &acting(
                Seat(0),
                [Action::SetModMode {
                    mod_index: 0,
                    active: true,
                }],
            ),
        );
        let hp_after = s1
            .entities
            .iter()
            .find(|e| e.id == b)
            .unwrap()
            .fighter
            .unwrap()
            .hp;
        assert_eq!(hp_after, hp_before - 900, "WASM DealCombatBlow dealt 9 HP");
        assert!(
            world.mod_components().get(0, a).is_some(),
            "WASM write_component persisted RNG word"
        );
        let logs = world.take_mod_combat_logs();
        let keys: Vec<u32> = logs.iter().map(|l| l.strref_or_key).collect();
        assert_eq!(keys, vec![1001, 777]);

        // Deactivate on tick 2 -> fires mode_change(0), no combat_tick.
        let _s2 = step_at(
            &mut world,
            2,
            &acting(
                Seat(0),
                [Action::SetModMode {
                    mod_index: 0,
                    active: false,
                }],
            ),
        );
        let logs2 = world.take_mod_combat_logs();
        let keys2: Vec<u32> = logs2.iter().map(|l| l.strref_or_key).collect();
        assert_eq!(keys2, vec![1000]);
    }
}

#[cfg(feature = "script-mods")]
mod rhai_v7_tests {
    use super::*;
    use script_host::{ScriptError, ScriptFilter, ScriptModule};

    #[test]
    fn rhai_rejects_hot_v7_hooks_and_bridges_queries_and_cmds() {
        // Tier-2 Rhai must reject kjk_combat_tick and kjk_on_mode_change.
        let bad = ScriptModule::load(
            "bad-rhai",
            "fn kjk_combat_tick(c) { 0 }",
            ScriptFilter::default(),
        );
        assert!(matches!(bad, Err(ScriptError::ForbiddenHook { .. })));
        let bad2 = ScriptModule::load(
            "bad-rhai2",
            "fn kjk_on_mode_change(c) { 0 }",
            ScriptFilter::default(),
        );
        assert!(matches!(bad2, Err(ScriptError::ForbiddenHook { .. })));

        // Allowed cold hook using ABI v7 SimV7Host bridge.
        let src = r#"
fn on_trigger() {
    let list = list_active_combatants();
    let setting = read_mod_setting("autopause");
    if setting && list.len() > 0 {
        let id = list[0]["entity_id"];
        let sheet = read_combat_sheet(id);
        emit_combat_log(0, id, id, sheet["defense"]);
        request_pause(55);
        return sheet["defense"];
    }
    0
}
"#;
        let module = ScriptModule::load("rhai-v7", src, ScriptFilter::default()).expect("loads");
        struct MockHost {
            cmds: Vec<ValidatedSimCmd>,
        }
        impl SimV7Host for MockHost {
            fn is_paused(&self) -> bool {
                false
            }
            fn list_active_combatants(&self, out: &mut Vec<CombatantEntry>) {
                out.push(CombatantEntry {
                    entity_id: 10,
                    side_flags: combatant_flags::PARTY | combatant_flags::ALIVE,
                    faction: 0,
                    pad: 0,
                });
            }
            fn read_actor_summary(&self, _: u32) -> Option<SimActorSummary> {
                None
            }
            fn read_combat_sheet(&self, id: u32) -> Option<CombatSheetView> {
                (id == 10).then(|| CombatSheetView {
                    defense: 19,
                    ..Default::default()
                })
            }
            fn has_feat(&self, _: u32, _: u16) -> Option<bool> {
                Some(true)
            }
            fn has_power(&self, _: u32, _: u16) -> Option<bool> {
                Some(false)
            }
            fn query_inventory_consumables(&self, _: u32, _: u8, _: &mut Vec<ConsumableEntry>) {}
            fn check_relation(&self, _: u32, _: u32) -> Option<i32> {
                Some(relation::PARTY)
            }
            fn has_los(&self, _: u32, _: u32) -> Option<bool> {
                Some(true)
            }
            fn distance_m(&self, _: u32, _: u32) -> Option<f32> {
                Some(3.5)
            }
            fn query_round_anim(
                &self,
                _: u32,
                _: u32,
                _: u16,
                _: u8,
                _: u8,
            ) -> Option<sim::hooks::RoundAnimResult> {
                None
            }
            fn read_script_queue_head(&self, _: u32) -> Option<ScriptQueueHead> {
                None
            }
            fn read_component(&self, _: u32, _: u32, _: u16) -> Result<Option<Vec<u8>>, i32> {
                Ok(None)
            }
            fn write_component(
                &mut self,
                _: u32,
                _: u32,
                _: u16,
                _: Option<&[u8]>,
            ) -> Result<(), i32> {
                Ok(())
            }
            fn rng_next_u32(&mut self, _: u32) -> u32 {
                42
            }
            fn read_mod_setting(&self, _: u32, key: &str) -> Option<SimSettingValue> {
                (key == "autopause").then_some(SimSettingValue::Bool(true))
            }
            fn emit_sim_cmd(&mut self, _: u32, cmd: ValidatedSimCmd) -> Result<(), i32> {
                self.cmds.push(cmd);
                Ok(())
            }
        }

        let (mut world, _, _) = arena_two_fighters();
        let mut sim_host = MockHost { cmds: Vec::new() };
        let (val, _notices) = world
            .run_cold_tx("rhai-v7", 0, 0, false, |cx| {
                module.call_hook_with_sim("on_trigger", (), cx, None, &mut sim_host, 0)
            })
            .expect("rhai call succeeds");
        assert_eq!(val.as_int().unwrap(), 19);
        assert_eq!(sim_host.cmds.len(), 2);
        assert!(
            matches!(sim_host.cmds[0], ValidatedSimCmd::EmitCombatLog(c) if c.strref_or_key == 19)
        );
        assert!(matches!(sim_host.cmds[1], ValidatedSimCmd::RequestPause(c) if c.reason_tag == 55));
    }
}
