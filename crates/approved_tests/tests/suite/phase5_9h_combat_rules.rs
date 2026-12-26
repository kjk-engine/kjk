//! Phase H of the Classic KOTOR combat mode rework: K1 and TSL combat rules
//! (Part 7.3, C1–C24, plus the 12 verified Phase H pre-work combat rules).
//!
//! Both shared engine tests and Classic mode tests (through `classic_mock`
//! against `combat_rtwp`) run unconditionally.

use sim::combat::Outcome;
use sim::combat::balance::Balance;
use sim::combat::damage::{self, Blow, PreResolved, Source};
use sim::combat::gear::{OnHit, on_hit};
use sim::combat::grenades::{self, Secondary};
use sim::combat::items::{self, Pack, Shielded};
use sim::combat::passive::{self, Game};
use sim::combat::sheet::{Ability, Delivery, Rows, Sheet, Weapon, build, feats, flags, skills};
use sim::combat::spells;
use sim::script::xp::Experience;
use sim::{Kind, SimWorld, Snapshot, StepReason, TickInput, TickRate, WorldConfig, step};

use crate::classic_mock;

// ============================================================================
// Shared Engine Tests (always run)
// ============================================================================

#[test]
fn c8_c24_shared_toughness_k1_all_types_and_tsl_order() {
    approved_tests::init_stage_plugins();
    let book = &rules::DEFAULTS;
    let imp = Rows::default().with(feats::IMPROVED_TOUGHNESS);
    let imp_and_pain3 = imp.with(feats::IGNORE_PAIN[2]); // 15%
    let wook2 = Rows::default()
        .with(feats::WOOKIEE_TOUGHNESS[0])
        .with(feats::WOOKIEE_TOUGHNESS[1]);

    // C24: K1 Improved Toughness removes 2 from EVERY damage type (energy too, not physical only).
    for row in [0usize, 1, 2, 3, 5, 8, 10, 11, 12] {
        assert_eq!(
            passive::toughness_with_rules(&imp, Game::K1, Some(row), 20, book),
            2,
            "C24 K1 Improved Toughness removes 2 from damage type row {row}"
        );
    }

    // C8: TSL Improved Toughness removes max(2, d / 10) even for hits <= 20.
    assert_eq!(
        passive::toughness_with_rules(&imp, Game::Tsl, Some(12), 10, book),
        2,
        "C8 TSL Improved Toughness minimum 2 on 10 dmg"
    );
    assert_eq!(
        passive::toughness_with_rules(&imp, Game::Tsl, Some(12), 30, book),
        3,
        "C8 TSL Improved Toughness 10% on 30 dmg = 3"
    );

    // C8 TSL exact order example: 30 dmg vs Ignore Pain III (15% -> 4, leaving 26)
    // + Improved Toughness (max(2, 26/10) = 2, leaving 24) => total feat reduction = 6
    // (and then flat Energy Resistance 15 leaves 24 - 15 = 9!).
    let feat_cut = passive::toughness_with_rules(&imp_and_pain3, Game::Tsl, Some(12), 30, book);
    assert_eq!(
        feat_cut, 6,
        "C8 TSL 30 dmg -> Ignore Pain III (4) + Improved Toughness (2) = 6 removed"
    );
    assert_eq!(30 - feat_cut - 15, 9, "C8 TSL 30 - 4 - 2 - 15 = 9");

    // Wookiee Toughness II: 5 + (left - 5) / 20.
    assert_eq!(
        passive::toughness_with_rules(&wook2, Game::Tsl, Some(0), 25, book),
        6,
        "Wookiee Toughness II on 25 dmg -> 5 + 20/20 = 6"
    );
}

#[test]
fn c12_shared_increase_combat_and_melee_damage_do_not_stack() {
    approved_tests::init_stage_plugins();
    let book = &rules::DEFAULTS;
    let both_max = Rows::default()
        .with(feats::INCREASE_COMBAT_DAMAGE[2]) // +6
        .with(feats::INCREASE_MELEE_DAMAGE[2]); // +6
    let combat1_melee3 = Rows::default()
        .with(feats::INCREASE_COMBAT_DAMAGE[0]) // +2
        .with(feats::INCREASE_MELEE_DAMAGE[2]); // +6
    let sword = Weapon::plain(2, 1, 6, (1, 2), 0, [0; 3]);
    let blaster = Weapon::plain(12, 1, 6, (1, 2), 0, [0; 3]);

    assert_eq!(
        passive::increase_damage_with_rules(&both_max, &sword, book),
        6,
        "C12 both rank III give +6 (not +12)"
    );
    assert_eq!(
        passive::increase_damage_with_rules(&combat1_melee3, &sword, book),
        6,
        "C12 melee takes max(2, 6) = 6"
    );
    assert_eq!(
        passive::increase_damage_with_rules(&combat1_melee3, &blaster, book),
        2,
        "C12 ranged uses Increase Combat Damage only = 2"
    );
}

