//! Phase E of the Classic KOTOR combat mode rework: one source for the action
//! bar and target menu, shared `combat_rtwp_types` action payloads, exact `item_id`
//! consumption, `rtwp_actor` schema v2 with v1 load compatibility, K1 weapon
//! set swap refusal, `lay_mine`, `frame_flags::TSL`, and `Action::UseItem`
//! routing through Classic mode (including during pause).
//!
//! Covers every case of design doc Part 4 and Section 9.6.

use crate::classic_mock;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use combat_rtwp_types::{
    ClassicAction, QueuePush, USE_CONSUMABLE_LEN, UseConsumable, UseFeat, UsePower, tag,
    use_consumable_flags,
};
use mod_abi::NO_ID;
use mod_abi::sim_v7::{SimCmdLayMine, SimCmdSwitchWeaponSet, consumable_kind, lay_mine_flags};
use record::ModManifest;
use script_ncs::catalog::Catalog as ScriptCatalog;
use sim::action::Action;
use sim::combat::sheet::{Sheet, Weapon, skills};
use sim::hooks::{
    CombatStepCtx, Hooks, ModHooks, ModeCaps, SimModeSpec, SimV7Host, ValidatedSimCmd,
};
use sim::inventory::{Catalog, Item, ItemFacts, ItemSpell, PARTY, slots};
use sim::script::{Library, Talents};
use sim::traps::TrapRow;
use sim::{Kind, Level, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, WorldConfig, step};

const DT_MS: u32 = 16;

fn step_at(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    step(world, tick, input, DT_MS, StepReason::Authority)
}

fn acts(list: &[(Seat, Action)]) -> TickInput {
    let mut input = TickInput::default();
    for (seat, action) in list {
        input.act(*seat, action.clone());
    }
    input
}

fn set_mode(mod_index: u16, active: bool) -> TickInput {
    acts(&[(Seat(0), Action::SetModMode { mod_index, active })])
}

fn seat_body_in(snap: &Snapshot, seat: Seat) -> SimId {
    snap.entities
        .iter()
        .find(|e| {
            matches!(e.kind, Kind::Avatar(s) if s == seat)
                || e.fighter.and_then(|f| f.mind.driver) == Some(seat)
        })
        .map(|e| e.id)
        .expect("seat body")
}

fn make_item(template: &str, holder: u32, slot: Option<u8>, stack: u16) -> Item {
    Item {
        template: template.into(),
        holder,
        slot,
        stack,
        charges: 0,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades: 0,
        fitted: Vec::new(),
    }
}

/// 1. K1 (4-slot) and TSL (6-slot) bar layouts declared by `ClassicMode::description`.
#[test]
fn k1_and_tsl_bar_layouts_declared_in_manifests() {
    approved_tests::init_stage_plugins();
    use combat_api::ModeHudSlot;

    let desc = combat_rtwp::ClassicMode::default().description();
    assert_eq!(desc.hud_slots_k1.as_slice(), ModeHudSlot::K1_DEFAULT);
    assert_eq!(desc.hud_slots_k1.len(), 4);
    assert_eq!(
        desc.hud_slots_k1,
        vec![
            ModeHudSlot::ForcePowers,
            ModeHudSlot::Medpacs,
            ModeHudSlot::StimsAndShields,
            ModeHudSlot::Mines,
        ]
    );

    assert_eq!(desc.hud_slots_tsl.as_slice(), ModeHudSlot::TSL_DEFAULT);
    assert_eq!(desc.hud_slots_tsl.len(), 6);
    assert_eq!(
        desc.hud_slots_tsl,
        vec![
            ModeHudSlot::ForcePowers,
            ModeHudSlot::Medpacs,
            ModeHudSlot::Stims,
            ModeHudSlot::Shields,
            ModeHudSlot::Mines,
            ModeHudSlot::Forms,
        ]
    );

    // K1 swap_weapons has neither default_key nor default_gamepad; TSL keeps KeyB + LB+X
    // so bare Y stays free for switching the active party leader.
    let mut k1_inputs = session::mod_hooks::ModInputs::default();
    k1_inputs.merge_combat_modes(&classic_mock::classic_registry(), false);
    let k1_swap = k1_inputs
        .entries
        .iter()
        .find(|i| i.input_id == "swap_weapons")
        .expect("k1 swap input");
    assert_eq!(k1_swap.default_key, None);
    assert_eq!(k1_swap.default_gamepad, None);

    let mut tsl_inputs = session::mod_hooks::ModInputs::default();
    tsl_inputs.merge_combat_modes(&classic_mock::classic_registry(), true);
    let tsl_swap = tsl_inputs
        .entries
        .iter()
        .find(|i| i.input_id == "swap_weapons")
        .expect("tsl swap input");
    assert_eq!(tsl_swap.default_key.as_deref(), Some("KeyB"));
    assert_eq!(tsl_swap.default_gamepad.as_deref(), Some("LB+X"));

    // Invalid slot name is rejected.
    let bad = r#"
[mod]
id = "test.bad.hud"
version = "0.1.0"
name = "Bad HUD"
schema_version = 1

[sim]
switchable = true
replaces = ["rules.kotor"]

[client]
provides = ["hud.kotor"]
hud_slots = ["force_powers", "bogus_slot"]
"#;
    assert!(ModManifest::from_toml(bad).is_err());

    // Non-switchable mod cannot declare hud_slots.
    let non_switchable = r#"
[mod]
id = "test.nonswitch.hud"
version = "0.1.0"
name = "NonSwitch HUD"
schema_version = 1

[client]
hud_slots = ["medpacs"]
"#;
    assert!(ModManifest::from_toml(non_switchable).is_err());
}

/// Pure codec round-trip of every shared `combat_rtwp_types` payload,
/// including `use_consumable` with actor & no target and with target & no actor.
#[test]
fn shared_kotor_hud_payloads_round_trip() {
    approved_tests::init_stage_plugins();
    // UseConsumable with actor and NO target (`target = NO_ID`).
    let with_actor_only = UseConsumable {
        kind: consumable_kind::MEDPAC,
        flags: use_consumable_flags::FREE,
        target: NO_ID,
        item_id: 202,
        actor: 42,
    };
    let bytes = ClassicAction::UseConsumable(with_actor_only).encode_payload();
    assert_eq!(bytes.len(), USE_CONSUMABLE_LEN);
    assert_eq!(
        ClassicAction::decode(tag::USE_CONSUMABLE, &bytes),
        Some(ClassicAction::UseConsumable(with_actor_only))
    );

    // UseConsumable with target and NO actor (`actor = NO_ID`).
    let with_target_only = UseConsumable {
        kind: consumable_kind::GRENADE,
        flags: 0,
        target: 77,
        item_id: 505,
        actor: NO_ID,
    };
    let bytes2 = ClassicAction::UseConsumable(with_target_only).encode_payload();
    assert_eq!(
        ClassicAction::decode(tag::USE_CONSUMABLE, &bytes2),
        Some(ClassicAction::UseConsumable(with_target_only))
    );

    // UsePower, UseFeat, QueuePush, Attack, QueueCancel, SetTarget, ClickMove.
    let power_action = ClassicAction::UsePower(UsePower {
        row: 35,
        target: 99,
        point: [1.5, -2.5, 3.0],
        actor: NO_ID,
    });
    let power_b = power_action.encode_payload();
    assert_eq!(
        ClassicAction::decode(tag::USE_POWER, &power_b),
        Some(power_action)
    );

    let feat_action = ClassicAction::UseFeat(UseFeat {
        row: 11,
        target: 88,
        actor: NO_ID,
    });
    let feat_b = feat_action.encode_payload();
    assert_eq!(
        ClassicAction::decode(tag::USE_FEAT, &feat_b),
        Some(feat_action)
    );

    let atk_action = ClassicAction::attack(66);
    let atk_b = atk_action.encode_payload();
    assert_eq!(
        ClassicAction::decode(tag::QUEUE_PUSH, &atk_b),
        Some(atk_action)
    );

    let qp = QueuePush {
        kind: 3,
        flags: 1,
        row: 23,
        target: 55,
        point: [4.0, 5.0, 6.0],
        actor: NO_ID,
    };
    let qp_action = ClassicAction::QueuePush(qp);
    assert_eq!(
        ClassicAction::decode(tag::QUEUE_PUSH, &qp_action.encode_payload()),
        Some(qp_action)
    );

    let cancel_action = ClassicAction::QueueCancel {
        slot: 2,
        actor: NO_ID,
    };
    assert_eq!(
        ClassicAction::decode(tag::QUEUE_CANCEL, &cancel_action.encode_payload()),
        Some(cancel_action)
    );
    let target_action = ClassicAction::SetTarget {
        target: 123,
        actor: NO_ID,
    };
    assert_eq!(
        ClassicAction::decode(tag::SET_TARGET, &target_action.encode_payload()),
        Some(target_action)
    );
    let move_action = ClassicAction::ClickMove {
        point: [7.0, 8.0, 9.0],
        actor: NO_ID,
    };
    assert_eq!(
        ClassicAction::decode(tag::CLICK_MOVE, &move_action.encode_payload()),
        Some(move_action)
    );
}

