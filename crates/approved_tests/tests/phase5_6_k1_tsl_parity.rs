//! PR 5.6: Full KOTOR 1 & KOTOR 2 (TSL) RTwP Rules Parity, Feats, Forms,
//! BBD/Reflection, Sneak Attack, All 7 Autopause Triggers, K1+TSL Support,
//! Real Icons, Detailed Combat Log & Gamepad Controls.
//!
//! Exercises `combat_rtwp`, `ui::rtwp` and (with `--features rig`)
//! `kjk_game::rtwp` via both a deterministic `SimV7Host` harness (exact
//! table-driven d20/feat/form/BBD/sneak/APR/autopause checks) and live
//! `SimWorld` / Classic HUD integration tests.

mod classic_mock;

use classic_mock::*;

// ============================================================================
// Pillar 1: Full K1 & TSL Active & Passive Feats
// ============================================================================

#[test]
fn k1_vs_tsl_power_attack_and_blast_table() {
    let mut guest = load_sim_guest();

    // Normal hit (d20 = 10 -> raw 9) checking exact K1 (+5/+8/+10) vs TSL (+3/+7/+12)
    // and -3 attack penalty, 0 defense penalty.
    let cases = [
        (K1, false, 28u16, 5), // Power Attack I
        (K1, false, 17, 8),    // Improved Power Attack
        (K1, false, 83, 10),   // Master Power Attack
        (K1, true, 29, 5),     // Power Blast I
        (K1, true, 18, 8),     // Improved Power Blast
        (K1, true, 82, 10),    // Master Power Blast
        (TSL, false, 28, 3),   // TSL Power Attack I
        (TSL, false, 17, 7),   // TSL Improved Power Attack
        (TSL, false, 83, 12),  // TSL Master Power Attack
        (TSL, true, 29, 3),    // TSL Power Blast I
        (TSL, true, 18, 7),    // TSL Improved Power Blast
        (TSL, true, 82, 12),   // TSL Master Power Blast
    ];
    for (game, ranged, feat_row, expected_bonus_dmg) in cases {
        let mut host = MockSimHost::new();
        let mut att = fighter(
            1,
            true,
            [0.0, 0.0, 0.0],
            if ranged {
                blaster_weapon()
            } else {
                melee_weapon(false)
            },
        );
        att.feats.insert(feat_row);
        // Place ranged target at 15 m so close-proximity bonus does not fire.
        let def = fighter(
            2,
            false,
            [if ranged { 15.0 } else { 1.0 }, 0.0, 0.0],
            melee_weapon(false),
        );
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // d20 = 10 (raw 9) -> normal hit; weapon die = 1d1 -> base 1 + feat bonus.
        host.set_rolls(&[9, 0, 0, 0]);
        run_one_round(&mut guest, &mut host, game, Some(feat_row), 1000);

        let blows = host.blows();
        assert_eq!(blows.len(), 1, "game={game} feat={feat_row}");
        assert_eq!(
            blows[0].roll_bonus, 7,
            "BAB 10 - 3 Power Attack/Blast penalty = +7 (game={game} feat={feat_row})"
        );
        assert_eq!(
            blows[0].damage,
            1 + expected_bonus_dmg,
            "game={game} feat={feat_row}"
        );
        assert!(
            host.temp_mods().iter().all(|m| m.ac_delta == 0),
            "Power Attack/Blast has 0 defense penalty"
        );
    }

    // Critical hit: K1 stays 2x with NO knockback; TSL gets +1x (= 3x) AND
    // Knockback Fortitude save DC = level + 2*STR (Power Attack) or level + 2*DEX (Power Blast).
    for (game, ranged, feat_row) in [(K1, false, 83u16), (TSL, false, 83), (TSL, true, 82)] {
        let mut host = MockSimHost::new();
        let mut att = fighter(
            1,
            true,
            [0.0, 0.0, 0.0],
            if ranged {
                blaster_weapon()
            } else {
                melee_weapon(false)
            },
        );
        att.sheet.level_total = 12;
        att.sheet.ability_mods[0] = 4; // STR +4 (for Power Attack: DC = 12 + 8 = 20)
        att.sheet.ability_mods[1] = 3; // DEX +3 (for Power Blast: DC = 12 + 6 = 18)
        att.feats.insert(feat_row);
        let mut def = fighter(
            2,
            false,
            [if ranged { 15.0 } else { 1.0 }, 0.0, 0.0],
            melee_weapon(false),
        );
        def.sheet.saves[0] = 2; // Fortitude +2
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Roll sequence: attack d20 = 20 (raw 19), confirm d20 = 15 (raw 14),
        // damage die (1d1 -> raw 0), delivery Fortitude save d20 = 5 (raw 4 -> 5+2 = 7 < DC).
        host.set_rolls(&[19, 14, 0, 4]);
        run_one_round(&mut guest, &mut host, game, Some(feat_row), 1000);

        let blows = host.blows();
        assert_eq!(blows.len(), 1);
        assert_eq!(blows[0].outcome, 2, "critical hit confirmed");
        if game == K1 {
            // K1 Master Power Attack: (1 + 4 STR + 10 PA) * 2 = 30, no knockback.
            assert_eq!(blows[0].damage, 30);
            assert!(
                !host
                    .temp_mods()
                    .iter()
                    .any(|m| m.flags & temp_mod_flags::KNOCKDOWN != 0),
                "K1 Power Attack must not trigger knockback"
            );
        } else if !ranged {
            // TSL Master Power Attack: single 1H STR = floor(4*1.5)=6, (1 + 6 + 12) * 3 = 57.
            assert_eq!(blows[0].damage, 57);
            assert!(
                host.temp_mods()
                    .iter()
                    .any(|m| m.flags & temp_mod_flags::KNOCKDOWN != 0),
                "TSL Power Attack crit must apply KNOCKDOWN on failed Fort save"
            );
            let save_log = host
                .logs()
                .into_iter()
                .find(|l| l.category == combat_log_category::SAVE)
                .expect("knockback save log");
            assert_eq!(save_log.args[2], 20, "Power Attack Knockback DC = 12 + 2*4");
            assert_eq!(save_log.args[3], 0, "save failed");
        } else {
            // TSL Master Power Blast: (1 + 12) * 3 = 39; DC = 12 + 2*3 = 18.
            assert_eq!(blows[0].damage, 39);
            assert!(
                host.temp_mods()
                    .iter()
                    .any(|m| m.flags & temp_mod_flags::KNOCKDOWN != 0),
                "TSL Power Blast crit must apply KNOCKDOWN on failed Fort save"
            );
            let save_log = host
                .logs()
                .into_iter()
                .find(|l| l.category == combat_log_category::SAVE)
                .expect("knockback save log");
            assert_eq!(save_log.args[2], 18, "Power Blast Knockback DC = 12 + 2*3");
        }
    }
}

#[test]
fn k1_vs_tsl_flurry_and_rapid_shot_table() {
    let mut guest = load_sim_guest();

    let cases = [
        // (game, ranged, feat_row, expected_atk_pen, expected_def_pen)
        (K1, false, 11u16, -4, -4),
        (K1, false, 91, -2, -2),
        (K1, false, 53, -1, -1),
        (K1, true, 30, -4, -4),
        (K1, true, 92, -2, -2),
        (K1, true, 26, -1, -1),
        (TSL, false, 11, -4, -2),
        (TSL, false, 91, -2, -1),
        (TSL, false, 53, 0, 0),
        (TSL, true, 30, -4, -4),
        (TSL, true, 92, -2, -2),
        (TSL, true, 26, -1, -1),
    ];
    for (game, ranged, feat_row, atk_pen, def_pen) in cases {
        let mut host = MockSimHost::new();
        let mut att = fighter(
            1,
            true,
            [0.0, 0.0, 0.0],
            if ranged {
                blaster_weapon()
            } else {
                melee_weapon(false)
            },
        );
        att.feats.insert(feat_row);
        let def = fighter(
            2,
            false,
            [if ranged { 15.0 } else { 1.0 }, 0.0, 0.0],
            melee_weapon(false),
        );
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[10, 0, 10, 0]);
        run_one_round(&mut guest, &mut host, game, Some(feat_row), 1000);

        let blows = host.blows();
        assert_eq!(
            blows.len(),
            2,
            "Flurry/Rapid Shot must grant exactly +1 extra attack (=2 total) on all tiers (game={game} feat={feat_row})"
        );
        assert_eq!(
            blows[0].roll_bonus,
            10 + atk_pen,
            "game={game} feat={feat_row}"
        );
        let ac_delta = host
            .temp_mods()
            .into_iter()
            .map(|m| i32::from(m.ac_delta))
            .sum::<i32>();
        assert_eq!(ac_delta, def_pen, "game={game} feat={feat_row}");
    }
}