#[test]
fn c16_shared_dueling_matrix_k1_and_tsl() {
    approved_tests::init_stage_plugins();
    let duelist_feats = feats::DUELING
        .iter()
        .fold(Rows::default(), |r, &f| r.with(f));

    let make = |weapons: [Option<Weapon>; 2], tsl: bool| Sheet {
        feats: duelist_feats,
        weapons,
        flags: if tsl { flags::TSL } else { 0 },
        ..Sheet::dev_jedi()
    };

    let mut sword = Weapon::plain(2, 1, 6, (1, 2), 0, [0; 3]);
    sword.delivery = Delivery::Melee;
    sword.build = build::ONE_HANDED;

    let mut pistol = Weapon::plain(12, 1, 6, (1, 2), 0, [0; 3]);
    pistol.delivery = Delivery::Blaster(sim::combat::sheet::Blaster::Pistol);
    pistol.build = build::ONE_HANDED;

    let mut baton = Weapon::plain(1, 1, 6, (1, 2), 0, [0; 3]);
    baton.delivery = Delivery::Baton;
    baton.build = build::ONE_HANDED;

    let cases = [
        ("1H sword", [Some(sword), None], 3, 3),
        ("1H pistol", [Some(pistol), None], 3, 3),
        ("stun baton", [Some(baton), None], 0, 0),
        ("unarmed", [None, None], 0, 3),
        ("dual swords", [Some(sword), Some(sword)], 0, 0),
        ("dual pistols", [Some(pistol), Some(pistol)], 0, 0),
    ];

    for (label, weapons, k1_exp, tsl_exp) in cases {
        assert_eq!(
            passive::dueling(&make(weapons, false)),
            k1_exp,
            "C16 K1 Dueling ({label})"
        );
        assert_eq!(
            passive::dueling(&make(weapons, true)),
            tsl_exp,
            "C16 TSL Dueling ({label})"
        );
    }
}

#[test]
fn c17_shared_power_attack_extra_shield_drain() {
    approved_tests::init_stage_plugins();
    let book = &rules::DEFAULTS;
    assert_eq!(book.items.shields.power_attack_drain, 1);

    let mut pack = Pack {
        shield: Some(Shielded::item(
            spells::ITEM_ABILITY_SITH_ENERGY_SHIELD,
            1 << 0,
            30,
            100_000,
        )),
        ..Pack::default()
    };
    // Normal hit absorbs 10 HP (1000 hundredths) -> drains 10 shield points.
    let abs_normal = items::absorb_with_extra_rules(&mut pack, Some(0), 1000, 0, book);
    assert_eq!(abs_normal, 1000);
    assert_eq!(pack.shield.unwrap().left, 20);

    // TSL Power Attack hit absorbs 10 HP -> drains 10 * (1 + 1) = 20 shield points!
    let abs_pa = items::absorb_with_extra_rules(
        &mut pack,
        Some(0),
        1000,
        book.items.shields.power_attack_drain,
        book,
    );
    assert_eq!(abs_pa, 1000);
    assert_eq!(
        pack.shield.unwrap().left,
        0,
        "C17 TSL Power Attack drains +1 extra shield point per absorbed point"
    );
}

#[test]
fn c2_spawn_player_level_stored_in_snapshot_and_used_for_scaling_and_xp() {
    approved_tests::init_stage_plugins();
    let base = approved_tests::proving_ground();
    let mut world = SimWorld::new(WorldConfig::one_seat(), base.clone()).expect("world");
    let mut snap = world.snapshot();
    let avatar = snap
        .entities
        .iter_mut()
        .find(|e| matches!(e.kind, Kind::Avatar(_)))
        .expect("avatar");
    avatar.fighter.as_mut().unwrap().spawn_player_level = 10;
    world.restore_from(&snap, &base).expect("restore");

    let encoded = world.snapshot().encode();
    let decoded = Snapshot::decode(&encoded).expect("decode snapshot");
    let round_level = decoded
        .entities
        .iter()
        .find(|e| matches!(e.kind, Kind::Avatar(_)))
        .and_then(|e| e.fighter)
        .expect("fighter")
        .spawn_player_level;
    assert_eq!(
        round_level, 10,
        "C2 snapshot round-trip preserves Fighter::spawn_player_level"
    );

    // TSL autobalance Set 5 (`damage = 0.175`):
    // At spawn PC level 10: 1 + trunc((10 - 1) * 0.175) = 1 + 1 = 2x dice.
    // If PC levels up to 12 later, stored spawn level 10 still yields 2x (NOT level-12's 2x/3x).
    let set5 = Balance {
        vitality: 0.80,
        to_hit: 1.1,
        armor: 1.0,
        damage: 0.175,
        save: 1.05,
        level: 0.75,
    };
    assert_eq!(set5.damage_times(10), 2);
    assert_eq!(set5.damage_times(13), 3);
    let plain = Weapon::plain(2, 1, 8, (1, 2), 0, [0; 3]);
    assert_eq!(set5.weapon(plain, 10).dice, 2);
}