/// Minimal mock Classic mode hooks for pure engine-level K1/TSL swap & lay_mine tests.
struct StubClassicMode {
    caps: ModeCaps,
    pending_cmds: Arc<Mutex<Vec<ValidatedSimCmd>>>,
}

impl ModHooks for StubClassicMode {
    fn digest(&self) -> [u8; 32] {
        [0xE5; 32]
    }
    fn hooks(&self) -> Hooks {
        struct EmitOne(Arc<Mutex<Vec<ValidatedSimCmd>>>);
        impl sim::hooks::CombatTickHook for EmitOne {
            fn combat_tick(&self, _ctx: &CombatStepCtx, host: &mut dyn SimV7Host) {
                let cmds: Vec<ValidatedSimCmd> = std::mem::take(&mut *self.0.lock().expect("lock"));
                for cmd in cmds {
                    let _ = host.emit_sim_cmd(0, cmd);
                }
            }
        }
        let mut h = Hooks::default();
        h.mod_ids.insert(0, "kjk.kotor.classic_rtwp".into());
        h.sim_modes = vec![SimModeSpec {
            mod_index: 0,
            caps: self.caps,
            ground_nav: false,
            switchable: true,
        }];
        h.combat_tick
            .insert(
                sim::hooks::HookKey {
                    priority: 0,
                    mod_index: 0,
                    entry: 0,
                },
                Box::new(EmitOne(self.pending_cmds.clone())),
            )
            .expect("insert combat tick");
        h
    }
}

fn weapon_swap_level(game: &str, mods: Option<Arc<dyn ModHooks>>) -> Level {
    let proving = approved_tests::proving_ground();
    let mut data = (**proving.module().expect("proving module")).clone();
    data.game = game.into();
    data.traps = vec![TrapRow {
        label: "TRAP_FRAGMENTATION_MINE_MINOR".into(),
        script: String::new(),
        set_dc: 15,
        detect_mod: 15,
        disarm_mod: 15,
        name: 1281,
        kit: "g_i_trapkit001".into(),
        model: "v_mnfrag".into(),
        sound: "cb_gr_fragment".into(),
    }];

    let mut saber = ItemFacts::plain("g_w_lghtsbr01");
    saber.slots = (1 << slots::RIGHT_WEAPON) | (1 << slots::LEFT_WEAPON);
    saber.weapon = Some(Weapon::UNARMED);

    let mut blaster = ItemFacts::plain("g_w_blstrpstl001");
    blaster.slots = (1 << slots::RIGHT_WEAPON) | (1 << slots::LEFT_WEAPON);
    blaster.weapon = Some(Weapon::UNARMED);

    let mut trap_kit = ItemFacts::plain("g_i_trapkit001");
    trap_kit.trap = Some(0);
    trap_kit.stacking = 99;

    let mut medpac = ItemFacts::plain("g_i_medeqpmnt01");
    medpac.spell = Some(ItemSpell {
        row: sim::combat::spells::ITEM_ABILITY_MED_PACK,
        cost: 1, // single use (stack)
    });
    medpac.stacking = 99;

    let mut adv_medpac = ItemFacts::plain("g_i_medeqpmnt02");
    adv_medpac.spell = Some(ItemSpell {
        row: sim::combat::spells::ITEM_ABILITY_ADVANCED_MED_PACK,
        cost: 1,
    });
    adv_medpac.stacking = 99;

    let library = Library::new(
        ScriptCatalog::default(),
        BTreeMap::new(),
        Talents::default(),
    )
    .with_items(Catalog::new([saber, blaster, trap_kit, medpac, adv_medpac]));
    let mut level = proving.with_module(data).with_scripts(library);
    if let Some(m) = mods {
        level = level.with_mods(Some(m));
    }
    level
}

fn equip_two_sets(world: &mut SimWorld, pc: SimId) -> (u32, u32) {
    let mut state = world.script_state().clone();
    let set1_id = 9001;
    let set2_id = 9002;
    state.items.insert(
        set1_id,
        make_item("g_w_lghtsbr01", pc.0, Some(slots::RIGHT_WEAPON), 1),
    );
    state.items.insert(
        set2_id,
        make_item("g_w_blstrpstl001", pc.0, Some(slots::RIGHT_WEAPON_2), 1),
    );
    world.set_script_state(state);
    (set1_id, set2_id)
}

fn right_hand_item_id(world: &SimWorld, pc: SimId) -> Option<u32> {
    world
        .script_state()
        .items
        .iter()
        .find(|(_, it)| it.holder == pc.0 && it.slot == Some(slots::RIGHT_WEAPON))
        .map(|(&id, _)| id)
}

/// B / Action::SwitchWeapons / Action::SwitchWeaponsOn / SimCmdSwitchWeaponSet
/// is refused in K1 Classic (both paused and unpaused), while still swapping
/// in TSL Classic and K1 real-time.
#[test]
fn k1_classic_refuses_weapon_swap_while_tsl_classic_and_k1_realtime_allow_it() {
    approved_tests::init_stage_plugins();
    // --- A: K1 Classic (rules.kotor replaced) ---
    let k1_cmds = Arc::new(Mutex::new(Vec::new()));
    let k1_mods: Arc<dyn ModHooks> = Arc::new(StubClassicMode {
        caps: ModeCaps::RULES_KOTOR | ModeCaps::COMBAT_ACTION,
        pending_cmds: k1_cmds.clone(),
    });
    let mut k1_world = SimWorld::new(
        WorldConfig::one_seat(),
        weapon_swap_level("k1", Some(k1_mods)),
    )
    .expect("k1 world");
    let k1_pc = seat_body_in(&k1_world.snapshot(), Seat(0));
    let (set1_id, set2_id) = equip_two_sets(&mut k1_world, k1_pc);
    assert_eq!(right_hand_item_id(&k1_world, k1_pc), Some(set1_id));

    // K1 real-time (mode OFF): swap works!
    step_at(&mut k1_world, 1, &acts(&[(Seat(0), Action::SwitchWeapons)]));
    assert_eq!(
        right_hand_item_id(&k1_world, k1_pc),
        Some(set2_id),
        "K1 real-time (mode off) must still allow weapon swap"
    );
    // Swap back to set1 before turning Classic mode on.
    step_at(&mut k1_world, 2, &acts(&[(Seat(0), Action::SwitchWeapons)]));
    assert_eq!(right_hand_item_id(&k1_world, k1_pc), Some(set1_id));

    // Turn Classic mode ON.
    step_at(&mut k1_world, 3, &set_mode(0, true));
    assert!(k1_world.active_sim_modes().replaced(ModeCaps::RULES_KOTOR));

    // Unpaused Action::SwitchWeapons -> refused!
    step_at(&mut k1_world, 4, &acts(&[(Seat(0), Action::SwitchWeapons)]));
    assert_eq!(
        right_hand_item_id(&k1_world, k1_pc),
        Some(set1_id),
        "K1 Classic must refuse Action::SwitchWeapons unpaused"
    );

    // Unpaused Action::SwitchWeaponsOn -> refused!
    step_at(
        &mut k1_world,
        5,
        &acts(&[(Seat(0), Action::SwitchWeaponsOn { who: k1_pc.0 })]),
    );
    assert_eq!(
        right_hand_item_id(&k1_world, k1_pc),
        Some(set1_id),
        "K1 Classic must refuse Action::SwitchWeaponsOn unpaused"
    );

    // SimCmdSwitchWeaponSet from mod -> refused in K1 Classic!
    k1_cmds
        .lock()
        .expect("lock")
        .push(ValidatedSimCmd::SwitchWeaponSet(SimCmdSwitchWeaponSet {
            kind: mod_abi::sim_v7::sim_cmd::SWITCH_WEAPON_SET,
            flags: 0,
            actor: k1_pc.0,
        }));
    step_at(&mut k1_world, 6, &TickInput::default());
    assert_eq!(
        right_hand_item_id(&k1_world, k1_pc),
        Some(set1_id),
        "K1 Classic must refuse SimCmdSwitchWeaponSet"
    );

    // Paused Action::SwitchWeapons -> refused!
    step_at(&mut k1_world, 7, &acts(&[(Seat(0), Action::Break)]));
    assert!(k1_world.snapshot().paused_by.is_some());
    step_at(&mut k1_world, 8, &acts(&[(Seat(0), Action::SwitchWeapons)]));
    assert_eq!(
        right_hand_item_id(&k1_world, k1_pc),
        Some(set1_id),
        "K1 Classic must refuse Action::SwitchWeapons while paused"
    );

    // --- B: TSL Classic (rules.kotor replaced) ---
    let tsl_cmds = Arc::new(Mutex::new(Vec::new()));
    let tsl_mods: Arc<dyn ModHooks> = Arc::new(StubClassicMode {
        caps: ModeCaps::RULES_KOTOR | ModeCaps::COMBAT_ACTION,
        pending_cmds: tsl_cmds,
    });
    let mut tsl_world = SimWorld::new(
        WorldConfig::one_seat(),
        weapon_swap_level("tsl", Some(tsl_mods)),
    )
    .expect("tsl world");
    let tsl_pc = seat_body_in(&tsl_world.snapshot(), Seat(0));
    let (tsl_set1, tsl_set2) = equip_two_sets(&mut tsl_world, tsl_pc);
    step_at(&mut tsl_world, 1, &set_mode(0, true));
    assert!(tsl_world.active_sim_modes().replaced(ModeCaps::RULES_KOTOR));

    // Unpaused TSL Classic swap -> succeeds!
    step_at(
        &mut tsl_world,
        2,
        &acts(&[(Seat(0), Action::SwitchWeapons)]),
    );
    assert_eq!(
        right_hand_item_id(&tsl_world, tsl_pc),
        Some(tsl_set2),
        "TSL Classic must allow weapon swap unpaused"
    );

    // Paused TSL Classic swap -> succeeds!
    step_at(&mut tsl_world, 3, &acts(&[(Seat(0), Action::Break)]));
    assert!(tsl_world.snapshot().paused_by.is_some());
    step_at(
        &mut tsl_world,
        4,
        &acts(&[(Seat(0), Action::SwitchWeapons)]),
    );
    assert_eq!(
        right_hand_item_id(&tsl_world, tsl_pc),
        Some(tsl_set1),
        "TSL Classic must allow weapon swap while paused"
    );
}