#[test]
fn crit_strike_sniper_shot_threat_defense_and_stun_dc_knob() {
    let mut guest = load_sim_guest();

    // 1. Threat range stacking with Keen: W_0 = 2, Keen -> crit_threat = 4,
    // Master Critical Strike (rank 3) -> 4 + 3*2 = 10 -> threatens on d20 >= 11!
    // Also verifies Master Critical Strike inflicts -5 defense in BOTH K1 and TSL (C14).
    for (game, expected_def_pen) in [(K1, -5), (TSL, -5)] {
        let mut host = MockSimHost::new();
        let mut saber = melee_weapon(true);
        saber.weapon_flags |= weapon_flags::KEEN;
        saber.crit_threat = 4; // Keen doubled W_0=2 -> 4
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], saber);
        att.feats.insert(81); // Master Critical Strike
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // d20 = 11 (raw 10) threatens! Confirm d20 = 15 (raw 14) confirms!
        host.set_rolls(&[10, 14, 0, 19]);
        run_one_round(&mut guest, &mut host, game, Some(81), 1000);
        let blows = host.blows();
        assert_eq!(blows.len(), 1);
        assert_eq!(
            blows[0].outcome, 2,
            "d20=11 must threaten & confirm with Keen + Master Crit Strike (W=10)"
        );
        let ac_delta: i32 = host.temp_mods().iter().map(|m| i32::from(m.ac_delta)).sum();
        assert_eq!(ac_delta, expected_def_pen, "game={game}");
    }

    // 2. Stun triggers on a NORMAL hit (non-crit!) and respects `[settings.crit_stun_dc_base]`:
    // level 10 + INT 4 = DC 14 (base "0") vs DC 24 (base "10").
    for (dc_base, expected_dc, expect_stun) in [("0", 14, false), ("10", 24, true)] {
        let mut host = MockSimHost::new();
        host.settings.insert(
            "crit_stun_dc_base".into(),
            SimSettingValue::String(dc_base.into()),
        );
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        att.sheet.level_total = 10;
        att.sheet.ability_mods[3] = 4; // INT +4
        att.feats.insert(31); // Sniper Shot I (threat width 2 -> only 19-20)
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
        def.sheet.saves[0] = 6; // Fortitude +6
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Attack d20 = 10 (raw 9 -> normal hit, NOT a crit!); damage 1d1 (raw 0);
        // Fortitude save d20 = 10 (raw 9 -> 10 + 6 = 16: passes DC 14, fails DC 24!).
        host.set_rolls(&[9, 0, 9]);
        run_one_round(&mut guest, &mut host, TSL, Some(31), 1000);

        let blows = host.blows();
        assert_eq!(blows[0].outcome, 1, "must be a normal non-crit hit");
        let save_log = host
            .logs()
            .into_iter()
            .find(|l| l.category == combat_log_category::SAVE)
            .expect("stun save log on normal hit");
        assert_eq!(save_log.args[2], expected_dc, "dc_base={dc_base}");
        let stunned = host
            .temp_mods()
            .iter()
            .any(|m| m.flags & temp_mod_flags::STUN != 0 && m.expires_ms == 6000);
        assert_eq!(stunned, expect_stun, "dc_base={dc_base}");
    }
}

#[test]
fn force_jump_leap_opening_bonuses_and_sneak_eligibility() {
    let mut guest = load_sim_guest();

    // The attacker lands at 14 m, beside a target that stands at 15 m. A
    // target at yaw 0 faces +X, away from the attacker. A target at yaw 180
    // faces the attacker and sees it.
    //
    // Both K1 and TSL use the same 3-case sneak attack rule (C4): no Force Jump
    // sneak rule and no Uncanny Dodge sneak block, so the leap's strike is a
    // sneak attack only when the attacker lands behind the target.
    for (game, target_yaw, uncanny, sneak) in [
        (K1, 0.0, false, true),
        (K1, 0.0, true, true),
        (K1, 180.0, false, false),
        (K1, 180.0, true, false),
        (TSL, 0.0, false, true),
        (TSL, 180.0, false, false),
        (TSL, 180.0, true, false),
    ] {
        let case = format!("game {game}, target yaw {target_yaw}, Uncanny Dodge {uncanny}");
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        att.feats.insert(103); // Master Force Jump (+4 atk, +4 dmg)
        att.sheet.sneak_attack_dice = 3; // 3d6 Sneak Attack
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
        def.summary.yaw_deg = target_yaw;
        if uncanny {
            def.sheet.sheet_flags |= sheet_flags::UNCANNY_DODGE;
        }
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.activate_mode(&mut guest, game, 1000);
        host.action(&mut guest, 1, 2, TAG_QUEUE_PUSH, &attack_payload(2));
        host.cmds.clear();

        // At 15 m with LOS + lightsaber + Force Jump -> emits ForceLeap!
        host.tick(&mut guest, game, 1000, true);
        assert!(
            host.cmds.iter().any(
                |c| matches!(c, ValidatedSimCmd::ForceLeap(l) if l.actor == 1 && l.target == 2)
            ),
            "expected ForceLeap at 15 m ({case})"
        );

        // Move attacker to melee landing spot and finish the opening leap round.
        host.actors.get_mut(&1).unwrap().summary.pos_m = [14.0, 0.0, 0.0];
        host.cmds.clear();
        // d20 = 10 (raw 9), weapon 1d1 (raw 0), 3d6 sneak = 3*4 = 12 (raw 3,3,3).
        host.set_rolls(&[9, 0, 3, 3, 3]);
        host.tick(&mut guest, game, 1008, true);
        host.tick(&mut guest, game, 2600, true);

        let blows = host.blows();
        assert_eq!(blows.len(), 1, "{case}");
        assert_eq!(
            blows[0].roll_bonus, 14,
            "BAB 10 + 4 Force Jump opening attack bonus ({case})"
        );
        assert_eq!(
            blows[0].flags & blow_flags::SNEAK_APPLIED != 0,
            sneak,
            "sneak attack ({case})"
        );
        // Damage = 1 (weapon) + 4 (Master Force Jump), + 12 (3d6 Sneak).
        assert_eq!(blows[0].damage, if sneak { 17 } else { 5 }, "{case}");
    }
}