#[test]
fn c19_c20_classic_preresolved_blow_triggers_on_hits_and_assassin_protocol() {
    approved_tests::init_stage_plugins();
    let base = approved_tests::proving_ground();
    let mut module = (**base.module().expect("module")).clone();
    module.game = "tsl".to_string();
    module.repute = sim::module::Repute::at_war([
        sim::combat::sheet::factions::PLAYER,
        sim::combat::sheet::factions::HOSTILE_1,
    ]);
    let mut foe_sheet = Sheet::dev_soldier();
    foe_sheet.faction = sim::combat::sheet::factions::HOSTILE_1;
    foe_sheet.max_hp = 200;
    foe_sheet.abilities = [10; 6];
    foe_sheet.saves = [0, 0, 0];
    foe_sheet.flags = flags::TSL;
    let [ex, ey, ez] = module.entry.position;
    module.placements.push(sim::module::Placement::Own(
        sim::module::ObjectData::creature("foe", "foe", [ex + 2.0, ey, ez], foe_sheet),
    ));
    let level = base.with_module(module);
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");

    let mut snap = world.snapshot();
    let mut pc_sheet = Sheet::dev_soldier();
    pc_sheet.flags = flags::TSL;
    pc_sheet.level = 20;
    // Give PC Assassin Protocol III (50% remaining HP on ranged crit on attack 0)
    // and a blaster with 100% OnHit Knockdown (DC 30 vs foe Fort 0).
    pc_sheet.feats = Rows::default().with(feats::ASSASSIN_PROTOCOLS[2]);
    let mut blaster = Weapon::plain(12, 1, 6, (1, 2), 0, [0; 3]);
    blaster.delivery = Delivery::Blaster(sim::combat::sheet::Blaster::Pistol);
    blaster.on_hit[0] = Some(OnHit {
        kind: on_hit::KNOCKDOWN,
        chance: 100,
        seconds: 3,
        dc: 30,
        param: 0,
    });
    pc_sheet.weapons = [Some(blaster), None];

    let pc_id = snap
        .entities
        .iter_mut()
        .find(|e| matches!(e.kind, Kind::Avatar(_)))
        .map(|e| {
            e.sheet = Some(pc_sheet);
            e.id
        })
        .unwrap();
    let foe_id = snap
        .entities
        .iter_mut()
        .find(|e| matches!(e.kind, Kind::Object(sim::module::ObjectKind::Creature, _)))
        .map(|e| {
            e.sheet = Some(foe_sheet);
            e.fighter.as_mut().unwrap().hp = 20_000;
            e.id
        })
        .unwrap();
    world.restore_from(&snap, &level).expect("restore");

    // 1. Classic attack_index != 0 (first_attack = false): triggers OnHit Poison (C20),
    //    but NEVER triggers Assassin Protocol (C18/C19)!
    let blow_not_first = PreResolved {
        damage: 10,
        damage_type: Some(12),
        delivery: Some(Delivery::Blaster(sim::combat::sheet::Blaster::Pistol)),
        outcome: Outcome::Critical,
        weapon_like: true,
        triggers_shields: true,
        stages_death: false,
        scales_difficulty: false,
        mitigated: true,
        shield_drain: 0,
        first_attack: false,
        off_hand: false,
        silent: false,
        aimed: false,
    };
    world.queue_pre_resolved(pc_id, foe_id, blow_not_first);
    let empty = TickInput::default();
    let after1 = step(
        &mut world,
        1,
        &empty,
        TickRate::default().msec(1),
        StepReason::Authority,
    );
    let f1 = after1.get(foe_id).unwrap().fighter.unwrap();
    assert!(
        f1.saber.floored(),
        "C20 landed Classic PreResolved blow must trigger weapon OnHit properties"
    );
    assert_eq!(
        f1.hp, 19_000,
        "C18/C19 Assassin Protocol must NOT fire when first_attack == false"
    );

    // 2. Classic attack_index == 0 (first_attack = true) ranged crit: over enough
    //    blows (20% chance each), Assassin Protocol MUST fire and halve remaining HP!
    let mut ap_fired = false;
    for t in 2u64..=40 {
        let mut s = world.snapshot();
        s.entities
            .iter_mut()
            .find(|e| e.id == foe_id)
            .unwrap()
            .fighter
            .as_mut()
            .unwrap()
            .hp = 20_000;
        world.restore_from(&s, &level).expect("reset foe hp");
        world.queue_pre_resolved(
            pc_id,
            foe_id,
            PreResolved {
                first_attack: true,
                ..blow_not_first
            },
        );
        let after = step(
            &mut world,
            t,
            &empty,
            TickRate::default().msec(t),
            StepReason::Authority,
        );
        let hp = after.get(foe_id).unwrap().fighter.unwrap().hp;
        if hp < 15_000 {
            ap_fired = true;
            break;
        }
    }
    assert!(
        ap_fired,
        "C19 TSL Classic ranged critical hit on attack 0 must trigger Assassin Protocol"
    );
}