/// Engine `exec_lay_mine` spawns an armed `PARTY_SEES` mine trigger and
/// consumes 1 mine kit from the party bag.
#[test]
fn sim_lay_mine_spawns_party_mine_and_consumes_kit() {
    approved_tests::init_stage_plugins();
    let cmds = Arc::new(Mutex::new(Vec::new()));
    let mods: Arc<dyn ModHooks> = Arc::new(StubClassicMode {
        caps: ModeCaps::RULES_KOTOR | ModeCaps::COMBAT_ACTION,
        pending_cmds: cmds.clone(),
    });
    let mut world = SimWorld::new(WorldConfig::one_seat(), weapon_swap_level("k1", Some(mods)))
        .expect("k1 world");
    let pc = seat_body_in(&world.snapshot(), Seat(0));
    // Give PC Demolitions skill so DC 15 minor frag mine always succeeds (taken 10 + 10 = 20).
    let mut snap = world.snapshot();
    if let Some(ent) = snap.entities.iter_mut().find(|e| e.id == pc) {
        let mut sheet = ent.sheet.unwrap_or_else(Sheet::commoner);
        sheet.skills[skills::DEMOLITIONS] = 10;
        ent.sheet = Some(sheet);
    }
    world
        .restore_from(&snap, &world.level().clone())
        .expect("restore sheet");
    let kit_id = 9101;
    let mut state = world.script_state().clone();
    state
        .items
        .insert(kit_id, make_item("g_i_trapkit001", PARTY, None, 2));
    world.set_script_state(state);

    step_at(&mut world, 1, &set_mode(0, true));

    let traps_before = world.script_state().traps.len();
    cmds.lock()
        .expect("lock")
        .push(ValidatedSimCmd::LayMine(SimCmdLayMine {
            actor: pc.0,
            item_id: kit_id,
            flags: lay_mine_flags::AT_POINT,
            kind: 0,
            point_m: [1.0, 0.0, 0.0],
        }));
    step_at(&mut world, 2, &TickInput::default());

    assert_eq!(
        world.script_state().traps.len(),
        traps_before + 1,
        "lay_mine must register a newly laid armed mine"
    );
    let remaining_stack: u16 = world
        .script_state()
        .items
        .get(&kit_id)
        .map_or(0, |it| it.stack);
    assert_eq!(
        remaining_stack, 1,
        "lay_mine must consume exactly 1 mine kit"
    );
}

mod classic_hud_tests {
    use super::*;
    use classic_mock::*;

    fn make_consumable(
        item_id: u32,
        kind: u8,
        spell_row: u16,
        stack_count: u16,
    ) -> ConsumableEntry {
        ConsumableEntry {
            item_id,
            label_hash: 0,
            kind,
            base_item: 0,
            stack_count,
            spell_row,
            dc: 0,
        }
    }

    fn item_actor_host() -> MockSimHost {
        let mut host = MockSimHost::new();
        let mut a = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
        a.summary.hp = 10;
        a.summary.max_hp = 50;
        a.consumables = vec![
            make_consumable(101, consumable_kind::MEDPAC, 92, 2), // Plain Medpac
            make_consumable(202, consumable_kind::MEDPAC, 93, 1), // Advanced Medpac
            make_consumable(303, consumable_kind::MINE, 0, 2),    // Minor Frag Mine
        ];
        host.actors.insert(1, a);
        host.actors
            .insert(2, fighter(2, true, [1.5, 0.0, 0.0], melee_weapon(false)));
        host.actors
            .insert(3, fighter(3, false, [4.0, 0.0, 0.0], melee_weapon(false)));
        host
    }

    /// Picking Advanced Medpac on the bar uses its exact `item_id` (202),
    /// NOT the plain Medpac (101) with the lower id.
    #[test]
    fn advanced_medpac_exact_item_id_is_used_by_round() {
        approved_tests::init_stage_plugins();
        let mut guest = load_sim_guest();
        let mut host = item_actor_host();
        host.activate_mode(&mut guest, K1, 100);

        let payload = ClassicAction::UseConsumable(UseConsumable {
            kind: consumable_kind::MEDPAC,
            flags: 0,
            target: 1,
            item_id: 202,
            actor: NO_ID,
        })
        .encode_payload();
        host.action(&mut guest, 1, 1, tag::USE_CONSUMABLE, &payload);
        host.cmds.clear();
        host.tick(&mut guest, K1, 200, true);

        let used: Vec<_> = host
            .cmds
            .iter()
            .filter_map(|c| match *c {
                ValidatedSimCmd::UseConsumable(u) => Some(u),
                _ => None,
            })
            .collect();
        assert_eq!(used.len(), 1, "expected one UseConsumable command");
        assert_eq!(
            used[0].item_id, 202,
            "round must use the exact Advanced Medpac item_id 202, not plain Medpac 101"
        );
    }

    /// An item that is gone when the round starts fails without falling back
    /// to another item of the same kind, and emits a combat log line (`ITEM_MISSING`).
    #[test]
    fn missing_queued_item_fails_with_log_and_never_uses_other_item() {
        approved_tests::init_stage_plugins();
        let mut guest = load_sim_guest();
        let mut host = item_actor_host();
        host.activate_mode(&mut guest, K1, 100);
        host.paused = true;

        // Queue Advanced Medpac (202) while paused.
        let payload = ClassicAction::UseConsumable(UseConsumable {
            kind: consumable_kind::MEDPAC,
            flags: 0,
            target: 1,
            item_id: 202,
            actor: NO_ID,
        })
        .encode_payload();
        host.action(&mut guest, 1, 1, tag::USE_CONSUMABLE, &payload);

        // Remove 202 before unpausing, leaving plain Medpac (101) in the bag!
        host.actors
            .get_mut(&1)
            .expect("actor 1")
            .consumables
            .retain(|c| c.item_id != 202);
        host.paused = false;
        host.cmds.clear();
        host.tick(&mut guest, K1, 200, true);

        let used_any = host
            .cmds
            .iter()
            .any(|c| matches!(c, ValidatedSimCmd::UseConsumable(_)));
        assert!(
            !used_any,
            "missing queued item must NOT fall back to plain Medpac 101"
        );
        assert!(
            host.logs().iter().any(|l| l.strref_or_key == 12),
            "missing queued item must emit ITEM_MISSING (key 12) combat log line, got {:?}",
            host.logs()
        );
    }