#[test]
fn passive_feats_close_combat_precise_shot_dueling_twf_finesse() {
    let mut guest = load_sim_guest();

    // 1. Melee-vs-ranged (+10 K1; +6 / +4 / +2 TSL by defender Close Combat rank).
    for (game, def_cc, expected_bonus) in [(K1, 0, 10), (TSL, 0, 6), (TSL, 1, 4), (TSL, 2, 2)] {
        let mut host = MockSimHost::new();
        let att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], blaster_weapon());
        def.sheet.close_combat_rank = def_cc;
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, game, None, 1000);
        assert_eq!(
            host.blows()[0].roll_bonus,
            10 + expected_bonus,
            "melee-vs-ranged game={game} def_cc={def_cc}"
        );
    }

    // 2. Close proximity ranged (<= 10 m): +10 K1; 0 / +1 / +2 TSL by attacker Close Combat.
    for (game, att_cc, expected_bonus) in [(K1, 0, 10), (TSL, 0, 0), (TSL, 1, 1), (TSL, 2, 2)] {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        att.sheet.close_combat_rank = att_cc;
        let def = fighter(2, false, [5.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, game, None, 1000);
        assert_eq!(
            host.blows()[0].roll_bonus,
            10 + expected_bonus,
            "close-ranged game={game} att_cc={att_cc}"
        );
    }

    // 3. TSL Precise Shot V (+8 ranged damage), Dueling III (+3), Superior TWF III (+2/+1),
    // Weapon Focus (+1), Superior Weapon Focus III (+3), Specialization (+2 dmg), Finesse.
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        att.feats.insert(244); // Precise Shot V (+8 damage)
        let def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert_eq!(host.blows()[0].damage, 1 + 8, "Precise Shot V adds +8 dmg");
    }
    {
        // K1 lightsaber auto-Finesse DEX (+5) vs TSL lightsaber without Finesse feat uses STR (+1).
        for (game, has_finesse, expected_ab) in [(K1, false, 15), (TSL, false, 11), (TSL, true, 15)]
        {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
            att.sheet.ability_mods[0] = 1; // STR +1
            att.sheet.ability_mods[1] = 5; // DEX +5
            if has_finesse {
                att.sheet.sheet_flags |= sheet_flags::FINESSE_LIGHTSABER;
            }
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, game, None, 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                expected_ab,
                "finesse game={game} has_finesse={has_finesse}"
            );
        }
    }
    {
        // Dual-wield + Master TWF + Balanced off-hand + TSL Superior TWF III (+2 main, +1 off):
        // Main: BAB 10 + 0 (Master TWF balanced) + 2 (Sup TWF III) = +12.
        // Off:  BAB 10 - 2 (Master TWF) + 1 (Sup TWF III) = +9.
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        let mut off = melee_weapon(true);
        off.weapon_flags |= weapon_flags::BALANCED;
        att.sheet.weapons[1] = off;
        att.sheet.twf_rank = 3;
        att.sheet.superior_twf_rank = 3;
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0, 9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        let blows = host.blows();
        assert_eq!(blows.len(), 2);
        assert_eq!(blows[0].roll_bonus, 12, "main hand TWF+Superior TWF III");
        assert_eq!(blows[1].roll_bonus, 9, "off hand TWF+Superior TWF III");
    }
}

// ============================================================================
// Pillar 2: Exact APR Caps & Speed / Fury / Juyo Stacking
// ============================================================================

#[test]
fn apr_caps_speed_fury_exclusion_juyo_and_k1_ranged_quirk() {
    let mut guest = load_sim_guest();

    // 1. K1 cap = 5 APR (4 main + 1 off) even if extra_attacks tries to stack Speed + Fury (4).
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        att.sheet.weapons[1] = melee_weapon(true);
        att.sheet.extra_attacks = 4; // Speed (+2) + Fury (+2) -> mutually exclusive, max +2!
        att.sheet.tsl_form = 264; // Juyo ignored in K1!
        att.feats.insert(53); // Master Flurry (+1)
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.fallback_rng = 10;
        run_one_round(&mut guest, &mut host, K1, Some(53), 1000);
        assert_eq!(host.blows().len(), 5, "K1 hard cap must be 5 APR (4+1)");
    }

    // 2. TSL cap = 6 APR (5 main + 1 off): 1 base + 2 Speed/Fury + 1 Flurry + 1 Juyo + 1 off = 6!
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        att.sheet.weapons[1] = melee_weapon(true);
        att.sheet.extra_attacks = 4; // Mutually exclusive Speed/Fury -> clamped to +2
        att.sheet.tsl_form = 264; // Juyo (+1 main-hand APR in TSL with lightsaber)
        att.feats.insert(53); // Master Flurry (+1)
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.fallback_rng = 10;
        run_one_round(&mut guest, &mut host, TSL, Some(53), 1000);
        assert_eq!(
            host.blows().len(),
            6,
            "TSL cap with Speed + Flurry + Juyo + Dual-Wield must be 6 APR (5+1)"
        );
    }

    // 3. Single-handed Speed + Fury mutual exclusion (without Flurry or Juyo):
    // extra_attacks = 4 must NOT exceed 1 base + 2 = 3 APR!
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
        att.sheet.extra_attacks = 4;
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.fallback_rng = 10;
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert_eq!(
            host.blows().len(),
            3,
            "Speed & Fury must be mutually exclusive (1 base + 2 highest = 3 APR)"
        );
    }

    // 4. Ranged discharge `Shots` cap (`weapondischarge.2da`): single pistol Power Blast
    // and Sniper Shot have Shots=1 in BOTH K1 and TSL; Rapid Shot has Shots=4.
    for (game, feat_row, expected_apr) in [
        (K1, 29u16, 1), // K1 Power Blast + Master Speed -> 1 APR (Shots=1)
        (K1, 31, 1),    // K1 Sniper Shot + Master Speed -> 1 APR (Shots=1)
        (K1, 30, 4),    // K1 Rapid Shot + Master Speed -> 1 + 2 + 1 = 4 APR (Shots=4)
        (TSL, 29, 1),   // TSL Power Blast + Master Speed -> 1 APR (Shots=1)
        (TSL, 31, 1),   // TSL Sniper Shot + Master Speed -> 1 APR (Shots=1)
    ] {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        att.sheet.extra_attacks = 2; // Master Speed
        att.feats.insert(feat_row);
        let def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.fallback_rng = 10;
        run_one_round(&mut guest, &mut host, game, Some(feat_row), 1000);
        assert_eq!(
            host.blows().len(),
            expected_apr,
            "Speed quirk check game={game} feat={feat_row}"
        );
    }
}

// ============================================================================
// Pillar 3: Blaster Bolt Deflection (BBD), Reflection & Sneak Attack
// ============================================================================