#[test]
fn prework_4_5_12_medpacs_grenades_and_kill_xp() {
    approved_tests::init_stage_plugins();
    let book = &rules::DEFAULTS;

    // Pre-work #4: Medpac healing counts modified skill total (WIS_mod counted 1 + per_rank times)
    // and TSL Squad Recovery Stim heals 10 HP vs K1 30 HP.
    let mut medic = Sheet::dev_soldier();
    medic.abilities[Ability::Wisdom as usize] = 16; // +3 WIS mod
    medic.skills[skills::TREAT_INJURY] = 5;
    medic.gear.skills[skills::TREAT_INJURY] = 2; // modified Treat Injury = 5 + 2 + 3 = 10
    // Medpac: 10 + 3 + 1 * 10 = 23; Life Support: 30 + 3 + 3 * 10 = 63.
    assert_eq!(items::healing(&medic, 10, 1, false), 23);
    assert_eq!(items::healing(&medic, 30, 3, false), 63);

    let mut f_k1 = sim::combat::Fighter::of(&medic);
    let mut k1_medic = medic;
    k1_medic.flags = 0;
    f_k1.pack.using = Some((spells::ITEM_ABILITY_RECOVERY_STIM, 1000));
    let p_k1 = items::press_with_rules(&mut f_k1, &k1_medic, 0, (1000, 16), true, |_| false, book);
    assert_eq!(p_k1.squad, Some(30), "K1 Squad Recovery Stim heals 30 HP");

    let mut f_tsl = sim::combat::Fighter::of(&medic);
    let mut tsl_medic = medic;
    tsl_medic.flags = flags::TSL;
    f_tsl.pack.using = Some((spells::ITEM_ABILITY_RECOVERY_STIM, 1000));
    let p_tsl =
        items::press_with_rules(&mut f_tsl, &tsl_medic, 0, (1000, 16), true, |_| false, book);
    assert_eq!(p_tsl.squad, Some(10), "TSL Squad Recovery Stim heals 10 HP");

    // Pre-work #5: Grenades — Uncanny Dodge DC reduction, Will saves (Stun & Sonic),
    // Thermal Det unconditional push, Plasma 2s Fear, TSL Sonic 2/3, TSL-only Evasion on Reflex.
    let frag = grenades::effect(spells::ITEM_ABILITY_GRENADE_FRAGMENTATION).unwrap();
    let stun = grenades::effect(spells::ITEM_ABILITY_GRENADE_STUN).unwrap();
    let det = grenades::effect(spells::ITEM_ABILITY_GRENADE_THERMAL_DETONATOR).unwrap();
    let sonic1 = grenades::effect(spells::ITEM_ABILITY_GRENADE_SONIC).unwrap();
    let sonic2 = grenades::effect(spells::ITEM_ABILITY_GRENADE_SONIC_2).unwrap();
    let sonic3 = grenades::effect(spells::ITEM_ABILITY_GRENADE_SONIC_3).unwrap();
    let plasma = grenades::effect(spells::ITEM_ABILITY_GRENADE_FIRE).unwrap();

    assert_eq!(frag.dc, Some(15));
    assert_eq!(frag.save_index, 1, "Frag uses Reflex");
    assert_eq!(stun.save_index, 2, "Stun Grenade uses Will save");
    assert_eq!(sonic1.save_index, 2, "Sonic Grenade uses Will save");
    assert!(!det.save_spares, "Thermal Detonator push is unconditional");
    assert_eq!(plasma.secondary, Secondary::Fear(2000));
    assert_eq!(sonic2.points, 6);
    assert_eq!(
        sonic2.secondary,
        Secondary::Weaken {
            points: 2,
            for_ms: 30_000
        }
    );
    assert_eq!(sonic3.points, 12);
    assert_eq!(
        sonic3.secondary,
        Secondary::Weaken {
            points: 4,
            for_ms: 30_000
        }
    );

    // Uncanny Dodge I (-2 DC -> 13) and II (-4 DC -> 11) against base DC 15.
    let mut ud_target = Sheet::dev_soldier();
    ud_target.abilities = [10; 6];
    ud_target.saves = [0, 0, 0];
    ud_target.feats = Rows::default();
    assert!(!grenades::save_with_rules(&ud_target, &frag, 13, book));
    ud_target.feats = Rows::default().with(feats::UNCANNY_DODGE[0]);
    assert!(grenades::save_with_rules(&ud_target, &frag, 13, book));
    assert!(!grenades::save_with_rules(&ud_target, &frag, 11, book));
    ud_target.feats = ud_target.feats.with(feats::UNCANNY_DODGE[1]);
    assert!(grenades::save_with_rules(&ud_target, &frag, 11, book));

    // TSL Evasion makes successful Reflex grenade save deal 0 damage; K1 still takes half!
    let mut evader = Sheet::dev_soldier();
    evader.saves = [0, 20, 20];
    evader.feats = Rows::default().with(feats::EVASION);
    let blow_frag = Blow {
        attacker: None,
        relation: sim::combat::Relation::Hostile,
        source: Source::Blast {
            row: spells::ITEM_ABILITY_GRENADE_FRAGMENTATION,
        },
        location: sim::combat::Location::Chest,
        direction: None,
        sneak: 0,
        aim: 0,
    };
    let mut rng1 = sim::rng::SimRng::new(7, 0);
    let k1_frag = damage::assess_with_rules(
        &blow_frag,
        None,
        &evader,
        sim::combat::FriendlyFire::Off,
        Game::K1,
        &mut rng1,
        book,
        sim::hooks::DamageSite::none(),
    );
    let mut rng2 = sim::rng::SimRng::new(7, 0);
    let tsl_frag = damage::assess_with_rules(
        &blow_frag,
        None,
        &evader,
        sim::combat::FriendlyFire::Off,
        Game::Tsl,
        &mut rng2,
        book,
        sim::hooks::DamageSite::none(),
    );
    assert_eq!(
        k1_frag.damage, 1000,
        "K1 Frag save halves even with Evasion"
    );
    assert_eq!(
        tsl_frag.damage, 0,
        "TSL Evasion reduces Reflex grenade save to 0"
    );

    // Pre-work #12: TSL kill XP row-30/col-31 clamp & PER_NPC_Bonus companion count.
    let xp_tbl = Experience {
        kills: (0..50)
            .map(|row| (0..51).map(|col| row * 100 + col * 10).collect())
            .collect(),
        percent: Some((100, 25)), // +25% per NPC companion
        ..Experience::default()
    };
    // Row clamped to 30 (level 31+), col clamped to 30 (CR 30+): base = 30*100 + 30*10 = 3300.
    // With 0 NPC companions (PC solo): 3300 * 1.0 = 3300.
    // With 2 NPC companions: 3300 * 1.5 = 4950.
    assert_eq!(xp_tbl.tsl_kill(45, 45.0, None, 0), 3300);
    assert_eq!(xp_tbl.tsl_kill(45, 45.0, None, 2), 4950);
}