    /// A version 1 `rtwp_actor` row (192 bytes, magic `RTW1`) loads cleanly
    /// with `item_id = 0` and uses the first item of its kind.
    #[test]
    fn v1_actor_row_loads_and_uses_first_item_of_kind() {
        approved_tests::init_stage_plugins();
        let mut guest = load_sim_guest();
        let mut host = item_actor_host();
        host.activate_mode(&mut guest, K1, 100);

        // Craft a 192-byte v1 `RTW1` row with 1 queued Medpac slot (no item_id).
        let mut v1 = vec![0u8; 192];
        v1[0..4].copy_from_slice(b"RTW1");
        v1[38] = 1; // queue_len = 1
        // Slot 0 at offset 40..56: kind=4 (ITEM), flags=0, row=1 (MEDPAC), target=1.
        v1[40] = 4;
        v1[41] = 0;
        v1[42..44].copy_from_slice(&(u16::from(consumable_kind::MEDPAC)).to_le_bytes());
        v1[44..48].copy_from_slice(&1u32.to_le_bytes());
        host.components.insert((1, COMP_ACTOR), v1);

        host.cmds.clear();
        host.tick(&mut guest, K1, 200, true);

        let used: Vec<_> = host
            .cmds
            .iter()
            .filter_map(|c| match *c {
                ValidatedSimCmd::UseConsumable(u) => Some(u),
                _ => None,
            })
            .collect();
        assert_eq!(used.len(), 1);
        assert_eq!(
            used[0].item_id, 101,
            "v1 row with item_id=0 must fall back to first Medpac (101)"
        );
        // Saved back in schema v2 format (208 bytes, magic RTW2).
        let saved = host.components.get(&(1, COMP_ACTOR)).expect("saved row");
        assert_eq!(saved.len(), 208);
        assert_eq!(&saved[0..4], b"RTW2");
    }