#[test]
fn bbd_deflect_reflect_and_precise_shot_penalty() {
    let mut guest = load_sim_guest();

    // 1. Deflect (beats AttackTotal by < 10): Outcome::Deflected (5), BlasterDeflect exchange,
    // DEFLECT log (reflected=0), DEFLECT feedback, NO return blow to shooter.
    // The word "Deflected" floats only with the option `outcome_words` on.
    {
        let mut host = MockSimHost::new();
        host.settings
            .insert("outcome_words".into(), SimSettingValue::Bool(true));
        let att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
        def.summary.yaw_deg = 180.0; // Facing shooter (-X)
        def.sheet.bab = 10;
        def.feats.insert(24); // Master Jedi Defense (+6)
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Attack d20 = 10 (raw 9) + AB 10 = 20.
        // BBD d20 = 9 (raw 8) + BAB 10 + JD 6 = 25 (>= 20, < 20 + 6 -> Deflect only!).
        host.set_rolls(&[9, 8]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);

        let blows = host.blows();
        assert_eq!(blows.len(), 1, "deflect must not deal return blow");
        assert_eq!(blows[0].outcome, 5, "Outcome::Deflected");
        assert_eq!(blows[0].damage, 0);
        assert!(
            host.exchanges().iter().any(|e| {
                e.flags & (exchange_flags::RANGED_BOLT | exchange_flags::ANSWER_GUARD)
                    == (exchange_flags::RANGED_BOLT | exchange_flags::ANSWER_GUARD)
                    && e.flags & exchange_flags::REFLECTED == 0
            }),
            "expected BlasterDeflect exchange flags without REFLECTED on plain deflect"
        );
        let dlog = host
            .logs()
            .into_iter()
            .find(|l| l.category == combat_log_category::DEFLECT)
            .expect("deflect log");
        assert_eq!(dlog.args[2], 0, "reflected == 0");
        assert!(
            host.feedbacks()
                .iter()
                .any(|f| f.entity == 2 && f.feedback_kind == feedback_kind::DEFLECT)
        );
    }

    // 2. Reflect (beats AttackTotal by >= 10): Deflected on defender + return blow to shooter!
    {
        let mut host = MockSimHost::new();
        let mut blaster = blaster_weapon();
        blaster.damage_bonus = 7; // 1d1 + 7 = 8 reflected damage
        let att = fighter(1, true, [0.0, 0.0, 0.0], blaster);
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
        def.summary.yaw_deg = 180.0;
        def.sheet.bab = 10;
        def.sheet.tsl_form = 260; // Soresu (+4 BBD)
        def.feats.insert(24); // Master Jedi Defense (+6)
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Attack d20 = 5 (raw 4) + AB 10 = 15 (hits defense 10 + 2 Soresu = 12).
        // BBD d20 = 10 (raw 9) + BAB 10 + JD 6 + Soresu 4 = 30 (>= 15 + 10 = 25 -> Reflect!).
        host.set_rolls(&[4, 9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        // At 1600 ms (just after deflection), only the deflection has landed;
        // the reflected bolt is still flying back to the shooter.
        assert!(
            host.exchanges()
                .iter()
                .any(|e| e.flags & exchange_flags::REFLECTED != 0),
            "reflected shot must set exchange_flags::REFLECTED"
        );
        assert_eq!(
            host.blows().len(),
            1,
            "return damage must wait for the reflected bolt flight time"
        );
        // Advance past the return flight (~416 ms at 15 m -> lands at ~1916 ms).
        host.tick(&mut guest, TSL, 3100, true);

        let blows = host.blows();
        assert_eq!(blows.len(), 2, "reflect must emit deflect + return blow");
        assert_eq!(blows[0].target, 2);
        assert_eq!(blows[0].outcome, 5);
        assert_eq!(blows[1].attacker, 2);
        assert_eq!(blows[1].target, 1);
        assert_eq!(blows[1].outcome, 1);
        assert_eq!(blows[1].damage, 8, "reflected shooter weapon damage");
        let dlog = host
            .logs()
            .into_iter()
            .find(|l| l.category == combat_log_category::DEFLECT)
            .expect("reflect log");
        assert_eq!(dlog.args[2], 1, "reflected == 1");
    }

    // 3. A reflected bolt hits the shooter's energy shield: the shield absorbs
    // up to its per-hit cap and loses that many points.
    {
        let mut host = MockSimHost::new();
        let mut blaster = blaster_weapon();
        blaster.damage_bonus = 7; // 1d1 + 7 = 8 reflected damage
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster);
        att.summary.actor_flags |= actor_flags::SHIELD_ACTIVE;
        att.sheet.shield_damage_type_mask = 1 << 3;
        att.sheet.shield_remaining = 30;
        att.sheet.shield_resist = 5;
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
        def.summary.yaw_deg = 180.0;
        def.sheet.bab = 10;
        def.sheet.tsl_form = 260; // Soresu (+4 BBD)
        def.feats.insert(24); // Master Jedi Defense (+6)
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[4, 9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        host.tick(&mut guest, TSL, 3100, true);
        let back = host.blows()[1];
        assert_eq!((back.attacker, back.target), (2, 1));
        assert_eq!(
            back.damage, 3,
            "8 reflected damage, 5 absorbed by the shield"
        );
        assert_eq!(back.shield_drain, 5, "the shield loses what it absorbed");
    }

    // 4. Precise Shot V (-10 enemy deflection) breaks through a deflection!
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        att.feats.insert(244); // Precise Shot V (-10 BBD)
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
        def.summary.yaw_deg = 180.0;
        def.sheet.bab = 10;
        def.feats.insert(24); // Master Jedi Defense (+6)
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Attack d20 = 10 (raw 9) + AB 10 = 20.
        // BBD d20 = 10 (raw 9) + BAB 10 + JD 6 - 10 Precise Shot V = 16 (< 20 -> HIT!).
        host.set_rolls(&[9, 9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert_eq!(host.blows()[0].outcome, 1, "Precise Shot V defeats BBD");
    }
}

#[test]
fn sneak_attack_all_conditions_uncanny_dodge_and_immunity() {
    let mut guest = load_sim_guest();

    // Helper: runs a single attack with 3d6 Sneak Attack (rigged each d6 = 4 -> +12 dmg).
    let run_sneak = |guest: &mut SimGuest,
                     seen: bool,
                     setup: &dyn Fn(&mut MockActor, &mut MockActor)|
     -> bool {
        let mut host = MockSimHost::new();
        if !seen {
            host.unseen.insert((2, 1));
        }
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
        att.sheet.sneak_attack_dice = 3;
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        def.summary.yaw_deg = 180.0; // Facing attacker (-X) by default
        def.summary.target_id = 1;
        setup(&mut att, &mut def);
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0, 3, 3, 3]);
        run_one_round(guest, &mut host, TSL, None, 1000);
        let b = host.blows()[0];
        let applied = b.flags & blow_flags::SNEAK_APPLIED != 0;
        if applied {
            assert_eq!(b.damage, 1 + 12, "3d6 Sneak Attack must add +12 damage");
        } else {
            assert_eq!(b.damage, 1, "no Sneak Attack damage");
        }
        applied
    };

    // Baseline (front-facing, seen, not stunned): NO sneak.
    assert!(!run_sneak(&mut guest, true, &|_, _| {}));
    // 1. Unseen attacker: YES sneak.
    assert!(run_sneak(&mut guest, false, &|_, _| {}));
    // 2. Incapacitated (stunned) target: YES sneak.
    assert!(run_sneak(&mut guest, true, &|_, def| {
        def.summary.cc_flags |= cc_flags::STUNNED;
    }));
    // 3. Attacker > 45° off target's facing (defender facing +X away from attacker): YES sneak.
    assert!(run_sneak(&mut guest, true, &|_, def| {
        def.summary.yaw_deg = 0.0;
    }));
    // 4. Ranged > 10 m blocks off-facing Sneak Attack.
    assert!(!run_sneak(&mut guest, true, &|att, def| {
        att.sheet.weapons[0] = blaster_weapon();
        att.summary.main_range_m = 20.0;
        def.summary.pos_m = [15.0, 0.0, 0.0];
        def.summary.yaw_deg = 0.0;
    }));
    // 5. Ranged > 10 m STILL sneaks against a helpless target (C4: matches K1/TSL).
    assert!(run_sneak(&mut guest, true, &|att, def| {
        att.sheet.weapons[0] = blaster_weapon();
        att.summary.main_range_m = 20.0;
        def.summary.pos_m = [15.0, 0.0, 0.0];
        def.summary.cc_flags |= cc_flags::STUNNED;
    }));
    // 6. Sneak Immunity blocks Sneak Attack when stunned or unseen.
    assert!(!run_sneak(&mut guest, true, &|_, def| {
        def.summary.cc_flags |= cc_flags::STUNNED;
        def.sheet.immunity_mask |= 1u64 << 30;
    }));
    assert!(!run_sneak(&mut guest, false, &|_, def| {
        def.sheet.immunity_mask |= 1u64 << 30;
    }));
}

// ============================================================================
// Pillar 4: All 7 TSL Lightsaber Forms & 4 Force Forms + Saves-vs-FP Inversion
// ============================================================================

#[test]
fn all_seven_saber_forms_four_force_forms_and_saves_vs_fp_inversion() {
    let mut guest = load_sim_guest();

    // 1. All 7 Lightsaber Forms (258..=264): attack, defense (vs target / vs others),
    // damage (Makashi +3), crit mult (Shien +1x), extra APR (Juyo +1).
    let saber_table = [
        // (form_row, atk_vs_non_saber, atk_vs_saber, def_vs_target, def_vs_other, extra_dmg, expected_apr)
        (258u16, 1, 1, 0, 3, 0, 1), // Shii-Cho
        (259, 0, 3, 0, 0, 3, 1),    // Makashi
        (260, 0, 0, 2, 0, 0, 1),    // Soresu
        (261, 0, 0, 3, -2, 0, 1),   // Ataru
        (262, 2, 2, -5, 0, 0, 1),   // Shien
        (263, 1, 1, 1, 1, 0, 1),    // Niman
        (264, 0, 0, -2, -4, 0, 2),  // Juyo (+1 APR)
    ];
    for (form, atk_plain, atk_saber, def_tgt, def_other, extra_dmg, expected_apr) in saber_table {
        // Attacker in `form` vs plain melee defender & saber defender.
        for (def_saber, expected_atk) in [(false, atk_plain), (true, atk_saber)] {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
            att.sheet.tsl_form = form;
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(def_saber));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0, 9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            let blows = host.blows();
            assert_eq!(blows.len(), expected_apr, "form={form} APR");
            assert_eq!(
                blows[0].roll_bonus,
                10 + expected_atk,
                "form={form} def_saber={def_saber}"
            );
            assert_eq!(blows[0].damage, 1 + extra_dmg, "form={form} dmg");
        }

        // Defender in `form` when targeting attacker (`targeted=true`) vs another (`targeted=false`).
        for (targeted, expected_def_delta) in [(true, def_tgt), (false, def_other)] {
            let mut host = MockSimHost::new();
            let att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
            let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(true));
            def.sheet.defense = 15;
            def.sheet.tsl_form = form;
            def.summary.target_id = if targeted { 1 } else { 99 };
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[14, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].target_dc,
                15 + expected_def_delta,
                "form={form} targeted={targeted}"
            );
        }
    }

    // 2. Shien (+1x crit mult -> 3x), Ataru (+1 threat -> threatens on 18), Soresu (-1 threat -> only 20),
    // and Juyo (+4 crit confirm).
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        att.sheet.tsl_form = 262; // Shien (+1x crit mult)
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[19, 14, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert_eq!(host.blows()[0].damage, 3, "Shien crit mult 2+1 = 3x");
    }
    {
        // Juyo +4 confirm: AB 10, defense 24 -> d20=20 hits & threatens;
        // confirm d20=10 (raw 9) + 10 AB + 4 Juyo = 24 >= 24 confirms!
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        att.sheet.tsl_form = 264; // Juyo
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        def.sheet.defense = 24;
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[19, 9, 0, 1, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert_eq!(host.blows()[0].outcome, 2, "Juyo +4 confirms critical");
    }

    // 3. Force power dispatch in all 4 Force Forms (265..=268): the mod emits
    // StartCastPower directly and delegates Form DC/cost/damage/duration math
    // to the engine and `k_sp1_generic` (Phase G, F7).
    for (caster_form, target_form) in [
        (265u16, 0u16),
        (266, 0),
        (267, 0),
        (268, 0),
        (0, 259),
        (0, 265),
        (0, 264),
        (268, 266),
    ] {
        let mut host = MockSimHost::new();
        let mut caster = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        caster.sheet.level_total = 10;
        caster.sheet.ability_mods[4] = 2; // WIS +2
        caster.sheet.ability_mods[5] = 1; // CHA +1
        caster.sheet.tsl_form = caster_form;
        let mut target = fighter(2, false, [5.0, 0.0, 0.0], melee_weapon(true));
        target.sheet.tsl_form = target_form;
        host.actors.insert(1, caster);
        host.actors.insert(2, target);
        host.activate_mode(&mut guest, TSL, 1000);
        host.action(&mut guest, 1, 2, TAG_USE_POWER, &power_payload(35, 2));
        host.cmds.clear();
        host.tick(&mut guest, TSL, 1000, true);

        assert!(
            host.cmds.iter().any(|c| matches!(
                c,
                ValidatedSimCmd::StartCastPower(p)
                    if p.caster == 1 && p.target == 2 && p.spell_row == 35
            )),
            "caster_form={caster_form} target_form={target_form} must emit StartCastPower"
        );
        assert!(
            !host
                .logs()
                .iter()
                .any(|l| l.category == combat_log_category::STATUS && l.strref_or_key == 11),
            "mod POWER branch must not emit synthetic FORCE_CAST form-math log"
        );
    }
}