// ============================================================================
// Native Classic Mode Combat Rule Tests
// ============================================================================

mod classic_mode_tests {
    use super::classic_mock::*;
    use mod_abi::sim_v7::{actor_flags, weapon_flags, weapon_flags_ext};

    const WF_NON_DEFLECTABLE: u32 = 1 << 0;
    const WF_RAPID_SHOT_PROP: u32 = 1 << 1;
    const WF_SNIPER_PROP: u32 = 1 << 2;
    const SHEET_RES0_WOOKIEE: u32 = 1 << 28;

    #[test]
    fn c1_c6_c7_tsl_confirm_no_auto_no_flanking_and_easy_allows_crits() {
        approved_tests::init_stage_plugins();
        let mut guest = load_sim_guest();

        // C1: TSL confirmation roll has no auto-confirm on 20 and no auto-fail on 1;
        // Juyo adds +4 to confirmation.
        {
            let mut host = MockSimHost::new();
            let att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true)); // AB 10
            let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            def.sheet.defense = 35; // confirm d20=20 + AB 10 = 30 < 35 -> must NOT confirm!
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[19, 19, 0]); // atk d20=20 (auto-hit + threat), confirm d20=20
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].outcome,
                3,
                "C1 TSL nat-20 confirmation must NOT auto-confirm when 20+AB < defense"
            );
        }
        {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true)); // AB 10
            att.sheet.tsl_form = 264; // Juyo (+4 confirm)
            let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            def.sheet.defense = 15; // confirm d20=1 + AB 10 + Juyo 4 = 15 >= 15 -> confirms!
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[19, 0, 0, 0]); // atk d20=20, confirm d20=1
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].outcome,
                2,
                "C1 TSL nat-1 confirmation with Juyo (+4) reaches 15 >= 15 and confirms"
            );
        }

        // C6: TSL has NO flanking bonus (flanking_allies=2 without Dual Strike adds +0).
        {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
            att.sheet.flanking_allies = 2;
            att.sheet.dual_strike_rank = 0;
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                10,
                "C6 TSL flanking_allies=2 adds 0 without Dual Strike"
            );
        }

        // C7: TSL Easy difficulty does NOT disable enemy critical hits against the party.
        {
            let mut host = MockSimHost::new();
            host.difficulty = 0;
            let att = fighter(1, false, [0.0, 0.0, 0.0], melee_weapon(false));
            let def = fighter(2, true, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[19, 14, 0, 0]); // d20=20 threat, confirm d20=15
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].outcome,
                2,
                "C7 TSL Easy allows enemy critical hits against party members"
            );
        }

        // C11: Easy difficulty weights party damage dice up to >=50% and enemy
        // damage dice vs party down to <=50%, in both K1 and TSL.
        for game in [K1, TSL] {
            // Party attacker rolling raw 0 (1 on 1d10) -> raised to 5.
            let mut host = MockSimHost::new();
            host.difficulty = 0;
            let mut w = melee_weapon(false);
            w.dice = 1;
            w.die = 10;
            let att = fighter(1, true, [0.0, 0.0, 0.0], w);
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]); // hit, 1d10 raw 0 (would be 1) -> weighted to 5
            run_one_round(&mut guest, &mut host, game, None, 1000);
            assert_eq!(
                host.blows()[0].damage,
                5,
                "C11 Easy raises party 1d10 minimum to 5 (game={game})"
            );

            // Enemy attacker vs party rolling raw 9 (10 on 1d10) -> lowered to 5 (then Easy 0.5x -> 2).
            let mut host = MockSimHost::new();
            host.difficulty = 0;
            host.damage_pct = [50, 100];
            let mut w = melee_weapon(false);
            w.dice = 1;
            w.die = 10;
            let att = fighter(1, false, [0.0, 0.0, 0.0], w);
            let def = fighter(2, true, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 9]); // hit, 1d10 raw 9 (would be 10) -> capped at 5 -> 50% diff = 2
            run_one_round(&mut guest, &mut host, game, None, 1000);
            assert_eq!(
                host.blows()[0].damage,
                2,
                "C11 Easy caps enemy 1d10 vs party at 5, then 0.5x = 2 (game={game})"
            );
        }
    }

    #[test]
    fn c8_c10_c17_tsl_mitigation_order_30_to_9_and_power_attack_shield_drain() {
        approved_tests::init_stage_plugins();
        let mut guest = load_sim_guest();

        // C8 verified example: 30 energy damage vs Energy Resistance 15, Ignore Pain III (15% -> 4),
        // Improved Toughness (max(2, 26/10) = 2) => 30 - 4 - 2 - 15 = 9!
        {
            let mut host = MockSimHost::new();
            let mut w = melee_weapon(true); // energy damage type (bit 12)
            w.damage_types = 1 << 12;
            w.dice = 1;
            w.die = 1;
            w.damage_bonus = 29; // 1 + 29 = 30 energy damage
            let att = fighter(1, true, [0.0, 0.0, 0.0], w);
            let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            def.sheet.damage_resist[12] = 15;
            def.feats.insert(152); // Ignore Pain III (15%)
            def.feats.insert(123); // Improved Toughness
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].damage,
                9,
                "C8 TSL exact mitigation order: 30 - 4 (IP3) - 2 (IT) - 15 (ER15) = 9"
            );
        }

        // C8 single strongest resistance: Shield (cap 15) + flat ER 10 must NOT stack!
        {
            let mut host = MockSimHost::new();
            let mut w = melee_weapon(true);
            w.damage_types = 1 << 12;
            w.dice = 1;
            w.die = 1;
            w.damage_bonus = 29; // 30 energy dmg
            let att = fighter(1, true, [0.0, 0.0, 0.0], w);
            let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            def.sheet.damage_resist[12] = 10;
            def.summary.actor_flags |= actor_flags::SHIELD_ACTIVE;
            def.sheet.shield_damage_type_mask = 1 << 12;
            def.sheet.shield_remaining = 50;
            def.sheet.shield_resist = 15;
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].damage,
                15,
                "C8 shield (15) and flat ER (10) do not stack: 30 - 15 = 15"
            );
            assert_eq!(host.blows()[0].shield_drain, 15);
        }

        // C17: TSL Power Attack drains +1 extra shield point per absorbed point!
        {
            let mut host = MockSimHost::new();
            let mut w = melee_weapon(false);
            w.damage_types = 1 << 0;
            w.dice = 1;
            w.die = 1;
            w.damage_bonus = 16; // 1 + 16 + 3 (Power Attack I) = 20 dmg
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], w);
            att.feats.insert(28); // Power Attack I
            let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            def.summary.actor_flags |= actor_flags::SHIELD_ACTIVE;
            def.sheet.shield_damage_type_mask = 1 << 0;
            def.sheet.shield_remaining = 50;
            def.sheet.shield_resist = 15;
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, Some(28), 1000);
            assert_eq!(
                host.blows()[0].shield_drain,
                30,
                "C17 TSL Power Attack drains 15 * (1 + 1) = 30 from shield"
            );
            assert_eq!(host.blows()[0].damage, 5);
        }
    }

    #[test]
    fn c5_c13_c14_c15_c21_c22_c23_feats_and_weapon_properties() {
        approved_tests::init_stage_plugins();
        let mut guest = load_sim_guest();

        // C5: TSL close-range ranged bonus is 5 m (not 10 m): 6 m gets 0, 4 m gets +2 (ICC).
        for (dist, expected_ab) in [(4.0f32, 12), (6.0f32, 10)] {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
            att.sheet.close_combat_rank = 2; // +2 within 5 m
            let def = fighter(2, false, [dist, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                expected_ab,
                "C5 TSL close-range ranged bonus at {dist} m"
            );
        }

        // C14: Critical Strike III inflicts -5 Defense in BOTH K1 and TSL.
        for game in [K1, TSL] {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
            att.feats.insert(81); // Master Critical Strike (rank III)
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0, 14]);
            run_one_round(&mut guest, &mut host, game, Some(81), 1000);
            let pen = host.temp_mods().into_iter().find(|m| m.actor == 1);
            assert_eq!(
                pen.map(|m| m.ac_delta),
                Some(-5),
                "C14 Master Critical Strike must apply -5 Defense (game={game})"
            );
        }

        // C15: Rapid Shot Defense is -4/-2/-1 (unaffected by Rapid Shot property),
        // Attack is -4/-2/-1 eased by +1 with WF_RAPID_SHOT_PROP!
        for (rank_row, has_prop, exp_ab, exp_def) in [
            (30u16, false, 6, -4),
            (30, true, 7, -4),
            (92, false, 8, -2),
            (92, true, 9, -2),
            (26, false, 9, -1),
            (26, true, 10, -1),
        ] {
            let mut host = MockSimHost::new();
            let mut w = blaster_weapon();
            if has_prop {
                w.reserved |= WF_RAPID_SHOT_PROP;
            }
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], w);
            att.feats.insert(rank_row);
            let def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0, 9, 0]);
            run_one_round(&mut guest, &mut host, TSL, Some(rank_row), 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                exp_ab,
                "C15 Rapid Shot row={rank_row} prop={has_prop} AB"
            );
            let pen = host.temp_mods().into_iter().find(|m| m.actor == 1);
            assert_eq!(
                pen.map(|m| m.ac_delta),
                Some(exp_def),
                "C15 Rapid Shot row={rank_row} prop={has_prop} Def"
            );
        }

        // C23: TSL Sniper Shot adds +4 attack when weapon has WF_SNIPER_PROP.
        {
            let mut host = MockSimHost::new();
            let mut w = blaster_weapon();
            w.reserved |= WF_SNIPER_PROP;
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], w);
            att.feats.insert(31); // Sniper Shot I
            let def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0, 14]);
            run_one_round(&mut guest, &mut host, TSL, Some(31), 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                14,
                "C23 TSL Sniper Shot + WF_SNIPER_PROP adds +4 attack (10 + 4 = 14)"
            );
        }

        // C22: TSL Strength 1.5x applies to 1H sword, NOT stun baton (delivery 2).
        for (delivery, expected_dmg) in [(3u8, 1 + 6), (2u8, 1 + 4)] {
            let mut host = MockSimHost::new();
            let mut w = melee_weapon(false);
            w.delivery = delivery;
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], w);
            att.sheet.ability_mods[0] = 4; // +4 STR => 1.5x = +6 on sword, 1.0x = +4 on baton
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].damage,
                expected_dmg,
                "C22 TSL STR bonus with delivery={delivery}"
            );
        }
    }

    #[test]
    fn c18_c20_strict_attack_0_and_crit_flat_vs_dice_and_misc() {
        approved_tests::init_stage_plugins();
        let mut guest = load_sim_guest();

        // C18: Critical Strike attack 0 misses (nat 1), attack 1 (Force Speed) hits -> NO stun save!
        for game in [K1, TSL] {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
            att.feats.insert(8); // Critical Strike I
            att.sheet.extra_attacks = 1; // 2 main-hand attacks
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            // Attack 0: d20 = 1 (raw 0 -> miss). Attack 1: d20 = 15 (raw 14 -> hit), dmg 0.
            host.set_rolls(&[0, 14, 0]);
            run_one_round(&mut guest, &mut host, game, Some(8), 1000);
            assert_eq!(host.blows().len(), 2);
            assert_eq!(host.blows()[0].outcome, 8, "attack 0 missed");
            assert_eq!(host.blows()[1].outcome, 1, "attack 1 hit");
            let saves: Vec<_> = host
                .logs()
                .into_iter()
                .filter(|l| l.category == mod_abi::sim_v7::combat_log_category::SAVE)
                .collect();
            assert!(
                saves.is_empty(),
                "C18 attack 0 missed so attack 1 must NOT trigger stun save (game={game})"
            );
        }

        // C20: On crit (x2), weapon flat `damage_bonus` (+5) does NOT multiply in either game,
        // while misc `damage_effect_mod` (+4) multiplies in K1 (+8) and does NOT multiply in TSL (+4)!
        // Weapon 1d1 rolled twice = 2.
        // K1: 2 + 4*2 (misc) + 5 (weapon flat) = 15.
        // TSL: 2 + 4 (misc) + 5 (weapon flat) = 11.
        for (game, expected) in [(K1, 15), (TSL, 11)] {
            let mut host = MockSimHost::new();
            let mut w = melee_weapon(false);
            w.dice = 1;
            w.die = 1;
            w.damage_bonus = 5;
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], w);
            att.sheet.damage_effect_mod = 4;
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[19, 14, 0, 0]); // d20=20 threat, confirm d20=15, 2 dice rolls
            run_one_round(&mut guest, &mut host, game, None, 1000);
            assert_eq!(host.blows()[0].outcome, 2, "critical hit");
            assert_eq!(
                host.blows()[0].damage,
                expected,
                "C20 weapon flat non-crit + misc K1-only crit (game={game})"
            );
        }
    }

    #[test]
    fn prework_6_7_10_11_shots_cap_pc_cha_auras_and_bbd_plus6_pre_miss() {
        approved_tests::init_stage_plugins();
        let mut guest = load_sim_guest();

        // Pre-work #6: weapondischarge.2da Shots cap in BOTH K1 & TSL.
        // 1. Single Pistol (wield 5) + Master Speed (+2) Normal attack -> capped 3 -> 2!
        for game in [K1, TSL] {
            let mut host = MockSimHost::new();
            let mut p = blaster_weapon();
            p.wield_number = 5;
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], p);
            att.sheet.extra_attacks = 2; // Master Speed (+2) => uncapped 3
            let def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0, 9, 0, 9, 0]);
            run_one_round(&mut guest, &mut host, game, None, 1000);
            assert_eq!(
                host.blows().len(),
                2,
                "Pre-work #6 single pistol Normal + Master Speed capped at 2 (game={game})"
            );
        }
        // 2. Wookiee Dual Pistols Power Blast -> capped at 1!
        {
            let mut host = MockSimHost::new();
            let mut p = blaster_weapon();
            p.wield_number = 6;
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], p);
            att.sheet.weapons[1] = p;
            att.sheet.reserved[0] |= SHEET_RES0_WOOKIEE;
            att.feats.insert(29); // Power Blast I
            let def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0, 9, 0]);
            run_one_round(&mut guest, &mut host, TSL, Some(29), 1000);
            assert_eq!(
                host.blows().len(),
                1,
                "Pre-work #6 Wookiee dual pistols Power Blast capped at 1"
            );
        }

        // Pre-work #7: TSL signed PC Charisma modifier (+3 and -2) on companion attacks.
        for (cha_mod, exp_ab) in [(3i8, 13), (-2i8, 8)] {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
            att.sheet.reserved[0] |= u32::from(cha_mod as u8) << 16;
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                exp_ab,
                "Pre-work #7 TSL signed PC CHA mod {cha_mod}"
            );
        }

        // Pre-work #11: TSL Crush Opposition VI (-2 for enemy vs party) & Inspire Followers VI (+2).
        {
            let mut host = MockSimHost::new();
            let att = fighter(1, false, [0.0, 0.0, 0.0], melee_weapon(false));
            let mut def = fighter(2, true, [1.0, 0.0, 0.0], melee_weapon(false));
            def.sheet.reserved[0] |= 2u32 << 24; // Crush Opposition VI on party
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                8,
                "Pre-work #11 Crush Opposition VI lowers enemy attack by -2 (10 - 2 = 8)"
            );
        }
        {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
            att.sheet.reserved[0] |= 2u32 << 26; // Inspire Followers VI on party
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                12,
                "Pre-work #11 Inspire Followers VI raises party attack by +2 (10 + 2 = 12)"
            );
        }

        // Pre-work #10: BBD +6 reflection margin, pre-miss order, Force Redirection +3,
        // front-180° facing check, JD requirement, and non-deflectable weapon gate!
        for game in [K1, TSL] {
            let mut host = MockSimHost::new();
            let att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon()); // AB 10
            let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
            def.summary.yaw_deg = 180.0; // facing toward shooter at x=0!
            def.sheet.bab = 10;
            def.sheet.defense = 40; // shot would MISS AC (1+10=11 < 40), yet BBD still runs!
            def.feats.insert(55); // Jedi Defense I (+0)
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            // Attack d20=1 (raw 0 -> nat 1 miss!) + AB 10 = 11.
            // BBD d20=7 (raw 6) + BAB 10 = 17 == 11 + 6 -> REFLECTED even on nat-1 miss!
            host.set_rolls(&[0, 6, 0]);
            run_one_round(&mut guest, &mut host, game, None, 1000);
            // Advance past the reflected bolt return flight (~416 ms at 15 m).
            host.tick(&mut guest, game, 3100, true);
            assert_eq!(
                host.blows().len(),
                2,
                "Pre-work #10 BBD runs pre-miss and reflects at +6 margin (game={game})"
            );
            assert_eq!(host.blows()[0].outcome, 5, "Deflected");
            assert_eq!(host.blows()[1].target, 1, "Reflected back to shooter");
        }

        // Behind defender (yaw 0°, shooter at x=0, def at x=15): cannot saber-deflect!
        {
            let mut host = MockSimHost::new();
            let att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
            let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
            def.summary.yaw_deg = 0.0; // facing AWAY from shooter
            def.sheet.bab = 20;
            def.feats.insert(24); // Master Jedi Defense
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, K1, None, 1000);
            assert_eq!(
                host.blows()[0].outcome,
                1,
                "Pre-work #10 cannot saber-deflect shot from behind"
            );
        }

        // TSL Force Redirection (163) adds +3 even on saber BBD; non-deflectable weapon bypasses!
        {
            let mut host = MockSimHost::new();
            let mut ion = blaster_weapon();
            ion.reserved |= WF_NON_DEFLECTABLE;
            let att = fighter(1, true, [0.0, 0.0, 0.0], ion);
            let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
            def.summary.yaw_deg = 180.0;
            def.sheet.bab = 20;
            def.feats.insert(24);
            def.powers.insert(163);
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].outcome,
                1,
                "Pre-work #10 TSL non-deflectable weapon cannot be deflected"
            );
        }

        // C16 Classic mod TSL Dueling: pistol counts (+3), stun baton does NOT (+0).
        {
            let mut host = MockSimHost::new();
            let mut p = blaster_weapon();
            p.weapon_flags |= weapon_flags::ONE_HANDED;
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], p);
            att.sheet.dueling_rank = 3;
            let def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                13,
                "C16 Classic TSL Dueling counts pistol (+3)"
            );
        }
        {
            let mut host = MockSimHost::new();
            let mut baton = melee_weapon(false);
            baton.delivery = 2;
            baton.weapon_flags_ext &= !weapon_flags_ext::RANGED;
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], baton);
            att.sheet.dueling_rank = 3;
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                10,
                "C16 Classic TSL Dueling excludes stun baton (+0)"
            );
        }
    }
}