    /// Setting a mine from the K1 mine slot emits `ValidatedSimCmd::LayMine`
    /// with the exact mine kit `item_id`.
    #[test]
    fn k1_mine_slot_emits_lay_mine_with_exact_item_id() {
        approved_tests::init_stage_plugins();
        let mut guest = load_sim_guest();
        let mut host = item_actor_host();
        host.activate_mode(&mut guest, K1, 100);

        let payload = ClassicAction::UseConsumable(UseConsumable {
            kind: consumable_kind::MINE,
            flags: 0,
            target: 1,
            item_id: 303,
            actor: NO_ID,
        })
        .encode_payload();
        host.action(&mut guest, 1, 1, tag::USE_CONSUMABLE, &payload);
        host.cmds.clear();
        host.tick(&mut guest, K1, 200, true);

        let laid: Vec<_> = host
            .cmds
            .iter()
            .filter_map(|c| match *c {
                ValidatedSimCmd::LayMine(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(laid.len(), 1, "expected LayMine command");
        assert_eq!((laid[0].actor, laid[0].item_id), (1, 303));
    }

    /// Shared engine payloads delivered directly to the native Classic mode:
    /// `use_consumable` with actor & no target (`target = NO_ID`), and with
    /// target & no actor (`actor = NO_ID`).
    #[test]
    fn mod_reads_engine_shared_payloads_including_actor_or_target_omitted() {
        approved_tests::init_stage_plugins();
        let mut guest = load_sim_guest();
        let mut host = item_actor_host();
        let a2 = host.actors.get_mut(&2).expect("actor 2");
        a2.summary.driver_seat = u8::MAX; // AI companion commanded by seat 0
        a2.consumables
            .push(make_consumable(205, consumable_kind::STIM, 96, 1));
        host.activate_mode(&mut guest, K1, 100);

        // Case A: actor = 2, target = NO_ID -> queues on actor 2 targeting self (2).
        let p_actor_no_target = ClassicAction::UseConsumable(UseConsumable {
            kind: consumable_kind::STIM,
            flags: 0,
            target: NO_ID,
            item_id: 205,
            actor: 2,
        })
        .encode_payload();
        host.action(
            &mut guest,
            1,
            NO_ID,
            tag::USE_CONSUMABLE,
            &p_actor_no_target,
        );
        // Case B: actor = NO_ID, target = 3 -> queues on caller actor 1 targeting enemy 3.
        let p_target_no_actor = ClassicAction::UseConsumable(UseConsumable {
            kind: consumable_kind::MEDPAC,
            flags: 0,
            target: 3,
            item_id: 202,
            actor: NO_ID,
        })
        .encode_payload();
        host.action(
            &mut guest,
            1,
            NO_ID,
            tag::USE_CONSUMABLE,
            &p_target_no_actor,
        );

        let row2 = host.components.get(&(2, COMP_ACTOR)).expect("actor 2 row");
        assert_eq!(row2[38], 1, "actor 2 should have 1 queued slot");
        assert_eq!(
            u32::from_le_bytes(row2[192..196].try_into().unwrap()),
            205,
            "actor 2 slot 0 must hold exact item_id 205"
        );
        let row1 = host.components.get(&(1, COMP_ACTOR)).expect("actor 1 row");
        assert_eq!(row1[38], 1, "actor 1 should have 1 queued slot");
        assert_eq!(
            u32::from_le_bytes(row1[44..48].try_into().unwrap()),
            3,
            "actor 1 slot 0 must target 3"
        );
        assert_eq!(
            u32::from_le_bytes(row1[192..196].try_into().unwrap()),
            202,
            "actor 1 slot 0 must hold exact item_id 202"
        );
    }

    /// `HudInput::tsl` selects K1 vs TSL Enemy Sighted strrefs without
    /// defaulting to TSL when no `rtwp_hud_sync` row exists.
    #[test]
    fn tsl_bit_selects_k1_and_tsl_banner_strrefs() {
        approved_tests::init_stage_plugins();
        use ui::bus::{BusValue, UiDataBus};
        use ui::rtwp::HudInput;

        let mut bus_k1 = UiDataBus::default();
        ui::rtwp::publish(
            &mut bus_k1,
            MOD_ID,
            &HudInput {
                view_ms: 1000,
                tsl: false,
                paused: true,
                pause_reason: Some(1),
                ..HudInput::default()
            },
        );
        assert_eq!(
            bus_k1.get(&format!("mod:{MOD_ID}:banner_strref")),
            Some(&BusValue::Int(48385)),
            "K1 frame without row must use K1 Enemy Sighted strref (48385), never default to TSL"
        );

        let mut bus_tsl = UiDataBus::default();
        ui::rtwp::publish(
            &mut bus_tsl,
            MOD_ID,
            &HudInput {
                view_ms: 1000,
                tsl: true,
                paused: true,
                pause_reason: Some(1),
                ..HudInput::default()
            },
        );
        assert_eq!(
            bus_tsl.get(&format!("mod:{MOD_ID}:banner_strref")),
            Some(&BusValue::Int(48732)),
            "TSL frame must use TSL Enemy Sighted strref (48732)"
        );
    }

    /// `ClassicFrameInput::tsl` selects K1 vs TSL hostile hover cursor icons
    /// without defaulting to TSL when no `rtwp_hud_sync` row exists.
    #[cfg(feature = "rig")]
    #[test]
    fn tsl_bit_selects_k1_and_tsl_hostile_cursor() {
        approved_tests::init_stage_plugins();
        use game_rtwp_hud::{ClassicFrameInput, RtwpHudState};
        use mod_abi::view::ViewPointerState;
        use ui::bus::UiDataBus;

        let host = approved_tests::MockClassicHost {
            pick: Some(WorldPickResult {
                hit_kind: pick_kind::ACTOR,
                entity_id: 20,
                object_kind: pick_object_kind::CREATURE,
                flags: pick_flags::HOSTILE,
                ..Default::default()
            }),
            los: true,
            ..Default::default()
        };
        let pointer = ViewPointerState {
            flags: pointer_flags::IN_WINDOW,
            ..Default::default()
        };

        for (tsl, want_strref, want_cursor) in [
            (false, 48385i64, cursor_icon::ATTACK),
            (true, 48732i64, cursor_icon::KILL),
        ] {
            let mut state = RtwpHudState::default();
            let mut bus = UiDataBus::default();
            let frame = ClassicFrameInput {
                view_ms: 1000,
                dt_secs: 0.016,
                own_entity: 1,
                target_entity: 20,
                tsl,
                paused: true,
                in_combat: false,
                debug_overlay: false,
                pointer,
                camera_pos: Some([-5.0, 0.0, 2.0]),
                view_pressed_mask: 0,
                ui_events: &[],
                pause_reason_notice: Some(1),
                hud_row: None,
            };
            let out = state.step_frame(MOD_ID, &frame, &host, &mut bus, |_, _| {});
            assert_eq!(
                bus.get(&format!("mod:{MOD_ID}:banner_strref")),
                Some(&ui::bus::BusValue::Int(want_strref)),
                "tsl={tsl} banner_strref"
            );
            assert_eq!(out.cursor_icon, want_cursor, "tsl={tsl} hostile cursor");
        }
    }

    /// A Medpac used from the inventory screen (`Action::UseItem`) in
    /// Classic mode executes through the Classic mod; during a pause it passes
    /// the pause break and joins the Classic mod's queue in the same step!
    #[test]
    fn inventory_use_item_routes_through_classic_mod_and_queues_while_paused() {
        approved_tests::init_stage_plugins();
        let classic_modes = classic_mock::classic_registry();
        let level = weapon_swap_level("k1", None).with_combat_modes(classic_modes);

        let mut world = SimWorld::new(WorldConfig::one_seat(), level).expect("sim world");
        let pc = seat_body_in(&world.snapshot(), Seat(0));

        // Put plain Medpac and Advanced Medpac in the party bag; injure PC so heal is observable.
        let mut snap = world.snapshot();
        if let Some(ent) = snap.entities.iter_mut().find(|e| e.id == pc)
            && let Some(f) = ent.fighter.as_mut()
        {
            f.hp = 10;
        }
        world
            .restore_from(&snap, &world.level().clone())
            .expect("restore injured pc");
        let plain_id = 9201;
        let adv_id = 9202;
        let mut state = world.script_state().clone();
        state
            .items
            .insert(plain_id, make_item("g_i_medeqpmnt01", PARTY, None, 2));
        state
            .items
            .insert(adv_id, make_item("g_i_medeqpmnt02", PARTY, None, 1));
        world.set_script_state(state);

        // Enable Classic mode.
        step_at(&mut world, 1, &set_mode(combat_rtwp::MOD_INDEX, true));
        assert!(world.active_sim_modes().replaced(ModeCaps::ITEMS_COMBAT));

        // Pause the world!
        step_at(&mut world, 2, &acts(&[(Seat(0), Action::Break)]));
        assert!(world.snapshot().paused_by.is_some());

        // Turn off free_item_per_round so Action::UseItem queues a round slot
        // while paused (verifiable in the EXACT same paused step!), and turn off
        // enemy-sighted autopause so unpausing lets the round run to completion.
        world.mod_settings_mut().set(
            u32::from(combat_rtwp::MOD_INDEX),
            "free_item_per_round",
            SimSettingValue::Bool(false),
        );
        world.mod_settings_mut().set(
            u32::from(combat_rtwp::MOD_INDEX),
            "autopause_enemy_sighted",
            SimSettingValue::Bool(false),
        );

        // Send Action::UseItem for the Advanced Medpac (adv_id) while paused!
        step_at(
            &mut world,
            3,
            &acts(&[(
                Seat(0),
                Action::UseItem {
                    who: pc.0,
                    item: adv_id,
                    target: pc.0,
                },
            )]),
        );
        assert!(
            world.snapshot().paused_by.is_some(),
            "world remains paused after inventory UseItem"
        );

        // Check `rtwp_actor` row on `pc` immediately after the paused step!
        let table_idx = world
            .mod_components()
            .index_of(u32::from(combat_rtwp::MOD_INDEX), 0)
            .expect("rtwp_actor table");
        let actor_row = world
            .mod_components()
            .get(table_idx, pc)
            .expect("rtwp_actor row must exist after paused Action::UseItem");
        assert_eq!(&actor_row[0..4], b"RTW2");
        assert_eq!(
            actor_row[38], 1,
            "Action::UseItem during pause must join the Classic queue in the same paused step"
        );
        let queued_item_id = u32::from_le_bytes(actor_row[192..196].try_into().unwrap());
        assert_eq!(
            queued_item_id, adv_id,
            "queued item must be exact Advanced Medpac id ({adv_id}), not plain ({plain_id})"
        );

        // Unpause and advance past the 750 ms Classic medpac impact delay so the
        // Classic round resolves and consumes the exact Advanced Medpac!
        step_at(&mut world, 4, &acts(&[(Seat(0), Action::Resume)]));
        assert!(world.snapshot().paused_by.is_none());
        for t in 5..60 {
            step_at(&mut world, t, &TickInput::default());
        }
        assert!(
            world.script_state().items.get(&adv_id).is_none(),
            "Advanced Medpac ({adv_id}) must be consumed by the Classic round"
        );
        let plain_left: u16 = world
            .script_state()
            .items
            .get(&plain_id)
            .map_or(0, |it| it.stack);
        assert_eq!(
            plain_left, 2,
            "Plain Medpac ({plain_id}) must remain untouched"
        );
    }
}

#[cfg(feature = "rig")]
mod hud_model_tests {
    use super::*;
    use game_rtwp_hud::kotor_hud_model::{HudTargetAction, HudTargetEntry, KotorHudModel};
    use sim::combat::Fighter;
    use ui::bus::UiEventKind;

    fn sample_library() -> Arc<Library> {
        use sim::combat::spells::{
            ITEM_ABILITY_ADVANCED_MED_PACK, ITEM_ABILITY_GRENADE_FRAGMENTATION,
            ITEM_ABILITY_MED_PACK,
        };
        let mut medpac = ItemFacts::plain("g_i_medeqpmnt01");
        medpac.spell = Some(ItemSpell {
            row: ITEM_ABILITY_MED_PACK,
            cost: 1,
        });
        let mut adv_medpac = ItemFacts::plain("g_i_medeqpmnt02");
        adv_medpac.spell = Some(ItemSpell {
            row: ITEM_ABILITY_ADVANCED_MED_PACK,
            cost: 1,
        });
        let mut trap = ItemFacts::plain("g_i_trapkit001");
        trap.trap = Some(0);
        let mut gren = ItemFacts::plain("g_w_fraggren01");
        gren.spell = Some(ItemSpell {
            row: ITEM_ABILITY_GRENADE_FRAGMENTATION,
            cost: 1,
        });
        let library = Library::new(
            ScriptCatalog::default(),
            BTreeMap::new(),
            Talents::default(),
        )
        .with_items(Catalog::new([medpac, adv_medpac, trap, gren]));
        Arc::new(library)
    }

    #[test]
    fn k1_and_tsl_bar_layouts_and_exact_item_ids_in_hud_model() {
        approved_tests::init_stage_plugins();
        let lib = sample_library();
        let mut snapshot = SimWorld::new(WorldConfig::one_seat(), approved_tests::arena())
            .expect("arena world")
            .snapshot();
        let goods = Arc::make_mut(&mut snapshot.goods);
        goods
            .items
            .push((101, make_item("g_i_medeqpmnt01", PARTY, None, 2)));
        goods
            .items
            .push((202, make_item("g_i_medeqpmnt02", PARTY, None, 1)));
        goods
            .items
            .push((303, make_item("g_i_trapkit001", PARTY, None, 3)));
        goods
            .items
            .push((404, make_item("g_w_fraggren01", PARTY, None, 2)));

        let sheet = Sheet::commoner();
        let fighter = Fighter::of(&sheet);

        let mut k1_model = KotorHudModel::default();
        let k1_slots = k1_model.rebuild_bar(
            None,
            &snapshot,
            (SimId(1), &sheet, &fighter),
            Some(&lib),
            record::HudSlotKind::K1_DEFAULT,
        );
        assert_eq!(k1_slots.len(), 4);
        assert_eq!(k1_model.bar_slots[1].len(), 2);
        assert!(k1_model.cycle_bar(1, 1));
        let (input, payload) = k1_model
            .confirm_bar_slot(1, 1)
            .expect("medpac slot confirms");
        assert_eq!(input, "use_consumable");
        let Some(ClassicAction::UseConsumable(decoded)) =
            ClassicAction::decode(tag::USE_CONSUMABLE, &payload)
        else {
            panic!("valid 14-byte payload");
        };
        assert_eq!(
            (decoded.kind, decoded.item_id, decoded.target),
            (consumable_kind::MEDPAC, 202, 1)
        );

        assert_eq!(k1_model.bar_slots[3].len(), 1);
        let (mine_input, mine_payload) = k1_model.confirm_bar_slot(3, 1).expect("mine confirms");
        assert_eq!(mine_input, "use_consumable");
        let Some(ClassicAction::UseConsumable(decoded_mine)) =
            ClassicAction::decode(tag::USE_CONSUMABLE, &mine_payload)
        else {
            panic!("valid mine payload");
        };
        assert_eq!(
            (decoded_mine.kind, decoded_mine.item_id),
            (consumable_kind::MINE, 303)
        );

        let mut tsl_model = KotorHudModel::default();
        let tsl_slots = tsl_model.rebuild_bar(
            None,
            &snapshot,
            (SimId(1), &sheet, &fighter),
            Some(&lib),
            record::HudSlotKind::TSL_DEFAULT,
        );
        assert_eq!(tsl_slots.len(), 6);
        assert_eq!(
            tsl_model.bar_slots[4].len(),
            1,
            "TSL personal action bar slot 4 holds mines only (grenades stay in enemy target menu)"
        );
    }

    /// K1's Sonic Emitter as a test item: a plot item the party carries,
    /// worn in no slot, that casts `spells.2da` row 68 on its user with no
    /// end of uses (`ItemSpell` cost 13).
    const SONIC_ROW: u16 = 68;

    /// A `spells.2da` row that no item kind takes, like the Sonic Emitter's,
    /// but whose impact script the level does not have.
    const UNSCRIPTED_ROW: u16 = 80;

    /// A library with the Sonic Emitter and its impact script, and two items
    /// that are not devices. A droid's item casts the same row but only a
    /// droid may use it. A second plot item casts `UNSCRIPTED_ROW`, whose
    /// impact script the library does not have.
    fn device_library() -> Arc<Library> {
        let device = |template: &str, row: u16, droids: Option<bool>| {
            let mut facts = ItemFacts::plain(template);
            facts.spell = Some(ItemSpell { row, cost: 13 });
            facts.droids = droids;
            facts
        };
        let mut impacts = vec![String::new(); usize::from(UNSCRIPTED_ROW) + 1];
        impacts[usize::from(SONIC_ROW)] = "k_pman_sonic".into();
        impacts[usize::from(UNSCRIPTED_ROW)] = "no_such_script".into();
        let mut script = script_ncs::asm::Asm::default();
        script.op(fmt_odyssey::ncs::Op::Retn);
        let scripts = BTreeMap::from([("k_pman_sonic".to_string(), script.build())]);
        let talents = Talents {
            impacts,
            ..Talents::default()
        };
        let items = Catalog::new([
            device("man28_sonic", SONIC_ROW, None),
            device("droid_sonic", SONIC_ROW, Some(true)),
            device("no_script", UNSCRIPTED_ROW, None),
        ]);
        Arc::new(Library::new(ScriptCatalog::default(), scripts, talents).with_items(items))
    }

    /// The original games list an item the party carries and uses on its
    /// user, such as K1's Sonic Emitter, in the personal action menu's slot
    /// for other items. Classic mode lists it in K1's stims and shields slot
    /// and in TSL's shields slot, with no count. Clicking the slot, or
    /// confirming it on the gamepad, sends the inventory's own use of the
    /// item (`Action::UseItem`) by the character on itself, and no Classic
    /// action. An item only a droid may use is not listed for a human, and
    /// neither is an item whose row has no impact script.
    #[test]
    fn carried_device_listed_and_used_in_classic_item_menu() {
        use game_rtwp_hud::kotor_hud_model::HudBarAction;
        approved_tests::init_stage_plugins();
        for row in [SONIC_ROW, UNSCRIPTED_ROW] {
            let kind = sim::combat::items::use_of(row);
            assert_eq!(kind, None, "row {row} must be one no item kind takes");
        }
        let lib = device_library();
        let mut snapshot = SimWorld::new(WorldConfig::one_seat(), approved_tests::arena())
            .expect("arena world")
            .snapshot();
        let goods = Arc::make_mut(&mut snapshot.goods);
        for (id, template) in [
            (611, "man28_sonic"),
            (612, "droid_sonic"),
            (613, "no_script"),
        ] {
            let mut item = make_item(template, PARTY, None, 1);
            item.plot = true;
            goods.items.push((id, item));
        }
        let sheet = Sheet::commoner();
        let fighter = Fighter::of(&sheet);
        let own = 1;
        let layouts = [
            ("K1", record::HudSlotKind::K1_DEFAULT, 2),
            ("TSL", record::HudSlotKind::TSL_DEFAULT, 3),
        ];
        for (game, layout, slot) in layouts {
            let mut model = KotorHudModel::default();
            model.rebuild_bar(
                None,
                &snapshot,
                (SimId(own), &sheet, &fighter),
                Some(&lib),
                layout,
            );
            let listed: Vec<(usize, HudBarAction)> = (model.bar_slots.iter().enumerate())
                .flat_map(|(at, entries)| entries.iter().map(move |entry| (at, entry.action)))
                .collect();
            let sonic = HudBarAction::Device {
                item_id: 611,
                spell_row: SONIC_ROW,
            };
            assert_eq!(listed, [(slot, sonic)], "{game}: the menu lists {listed:?}");
            assert_eq!(model.bar_slots[slot][0].count, None, "{game}: no count");
            assert_eq!(
                model.confirm_bar_slot(slot, own),
                None,
                "{game}: no Classic action"
            );

            let used = Action::UseItem {
                who: own,
                item: 611,
                target: own,
            };
            let mut clicked: (Vec<String>, Vec<Action>) = Default::default();
            assert!(model.handle_ui_event(
                UiEventKind::Click,
                "rtwp_action_slot",
                slot as i32,
                own,
                |name, _| clicked.0.push(name.into()),
                |action| clicked.1.push(action),
            ));
            let mut pressed: (Vec<String>, Vec<Action>) = Default::default();
            model.selected_bar_slot = slot;
            model.handle_bar_gamepad_nav(
                false,
                false,
                false,
                false,
                true,
                own,
                |name, _| pressed.0.push(name.into()),
                |action| pressed.1.push(action),
            );
            let want = (Vec::<String>::new(), vec![used]);
            assert_eq!(clicked, want, "{game}: a click sends the inventory's use");
            assert_eq!(
                pressed, want,
                "{game}: the gamepad sends the inventory's use"
            );
        }
    }

    /// KOTOR 2's Classic action bar lists the Forms the character knows in its
    /// last slot. Clicking the slot, or confirming it on the gamepad, sends the
    /// same action as the Next Form key (`Action::Form`) and no Classic action,
    /// for the Form the player scrolled to. A Force power is still sent as a
    /// Classic action.
    #[test]
    fn form_slot_takes_the_form_shown_by_click_and_gamepad() {
        use game_rtwp_hud::kotor_hud_model::HudBarAction;
        use sim::combat::forms;
        approved_tests::init_stage_plugins();
        let snapshot = SimWorld::new(WorldConfig::one_seat(), approved_tests::arena())
            .expect("arena world")
            .snapshot();
        let mut sheet = Sheet::dev_jedi();
        for form in forms::ALL {
            sheet.powers.insert(form);
        }
        let fighter = Fighter::of(&sheet);
        let own = 1;
        let layout = record::HudSlotKind::TSL_DEFAULT;
        let slot = (layout.iter())
            .position(|kind| *kind == record::HudSlotKind::Forms)
            .expect("TSL has a Forms slot");
        let mut model = KotorHudModel::default();
        model.rebuild_bar(
            None,
            &snapshot,
            (SimId(own), &sheet, &fighter),
            None,
            layout,
        );
        model.selected_bar_slot = slot;
        let listed: Vec<HudBarAction> = (model.bar_slots[slot].iter())
            .map(|entry| entry.action)
            .collect();
        let all: Vec<HudBarAction> = forms::ALL.map(HudBarAction::Form).collect();
        assert_eq!(listed, all);

        for form in forms::ALL {
            assert_eq!(model.confirm_bar_slot(slot, own), None, "no Classic action");
            let want = (Vec::<String>::new(), vec![Action::Form(form)]);
            let mut clicked: (Vec<String>, Vec<Action>) = Default::default();
            assert!(model.handle_ui_event(
                UiEventKind::Click,
                "rtwp_action_slot",
                slot as i32,
                own,
                |name, _| clicked.0.push(name.into()),
                |action| clicked.1.push(action),
            ));
            assert_eq!(clicked, want, "a click takes the Form");
            let mut pressed: (Vec<String>, Vec<Action>) = Default::default();
            model.handle_bar_gamepad_nav(
                false,
                false,
                false,
                false,
                true,
                own,
                |name, _| pressed.0.push(name.into()),
                |action| pressed.1.push(action),
            );
            assert_eq!(pressed, want, "the gamepad takes the Form");
            model.cycle_bar(slot, 1);
        }

        let powers = (layout.iter())
            .position(|kind| *kind == record::HudSlotKind::ForcePowers)
            .expect("TSL has a Force power slot");
        model.bar_slots[powers] = vec![model.bar_slots[slot][0].clone()];
        model.bar_slots[powers][0].action = HudBarAction::Power(1);
        let (name, _) = model.confirm_bar_slot(powers, own).expect("a cast");
        assert_eq!(name, "use_power");
        assert_eq!(model.bar_engine_action(powers, own), None);
    }

    #[test]
    fn mouse_and_gamepad_reach_identical_target_entries_and_payloads() {
        approved_tests::init_stage_plugins();
        let mut mouse_model = KotorHudModel {
            active: true,
            target_active: true,
            target_entity: 77,
            target_cols: [
                vec![
                    HudTargetEntry {
                        icon: "i_attack".into(),
                        label: b"Attack".to_vec(),
                        action: HudTargetAction::Attack,
                        count: None,
                    },
                    HudTargetEntry {
                        icon: "i_flurry01".into(),
                        label: b"Flurry".to_vec(),
                        action: HudTargetAction::Feat(11),
                        count: None,
                    },
                ],
                vec![
                    HudTargetEntry {
                        icon: "ip_push".into(),
                        label: b"Force Push".to_vec(),
                        action: HudTargetAction::Power(23),
                        count: None,
                    },
                    HudTargetEntry {
                        icon: "ip_lightning".into(),
                        label: b"Force Lightning".to_vec(),
                        action: HudTargetAction::Power(35),
                        count: None,
                    },
                ],
                vec![HudTargetEntry {
                    icon: "iw_fraggren_001".into(),
                    label: b"Frag Grenade".to_vec(),
                    action: HudTargetAction::Grenade {
                        item_id: 505,
                        spell_row: 85,
                    },
                    count: Some(2),
                }],
            ],
            ..Default::default()
        };
        let mut pad_model = mouse_model.clone();

        let mut mouse_sent: Vec<(String, Vec<u8>)> = Vec::new();
        assert!(mouse_model.handle_ui_event(
            UiEventKind::RightClick,
            "rtwp_target_slot",
            0,
            1,
            |k, p| mouse_sent.push((k.into(), p)),
            |_| {},
        ));
        assert!(mouse_model.handle_ui_event(
            UiEventKind::Click,
            "rtwp_target_slot",
            0,
            1,
            |k, p| mouse_sent.push((k.into(), p)),
            |_| {},
        ));

        let mut pad_sent: Vec<(String, Vec<u8>)> = Vec::new();
        pad_model.handle_gamepad_nav(false, false, false, true, true, |k, p| {
            pad_sent.push((k.into(), p));
        });

        assert_eq!(mouse_sent, pad_sent);
        assert_eq!(mouse_sent.len(), 2);
        assert_eq!(mouse_sent[0].0, "menu_used");
        assert_eq!(mouse_sent[1].0, "use_feat");
        let Some(ClassicAction::UseFeat(feat)) =
            ClassicAction::decode(tag::USE_FEAT, &mouse_sent[1].1)
        else {
            panic!("feat payload");
        };
        assert_eq!((feat.row, feat.target), (11, 77));

        mouse_sent.clear();
        pad_sent.clear();
        mouse_model.handle_ui_event(
            UiEventKind::WheelDown,
            "rtwp_target_slot",
            1,
            1,
            |k, p| {
                mouse_sent.push((k.into(), p));
            },
            |_| {},
        );
        mouse_model.handle_ui_event(
            UiEventKind::Click,
            "rtwp_target_slot",
            1,
            1,
            |k, p| {
                mouse_sent.push((k.into(), p));
            },
            |_| {},
        );
        pad_model.handle_gamepad_nav(false, true, false, true, true, |k, p| {
            pad_sent.push((k.into(), p));
        });
        assert_eq!(mouse_sent, pad_sent);
        let Some(ClassicAction::UsePower(power)) =
            ClassicAction::decode(tag::USE_POWER, &mouse_sent[1].1)
        else {
            panic!("power payload");
        };
        assert_eq!((power.row, power.target), (35, 77));

        mouse_sent.clear();
        pad_sent.clear();
        mouse_model.handle_ui_event(
            UiEventKind::Click,
            "rtwp_target_slot",
            2,
            1,
            |k, p| {
                mouse_sent.push((k.into(), p));
            },
            |_| {},
        );
        pad_model.handle_gamepad_nav(false, true, false, false, true, |k, p| {
            pad_sent.push((k.into(), p));
        });
        assert_eq!(mouse_sent, pad_sent);
        let Some(ClassicAction::UseConsumable(gren)) =
            ClassicAction::decode(tag::USE_CONSUMABLE, &mouse_sent[0].1)
        else {
            panic!("grenade payload");
        };
        assert_eq!(
            (gren.kind, gren.item_id, gren.target),
            (consumable_kind::GRENADE, 505, 77)
        );
    }

    #[test]
    fn object_target_menu_exposes_bash_feats_and_engine_choices() {
        approved_tests::init_stage_plugins();
        let mut sheet = sim::combat::sheet::Sheet::dev_jedi();
        sheet.feats = sheet
            .feats
            .with(sim::combat::sheet::feats::POWER_ATTACK[0])
            .with(sim::combat::sheet::feats::FLURRY[0]);

        let security_entry = HudTargetEntry {
            icon: "i_security".into(),
            label: b"Security".to_vec(),
            action: HudTargetAction::EngineChoice(1),
            count: None,
        };
        let mut model = KotorHudModel {
            selected_target_col: 2,
            ..Default::default()
        };
        let actions = model.rebuild_object_target_cols(
            None,
            Some(sheet),
            901,
            b"Bash".to_vec(),
            [vec![security_entry], Vec::new()],
            false,
        );

        // No trailing ghost button for empty col 2: only Bash (col 0) and Security (col 1).
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].icon, "i_attack");
        assert_eq!(actions[0].label, b"Bash");
        assert!(actions[0].cycle, "col 0 cycles Bash + known melee feats");
        assert_eq!(actions[1].icon, "i_security");
        assert!(!actions[1].cycle);
        assert_eq!(
            model.selected_target_col, 0,
            "switching to a door target resets selection to col 0 (Bash)"
        );

        // Confirming col 0 emits `queue_push` targeting the door entity.
        let (name, payload) = model.confirm_target_col(0).expect("confirm Bash");
        assert_eq!(name, "queue_push");
        let Some(ClassicAction::QueuePush(pushed)) =
            ClassicAction::decode(tag::QUEUE_PUSH, &payload)
        else {
            panic!("decode queue_push");
        };
        assert_eq!(pushed.target, 901);

        // Cycling col 0 selects a melee feat and confirms via `use_feat`.
        assert!(model.cycle_target(0, 1));
        let (feat_name, feat_payload) = model.confirm_target_col(0).expect("confirm melee feat");
        assert_eq!(feat_name, "use_feat");
        let Some(ClassicAction::UseFeat(feat)) =
            ClassicAction::decode(tag::USE_FEAT, &feat_payload)
        else {
            panic!("decode use_feat");
        };
        assert_eq!(feat.target, 901);

        // Col 1 is an EngineChoice(1) (Security): confirm_target_col returns None,
        // and selected_engine_choice returns Some(1) for `target_view::Acted`.
        assert!(model.confirm_target_col(1).is_none());
        assert_eq!(model.selected_engine_choice(1), Some(1));
    }

    #[test]
    fn classic_gamepad_camera_rig_first_person_and_action_bar() {
        approved_tests::init_stage_plugins();

        // 1. Third-person CameraRig orbits yaw and pitch directly from right-stick degrees.
        let mut rig = session::view_rig::CameraRig::new(0.0);
        rig.step(
            session::view_rig::RigInput {
                orbit_deg: [15.0, -8.0],
                ..Default::default()
            },
            [0.0, 0.0, 0.0],
            1.0 / 60.0,
        );
        assert!(
            (rig.yaw_deg - 345.0).abs() < 1e-3,
            "right-stick right should orbit yaw right (got {})",
            rig.yaw_deg
        );
        assert!(
            rig.pitch_deg < session::view_rig::START_PITCH_DEG,
            "right-stick up (negative pitch_down) should tilt pitch up (got {})",
            rig.pitch_deg
        );

        // Returning from first person syncs the third-person rig's yaw cleanly.
        rig.sync_yaw(125.0);
        assert!((rig.yaw_deg - 125.0).abs() < 1e-3);

        // Standing still preserves manual pitch for character inspection; moving
        // relaxes manual pitch gently back toward the area's default pitch.
        let pitched = rig.pitch_deg;
        for _ in 0..30 {
            rig.step(
                session::view_rig::RigInput {
                    leader_moving: false,
                    ..Default::default()
                },
                [0.0, 0.0, 0.0],
                0.1,
            );
        }
        assert!(
            (rig.pitch_deg - pitched).abs() < 1e-3,
            "standing still must hold manual pitch for character inspection"
        );
        for _ in 0..50 {
            rig.step(
                session::view_rig::RigInput {
                    leader_moving: true,
                    ..Default::default()
                },
                [0.0, 0.0, 0.0],
                0.1,
            );
        }
        assert!(
            (rig.pitch_deg - session::view_rig::START_PITCH_DEG).abs() < 0.2,
            "moving should relax manual pitch back toward default (got {})",
            rig.pitch_deg
        );

        // A grenade bar entry refuses to throw at own_entity when no enemy is targeted.
        let mut grenade_bar = KotorHudModel {
            active: true,
            target_active: false,
            bar_slots: vec![vec![HudBarEntry {
                icon: "iw_fraggren_001".into(),
                count: Some(2),
                dim: false,
                action: HudBarAction::Consumable {
                    kind: consumable_kind::GRENADE,
                    item_id: 99,
                    spell_row: 85,
                },
            }]],
            bar_indices: vec![0],
            ..Default::default()
        };
        assert!(
            grenade_bar.confirm_bar_slot(0, 1).is_none(),
            "bar grenade must never target own_entity without a hostile target"
        );
        grenade_bar.target_active = true;
        grenade_bar.target_entity = 77;
        assert!(grenade_bar.confirm_bar_slot(0, 1).is_some());

        // 2. HostCameraRig yields yaw control in first person and stores live paused angles.
        let mut host_rig = kjk_game::combat_modes::HostCameraRig::default();
        host_rig.reset(true);
        let _ = host_rig.shot([0.0, 0.0, 0.0], 1.63, 40.0, 55.0, |_, to| to);
        assert!(host_rig.yaw_deg().is_some());

        host_rig.sync_first_person(true, 180.0);
        assert!(host_rig.is_first_person());
        assert!(
            host_rig.yaw_deg().is_none(),
            "first person must release rig_yaw so sim_host does not freeze look"
        );
        host_rig.set_paused_first_person_view(Some([-12.0, 210.0, 0.0]));
        assert_eq!(
            host_rig.paused_first_person_view(),
            Some([-12.0, 210.0, 0.0])
        );

        host_rig.sync_first_person(false, 210.0);
        assert!(!host_rig.is_first_person());
        assert_eq!(host_rig.paused_first_person_view(), None);
        assert!(
            (host_rig.yaw_deg().expect("third-person rig yaw") - 180.0).abs() < 1e-3,
            "exiting first person resumes from synced yaw"
        );

        // 3. Shorthand modifier chords parse cleanly and never leak into unmodified bindings.
        let lb_b = kjk_game::settings::mod_pad_chord("LB+B").expect("parse LB+B");
        let lb_x = kjk_game::settings::mod_pad_chord("LB+X").expect("parse LB+X");
        assert_eq!(lb_b.name(), "LB+East");
        assert_eq!(lb_x.name(), "LB+West");

        // 4. Personal action bar gamepad navigation selects, cycles, highlights, and confirms.
        use game_rtwp_hud::kotor_hud_model::{HudBarAction, HudBarEntry};
        let mut bar_model = KotorHudModel {
            active: true,
            bar_nav_active: true,
            bar_slots: vec![
                vec![
                    HudBarEntry {
                        icon: "i_medpac".into(),
                        count: Some(3),
                        dim: false,
                        action: HudBarAction::Consumable {
                            kind: consumable_kind::MEDPAC,
                            item_id: 10,
                            spell_row: 1,
                        },
                    },
                    HudBarEntry {
                        icon: "i_adv_medpac".into(),
                        count: Some(2),
                        dim: false,
                        action: HudBarAction::Consumable {
                            kind: consumable_kind::MEDPAC,
                            item_id: 11,
                            spell_row: 2,
                        },
                    },
                ],
                vec![HudBarEntry {
                    icon: "ip_heal".into(),
                    count: None,
                    dim: false,
                    action: HudBarAction::Power(21),
                }],
            ],
            bar_indices: vec![0, 0],
            ..Default::default()
        };
        let mut sent = Vec::new();
        // Cycle slot 0 down to Advanced Medpac and confirm.
        bar_model.handle_bar_gamepad_nav(
            false,
            false,
            false,
            true,
            true,
            1,
            |k, p| {
                sent.push((k.to_string(), p));
            },
            |_| {},
        );
        assert_eq!(bar_model.selected_bar_slot, 0);
        assert_eq!(bar_model.bar_indices[0], 1);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].0, "menu_used");
        assert_eq!(sent[1].0, "use_consumable");
        let Some(ClassicAction::UseConsumable(med)) =
            ClassicAction::decode(tag::USE_CONSUMABLE, &sent[1].1)
        else {
            panic!("expected use_consumable");
        };
        assert_eq!(
            (med.kind, med.item_id, med.target),
            (consumable_kind::MEDPAC, 11, 1)
        );