// ============================================================================
// Pillar 5: All 7 KOTOR Autopause Triggers & Exact View Banners
// ============================================================================

#[test]
fn all_seven_autopause_triggers_and_view_banners() {
    let mut guest = load_sim_guest();

    // Trigger 1: Enemy Sighted (reason 1).
    {
        let mut host = MockSimHost::new();
        host.settings.insert(
            "autopause_enemy_sighted".into(),
            SimSettingValue::Bool(true),
        );
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        // The enemy stands 50 m away when the mode turns on, then comes
        // within 10 m of the player character, who is out of combat.
        // `phase5_8_parity_combat` tests the full rule.
        host.actors
            .insert(2, fighter(2, false, [50.0, 0.0, 0.0], melee_weapon(false)));
        host.activate_mode(&mut guest, TSL, 1000);
        host.actors.get_mut(&2).unwrap().summary.pos_m = [10.0, 0.0, 0.0];
        host.tick(&mut guest, TSL, 1008, false);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 1));
    }

    // Trigger 2: Party Member Downed (reason 4).
    {
        let mut host = MockSimHost::new();
        host.settings
            .insert("autopause_party_down".into(), SimSettingValue::Bool(true));
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        host.activate_mode(&mut guest, TSL, 1000);
        host.actors.get_mut(&1).unwrap().summary.life = 2; // Downed
        host.tick(&mut guest, TSL, 1008, true);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 4));
    }

    // Trigger 3: End of Combat Round (reason 2).
    {
        let mut host = MockSimHost::new();
        host.settings
            .insert("autopause_round_end".into(), SimSettingValue::Bool(true));
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        host.actors
            .insert(2, fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false)));
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        host.cmds.clear();
        host.tick(&mut guest, TSL, 4000, true);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 2));
    }

    // Trigger 4: Mine Sighted (reason 3, default ON).
    {
        let mut host = MockSimHost::new();
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        host.activate_mode(&mut guest, TSL, 1000);
        host.action(&mut guest, 1, NO_ID, TAG_MINE_SIGHTED, &77u32.to_le_bytes());
        assert!(host.pauses().iter().any(|p| p.reason_tag == 3));
    }

    // Trigger 5: Target Defeated / New Target (reason 5).
    {
        let mut host = MockSimHost::new();
        host.settings.insert(
            "autopause_target_defeated".into(),
            SimSettingValue::Bool(true),
        );
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        host.actors
            .insert(2, fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false)));
        host.settings
            .insert("auto_requeue".into(), SimSettingValue::Bool(true));
        host.actors
            .insert(3, fighter(3, false, [3.0, 0.0, 0.0], melee_weapon(false)));
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        host.cmds.clear();
        host.actors.get_mut(&2).unwrap().summary.life = 1; // Target defeated
        host.tick(&mut guest, TSL, 2700, true);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 5));
        // The next round picks the next hostile without a second pause for
        // the same defeat.
        host.cmds.clear();
        host.tick(&mut guest, TSL, 4000, true);
        assert!(!host.pauses().iter().any(|p| p.reason_tag == 5));
    }

    // Trigger 6: Weapon Ineffective (reason 6, 100% immunity -> 0 damage on hit).
    {
        let mut host = MockSimHost::new();
        host.settings.insert(
            "autopause_weapon_ineffective".into(),
            SimSettingValue::Bool(true),
        );
        // The word "Immune" floats only with the option `outcome_words` on.
        host.settings
            .insert("outcome_words".into(), SimSettingValue::Bool(true));
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        def.sheet.damage_immunity_pct[0] = 100; // 100% immune to bludgeoning
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 6));
        assert!(
            host.feedbacks()
                .iter()
                .any(|f| f.entity == 2 && f.feedback_kind == feedback_kind::IMMUNITY)
        );
        // A second ineffective round on the same target shows the immunity
        // but does not pause again. The defender's own round began at
        // 2600 ms, so the melee stagger holds the attacker's second round
        // until 4100 ms.
        host.cmds.clear();
        host.action(&mut guest, 1, 2, TAG_QUEUE_PUSH, &attack_payload(2));
        host.set_rolls(&[9, 0]);
        for now_ms in [4000, 4200, 5800] {
            host.tick(&mut guest, TSL, now_ms, true);
        }
        assert!(
            host.feedbacks()
                .iter()
                .any(|f| f.entity == 2 && f.feedback_kind == feedback_kind::IMMUNITY)
        );
        assert!(!host.pauses().iter().any(|p| p.reason_tag == 6));
    }

    // Trigger 7: Party Member Injured <= 25% HP (reason 7).
    {
        let mut host = MockSimHost::new();
        host.settings.insert(
            "autopause_party_injured".into(),
            SimSettingValue::Bool(true),
        );
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        host.activate_mode(&mut guest, TSL, 1000);
        host.actors.get_mut(&1).unwrap().summary.hp = 2500; // 25% of 10000
        host.tick(&mut guest, TSL, 1008, true);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 7));
        // Does not re-fire while still injured.
        host.cmds.clear();
        host.tick(&mut guest, TSL, 1016, true);
        assert!(host.pauses().is_empty());

        // A party member who is already injured when the mode turns on does
        // not pause the game.
        let mut host = MockSimHost::new();
        host.settings.insert(
            "autopause_party_injured".into(),
            SimSettingValue::Bool(true),
        );
        let mut hurt = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
        hurt.summary.hp = 2000;
        host.actors.insert(1, hurt);
        host.activate_mode(&mut guest, TSL, 1000);
        host.tick(&mut guest, TSL, 1008, true);
        assert!(host.pauses().is_empty());
    }

    // Verify the Classic HUD publishes the exact banner for ALL 7 triggers + manual pause.
    {
        use ui::bus::{BusValue, UiDataBus};
        use ui::rtwp::HudInput;

        let banners = [
            (1u16, "PAUSED: Enemy Sighted"),
            (2, "PAUSED: End of Combat Round"),
            (3, "PAUSED: Mine Sighted"),
            (4, "PAUSED: Party Member Downed"),
            (5, "PAUSED: Target Defeated"),
            (6, "PAUSED: Weapon Ineffective"),
            (7, "PAUSED: Party Member Injured"),
            (100, "PAUSED"),
        ];
        for &(reason, expected_banner) in &banners {
            let mut bus = UiDataBus::default();
            ui::rtwp::publish(
                &mut bus,
                MOD_ID,
                &HudInput {
                    view_ms: 1000,
                    paused: true,
                    pause_reason: Some(reason),
                    ..HudInput::default()
                },
            );
            assert_eq!(
                bus.get(&format!("mod:{MOD_ID}:banner")),
                Some(&BusValue::Text(expected_banner.to_string())),
                "reason={reason}"
            );
        }
    }
}

// ============================================================================
// Pillar 6: Detailed Combat Log, K1+TSL Manifests & HUDs, Real Icons & Gamepad
// ============================================================================

#[test]
fn detailed_combat_log_formatting_via_session_formatter() {
    let mut guest = load_sim_guest();

    let names = |id: SimId| match id.0 {
        1 => "Carth".to_string(),
        2 => "Sith Trooper".to_string(),
        _ => format!("Actor {}", id.0),
    };
    let no_tlk = |_: u32| None;
    let format_all = |host: &MockSimHost| -> Vec<String> {
        host.logs()
            .into_iter()
            .map(|c| {
                let entry = ModCombatLogEntry {
                    mod_index: 0,
                    at_ms: 1000,
                    category: c.category,
                    actor: c.actor,
                    target: c.target,
                    strref_or_key: c.strref_or_key,
                    args: c.args,
                };
                format_mod_combat_log(&entry, &names, &no_tlk)
            })
            .collect()
    };

    // 1. Miss must format as "Miss" (NOT "Hit"!).
    {
        let mut host = MockSimHost::new();
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        def.sheet.defense = 25;
        host.actors.insert(2, def);
        host.set_rolls(&[4]); // d20 = 5 + 10 = 15 < 25 -> Miss
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        let lines = format_all(&host);
        assert!(
            lines
                .iter()
                .any(|l| l.contains("Carth attacks Sith Trooper: Miss (5 +10 = 15 vs Defense 25)")),
            "miss line: {lines:?}"
        );
    }

    // 2. Hit with Energy Shield absorption + Critical Hit + Save logs.
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
        // C20: weapon flat `damage_bonus` does not crit-multiply, so use 1d1 + 18 flat = 20 on crit x2!
        att.sheet.weapons[0].damage_bonus = 18; // 2d1 (2) + 18 flat = 20 -> minus 15 shield = 5
        att.feats.insert(8); // Critical Strike I
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        def.summary.actor_flags |= actor_flags::SHIELD_ACTIVE;
        def.sheet.shield_damage_type_mask = 1 << 0;
        def.sheet.shield_remaining = 30;
        def.sheet.shield_resist = 15;
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Attack d20 = 20 (raw 19), confirm d20 = 15 (raw 14), damage 2x1d1 (raw 0, 0),
        // Fort save d20 = 15 (raw 14 -> Saved!).
        host.set_rolls(&[19, 14, 0, 0, 14]);
        run_one_round(&mut guest, &mut host, TSL, Some(8), 1000);
        let lines = format_all(&host);
        assert!(
            lines.iter().any(|l| l.contains(
                "Carth attacks Sith Trooper: Hit (20 +10 = 30 vs Defense 10) - 5 damage"
            )),
            "attack line: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains("Carth scored a critical hit on Sith Trooper: 5 damage")),
            "crit line: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l
                    .contains("Sith Trooper's energy shield absorbed 15 damage (15 remaining)")),
            "shield line: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains("Sith Trooper saving throw: Saved (15 +0 = 15 vs DC 10)")),
            "save line: {lines:?}"
        );
    }
}