        // Step right to slot 1 (Force Heal) and confirm.
        sent.clear();
        bar_model.handle_bar_gamepad_nav(
            false,
            true,
            false,
            false,
            true,
            1,
            |k, p| {
                sent.push((k.to_string(), p));
            },
            |_| {},
        );
        assert_eq!(bar_model.selected_bar_slot, 1);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "use_power");
        let Some(ClassicAction::UsePower(pow)) = ClassicAction::decode(tag::USE_POWER, &sent[0].1)
        else {
            panic!("expected use_power");
        };
        assert_eq!((pow.row, pow.target), (21, 1));

        // 5. Classic suppression suppresses JA LockOn & Orbit while preserving Use, Leader, & Holster.
        assert!(kjk_game::pad::classic_mode_suppressed(
            kjk_game::settings::Action::LockOn
        ));
        assert!(kjk_game::pad::classic_mode_suppressed(
            kjk_game::settings::Action::Orbit
        ));
        assert!(!kjk_game::pad::classic_mode_suppressed(
            kjk_game::settings::Action::Use
        ));
        assert!(!kjk_game::pad::classic_mode_suppressed(
            kjk_game::settings::Action::Leader
        ));
        assert!(!kjk_game::pad::classic_mode_suppressed(
            kjk_game::settings::Action::Holster
        ));

        // 6. Classic walk-to-combat-stance stop uses smoothstep easing over the full
        //    combat stance transition instead of snapping in one frame.
        for (name, result) in kjk_game::gait_probes::combat_stop_probes() {
            assert!(
                result.is_ok(),
                "combat stop probe failed ({name}): {result:?}"
            );
        }

        // 7. Low-ready (`holds::LOWERED`) relaxes drawn weapons to `pause1` out of combat.
        let mut sheet = sim::combat::sheet::Sheet::commoner();
        sheet.weapons[0] = Some(sim::combat::sheet::Weapon::plain(
            2,
            1,
            6,
            (19, 2),
            1,
            [0; 3],
        ));
        let mut fighter = sim::combat::Fighter::of(&sheet);
        fighter.sheath = sim::combat::Sheath::Drawn;
        fighter.last_command.holds = sim::holds::LOWERED;
        let mut entity = sim::EntityState {
            id: sim::SimId(5),
            kind: sim::Kind::Avatar(sim::Seat(0)),
            position: [0.0; 3],
            velocity: [0.0; 3],
            player: None,
            object: None,
            fighter: Some(fighter),
            sheet: Some(sheet),
            retarget_ms: 0,
            life_ms: None,
            going: None,
            missile: None,
        };
        let catalog = session::odyssey_anim::OdysseyClipCatalog::humanoid_supermodel(true);
        let lowered_state = session::odyssey_anim::OdysseyActorState::from_snapshot_entity(
            &entity, &sheet, false, true, 1000,
        );
        assert!(!lowered_state.weapon_drawn);
        let lowered_clip =
            session::odyssey_anim::select_base_clip(&lowered_state, &catalog).map(|c| c.clip);
        assert!(
            matches!(lowered_clip.as_deref(), Some("pause1" | "pause2")),
            "lowered weapon should stand in relaxed pause idle, got {lowered_clip:?}"
        );
        if let Some(f) = entity.fighter.as_mut() {
            f.last_command.holds = 0;
        }
        let raised_state = session::odyssey_anim::OdysseyActorState::from_snapshot_entity(
            &entity, &sheet, false, true, 1000,
        );
        assert!(raised_state.weapon_drawn);
        assert_eq!(
            session::odyssey_anim::select_base_clip(&raised_state, &catalog).map(|c| c.clip),
            Some("g2r1".to_string())
        );
    }
}