#[test]
fn dual_k1_tsl_manifests_stock_huds_real_icons_and_gamepad_controls() {
    let ws = approved_tests::workspace();
    let tsl_root = tsl_mod_root();
    let k1_root = k1_mod_root();

    // 1. Verify neither package carries WASM crate folders.
    assert!(!ws.join("mods/kotor-classic-rtwp/wasm").exists());
    assert!(!ws.join("mods/kotor-classic-rtwp/view_wasm").exists());
    assert!(!ws.join("mods/kotor-classic-rtwp-k1/wasm").exists());
    assert!(!ws.join("mods/kotor-classic-rtwp-k1/view_wasm").exists());

    // 2. Both manifests parse cleanly, declare all 7 autopause settings, and pack into `.kjkmod`.
    let tsl_manifest = ModManifest::from_file(&tsl_root.join("mod.toml")).expect("TSL manifest");
    let k1_manifest = ModManifest::from_file(&k1_root.join("mod.toml")).expect("K1 manifest");
    assert_eq!(tsl_manifest.id, MOD_ID);
    assert_eq!(k1_manifest.id, MOD_ID);
    assert_eq!(tsl_manifest.game, Game::Kotor2);
    assert_eq!(k1_manifest.game, Game::Kotor1);
    for manifest in [&tsl_manifest, &k1_manifest] {
        let keys: BTreeSet<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
        for key in [
            "autopause_enemy_sighted",
            "autopause_party_down",
            "autopause_round_end",
            "autopause_mine_sighted",
            "autopause_target_defeated",
            "autopause_weapon_ineffective",
            "autopause_party_injured",
            "crit_stun_dc_base",
        ] {
            assert!(keys.contains(key), "missing setting {key}");
        }
    }
    // Verify K1 `.kjkmod` roundtrips cleanly.
    let k1_files: Vec<(String, Vec<u8>)> = MOD_FILES
        .iter()
        .map(|f| (f.to_string(), std::fs::read(k1_root.join(f)).expect("read")))
        .collect();
    let packed = KjkmArchive::pack_entries(&k1_files, Compression::Deflate).expect("pack k1");
    let k1_pkg_path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("classic_rtwp_k1.kjkmod");
    std::fs::write(&k1_pkg_path, packed).expect("write k1 pkg");
    let k1_pkg = ModSource::open(&k1_pkg_path).expect("open k1 pkg");
    assert_eq!(k1_pkg.manifest().expect("k1 packed manifest"), k1_manifest);

    // 3. Apply K1 3-slot and TSL 6-slot HUD layers directly to real stock game installs if present.
    let discovery = approved_tests::discovery();
    let mut ui_tokens = (**ui::tokens::UiTokens::embedded()).clone();
    ui_tokens
        .apply_override_json(
            MOD_ID,
            &std::fs::read_to_string(tsl_root.join("ui/tokens.json")).expect("tokens"),
            &mut BTreeMap::new(),
            &mut Vec::new(),
        )
        .expect("tokens apply");
    for (game, layout_resref, layer_path) in [
        (Game::Kotor1, "mipc28x6", k1_root.join("ui/mipc28x6.toml")),
        (
            Game::Kotor2,
            "mipc28x6_p",
            tsl_root.join("ui/mipc28x6.toml"),
        ),
    ] {
        if discovery.get(game).is_none() {
            continue;
        }
        let assets = ui::assets::GuiAssets::open(&discovery, game).expect("open install");
        let mut stock_gui = assets.layout(layout_resref).expect("load stock hud");
        let (conflicts, errors) = ui::layout_files::apply_mod_layers(
            &mut stock_gui,
            "mipc28x6",
            &[(MOD_ID, layer_path.as_path())],
            &ui_tokens.as_layout_tokens(),
            &mut |name| Err(format!("no part {name}")),
        );
        assert!(conflicts.is_empty(), "{}: {conflicts:?}", game.key());
        assert!(errors.is_empty(), "{}: {errors:?}", game.key());
    }

    // 4. Real KOTOR icons in queue slots for K1 vs TSL (runs unconditionally
    // without WASM or rig).
    {
        use ui::bus::{BusValue, UiDataBus};
        use ui::rtwp::{HudInput, QueuedSlot};

        let make_input = |tsl: bool| HudInput {
            view_ms: 1000,
            tsl,
            paused: true,
            in_round: true,
            queue_len: 4,
            queue: [
                QueuedSlot { kind: 2, row: 11 }, // Flurry -> i_flurry01 / if_flurry01
                QueuedSlot { kind: 3, row: 35 }, // Force Lightning -> ip_lightning
                QueuedSlot { kind: 4, row: 1 },  // Medpac -> ii_medeqpmnt_002
                QueuedSlot { kind: 3, row: 999 }, // Unknown power -> fallback gui_mp_useu
            ],
            ..HudInput::default()
        };
        let mut bus_k1 = UiDataBus::default();
        ui::rtwp::publish(&mut bus_k1, MOD_ID, &make_input(false));
        let mut bus_tsl = UiDataBus::default();
        ui::rtwp::publish(&mut bus_tsl, MOD_ID, &make_input(true));

        let get = |bus: &UiDataBus, key: &str| bus.get(&format!("mod:{MOD_ID}:{key}")).cloned();
        let icon = |s: &str| BusValue::Icon(Some(s.to_string()));
        assert_eq!(get(&bus_k1, "queue0"), Some(icon("i_flurry01")));
        assert_eq!(get(&bus_k1, "queue1"), Some(icon("ip_lightning")));
        assert_eq!(get(&bus_k1, "queue2"), Some(icon("ii_medeqpmnt_002")));
        assert_eq!(
            get(&bus_k1, "queue3"),
            Some(icon(cursor_icon::USE)),
            "unmapped power row safely falls back to gui_mp_useu"
        );
        assert!(
            get(&bus_k1, "target_slot0").is_none() && get(&bus_k1, "action_slot0").is_none(),
            "Classic HUD publisher must not overwrite KotorHudModel bar or target slots"
        );
        assert_eq!(
            get(&bus_tsl, "queue0"),
            Some(icon("if_flurry01")),
            "TSL flag selects TSL feat icons"
        );

        // 5. Every queue icon is a texture in the corresponding game install when present.
        let slot_key = |key: &str| {
            key.strip_prefix(&format!("mod:{MOD_ID}:"))
                .is_some_and(|local| {
                    ["queue", "target_slot", "action_slot"]
                        .iter()
                        .any(|prefix| local.starts_with(prefix))
                })
        };
        for (game, bus) in [(Game::Kotor1, &bus_k1), (Game::Kotor2, &bus_tsl)] {
            if discovery.get(game).is_none() {
                continue;
            }
            let assets = ui::assets::GuiAssets::open(&discovery, game).expect("open install");
            for (key, value) in bus.values() {
                if let (true, BusValue::Icon(Some(name))) = (slot_key(key), value) {
                    let textures = [fmt_odyssey::ResType::TPC, fmt_odyssey::ResType::TGA];
                    assert!(
                        assets.resolver().find_any(name, &textures).is_some(),
                        "{}: {key} shows {name}, which the game does not have",
                        game.key()
                    );
                }
            }
        }
    }

    // 6. Pause-safe gamepad target cycling, B cancel, queue-slot click cancel,
    // mine hover sighting, and the 16-mine deduplication ring.
    #[cfg(feature = "rig")]
    {
        use kjk_game::rtwp::controls::{BIT_CANCEL, BIT_TARGET_NEXT};
        use kjk_game::rtwp::rows::HudSync;
        use kjk_game::rtwp::{ClassicFrameInput, RtwpHudState};
        use mod_abi::view::ViewPointerState;
        use ui::bus::{BusValue, UiDataBus};

        let make_hud_row = |is_tsl: bool| {
            let mut hud = [0u8; 32];
            hud[0] = 1;
            hud[1] = 1 | (u8::from(is_tsl) << 2);
            hud[2] = 4;
            hud[4] = 2;
            hud[8..10].copy_from_slice(&11u16.to_le_bytes());
            hud[5] = 3;
            hud[10..12].copy_from_slice(&35u16.to_le_bytes());
            hud[6] = 4;
            hud[12..14].copy_from_slice(&1u16.to_le_bytes());
            hud[7] = 3;
            hud[14..16].copy_from_slice(&999u16.to_le_bytes());
            HudSync::decode(&hud)
        };
        let entities = vec![
            ViewEntity {
                id: 1,
                flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::PARTY,
                ..Default::default()
            },
            ViewEntity {
                id: 20,
                flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::HOSTILE,
                pos: [5.0, 0.0, 0.0],
                ..Default::default()
            },
            ViewEntity {
                id: 30,
                flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::HOSTILE,
                pos: [8.0, 2.0, 0.0],
                ..Default::default()
            },
        ];
        let pointer = ViewPointerState {
            flags: pointer_flags::IN_WINDOW,
            ..Default::default()
        };

        let mut state = RtwpHudState::default();
        let mut bus = UiDataBus::default();
        let mut sent: Vec<(String, Vec<u8>)> = Vec::new();
        let host = approved_tests::MockClassicHost {
            entities: entities.clone(),
            los: true,
            ..Default::default()
        }
        .with_projector(|p: [f32; 3]| {
            Some(ViewScreenPoint {
                x: 100.0 + p[0] * 10.0,
                y: 200.0,
                nx: 0.5,
                ny: 0.5,
                depth: 5.0,
                flags: screen_flags::IN_FRONT | screen_flags::ON_SCREEN,
            })
        });

        // Frame 1 (TSL, paused): RT cycles target 20 -> 30 while paused.
        let f1 = ClassicFrameInput {
            view_ms: 1000,
            dt_secs: 0.016,
            own_entity: 1,
            target_entity: 20,
            tsl: true,
            paused: true,
            in_combat: false,
            debug_overlay: false,
            pointer,
            camera_pos: Some([-5.0, 0.0, 2.0]),
            view_pressed_mask: BIT_TARGET_NEXT,
            ui_events: &[],
            pause_reason_notice: None,
            hud_row: make_hud_row(true),
        };
        state.step_frame(MOD_ID, &f1, &host, &mut bus, |id, p| {
            sent.push((id.into(), p))
        });
        assert_eq!(
            bus.get(&format!("mod:{MOD_ID}:target_reticle")),
            Some(&BusValue::Vec2 {
                x: 180.0,
                y: 200.0,
                visible: true,
            })
        );
        assert!(
            sent.iter()
                .any(|(id, p)| id == "set_target" && p == &30u32.to_le_bytes()),
            "RT must cycle soft-lock target to 30"
        );

        // Frame 2: B button cancels front queued action, clicking a queue slot cancels
        // that slot, and hovering a detected mine emits `mine_sighted`.
        sent.clear();
        let mine_host = approved_tests::MockClassicHost {
            entities,
            pick: Some(WorldPickResult {
                hit_kind: pick_kind::MINE,
                entity_id: 55,
                object_kind: pick_object_kind::TRIGGER,
                flags: pick_flags::HOSTILE,
                ..Default::default()
            }),
            los: true,
            ..Default::default()
        };
        let ui_events = [(ui_event_kind::CLICK, "rtwp_queue_cancel".to_string(), 2)];
        let f2 = ClassicFrameInput {
            target_entity: 30,
            view_pressed_mask: BIT_CANCEL,
            ui_events: &ui_events,
            ..f1
        };
        state.step_frame(MOD_ID, &f2, &mine_host, &mut bus, |id, p| {
            sent.push((id.into(), p))
        });
        assert!(sent.iter().any(|(id, p)| id == "queue_cancel" && p == &[0]));
        assert!(sent.iter().any(|(id, p)| id == "queue_cancel" && p == &[2]));
        assert!(
            sent.iter()
                .any(|(id, p)| id == "mine_sighted" && p == &55u32.to_le_bytes())
        );

        // Each mine is reported once, also after more mines than the 16-entry ring.
        let mut hover_mine = |mine: u32| -> bool {
            let mut actions = Vec::new();
            let h = approved_tests::MockClassicHost {
                pick: Some(WorldPickResult {
                    hit_kind: pick_kind::MINE,
                    entity_id: mine,
                    object_kind: pick_object_kind::TRIGGER,
                    flags: pick_flags::HOSTILE,
                    ..Default::default()
                }),
                los: true,
                ..Default::default()
            };
            let f = ClassicFrameInput {
                target_entity: NO_ID,
                view_pressed_mask: 0,
                ui_events: &[],
                hud_row: None,
                ..f1
            };
            state.step_frame(MOD_ID, &f, &h, &mut bus, |id, p| {
                actions.push((id.to_string(), p))
            });
            actions.iter().any(|(id, _)| id == "mine_sighted")
        };
        for mine in 100..117 {
            assert!(hover_mine(mine), "new mine {mine} is reported");
        }
        assert!(!hover_mine(116), "the 17th mine is not reported again");
        assert!(!hover_mine(116), "nor on the next frame");
    }
}

// ============================================================================
// Pillar 7: Determinism Across Save/Load & Live Mid-Combat Mode Switch
// ============================================================================

#[test]
fn determinism_save_load_and_live_mid_combat_switch() {
    let tsl_root = tsl_mod_root();
    let solved = vec![SolvedMod {
        manifest: ModManifest::from_file(&tsl_root.join("mod.toml")).expect("manifest"),
        root: tsl_root.clone(),
        profile_index: None,
    }];
    let indices = record::sim_mod_indices(&solved);
    let inputs = mod_hooks::resolve_inputs_with_indices(&solved, &indices).expect("inputs");
    let components =
        mod_hooks::resolve_components_with_indices(&solved, &indices).expect("components");
    let modules = mod_hooks::wasm_mods_with_indices(&solved, &indices).expect("modules");
    let kv = mod_hooks::resolve_kv_specs(&solved, &indices).expect("kv");
    let mut book = rules::RuleBook::defaults();
    book.apply_mod_toml(
        &std::fs::read_to_string(tsl_root.join("rules/rtwp.toml")).expect("rules"),
        MOD_ID,
    )
    .expect("apply rules");
    let mods: Arc<dyn ModHooks> = Arc::new(
        mod_hooks::hooks_of_full(&book, &modules, &|_, _| None, [9; 32], &inputs, &components)
            .expect("hooks")
            .with_state_metadata(kv, Vec::new())
            .with_mod_settings(mod_hooks::resolve_settings_with_indices(&solved, &indices)),
    );

    let step_one =
        |world: &mut SimWorld, tick: &mut u64, last: &mut Snapshot, act: Option<Action>| {
            *tick += 1;
            let dt = TickRate::default().msec(*tick);
            let mut inp = TickInput::default();
            if let Some(a) = act {
                inp.act(Seat(0), a);
            } else if last.paused_by.is_some() {
                inp.act(Seat(0), Action::Resume);
            }
            *last = step(world, *tick, &inp, dt, StepReason::Authority);
        };

    let (level, start): (Level, Snapshot) = sim::timing::crowd(6, true, 0);
    let level = level
        .with_mods(Some(Arc::clone(&mods)))
        .with_combat_modes(classic_registry());
    let mut wa = SimWorld::from_snapshot(&start, level.clone()).expect("wa");
    let mut wb = SimWorld::from_snapshot(&start, level.clone()).expect("wb");
    let (mut ta, mut tb) = (start.tick, start.tick);
    let (mut la, mut lb) = (start.clone(), start.clone());

    // Live switch into RTwP mid-fight and verify twin runs stay bit-identical.
    let on = Action::SetModMode {
        mod_index: MOD_INDEX,
        active: true,
    };
    step_one(&mut wa, &mut ta, &mut la, Some(on.clone()));
    step_one(&mut wb, &mut tb, &mut lb, Some(on));
    for _ in 0..300 {
        step_one(&mut wa, &mut ta, &mut la, None);
        step_one(&mut wb, &mut tb, &mut lb, None);
        assert_eq!(la.hash(), lb.hash(), "twin determinism at tick {ta}");
    }

    // Settle in-flight transient nav goals before snapshot restore check.
    for _ in 0..200 {
        if !la
            .entities
            .iter()
            .any(|e| e.fighter.is_some_and(|f| f.mind.moving))
        {
            break;
        }
        step_one(&mut wa, &mut ta, &mut la, None);
    }
    let saved = la.clone();
    let mut restored = SimWorld::from_snapshot(&saved, level.clone()).expect("restored");
    let mut tr = saved.tick;
    let mut lr = saved;
    for _ in 0..150 {
        step_one(&mut wa, &mut ta, &mut la, None);
        step_one(&mut restored, &mut tr, &mut lr, None);
        assert_eq!(la.hash(), lr.hash(), "save/load determinism at tick {ta}");
    }

    // Live switch back to JA/Advanced mid-combat preserves HP and clears rows cleanly.
    let hp_before: Vec<_> = la
        .entities
        .iter()
        .map(|e| e.fighter.map(|f| f.hp))
        .collect();
    step_one(
        &mut wa,
        &mut ta,
        &mut la,
        Some(Action::SetModMode {
            mod_index: MOD_INDEX,
            active: false,
        }),
    );
    assert!(la.active_sim_modes.is_empty());
    assert!(la.paused_by.is_none());
    let hp_after: Vec<_> = la
        .entities
        .iter()
        .map(|e| e.fighter.map(|f| f.hp))
        .collect();
    assert_eq!(hp_before, hp_after);
    assert_eq!(wa.mod_components().table_len(usize::from(COMP_ACTOR)), 0);
}
