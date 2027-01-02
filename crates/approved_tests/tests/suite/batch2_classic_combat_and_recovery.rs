use std::collections::BTreeMap;

use asset_odyssey::creature::row_animation;
use fmt_odyssey::twoda::TwoDa;
use mod_abi::sim_v7::SimCmdPlayCombatExchange;
use session::odyssey_anim::{
    OdysseyActorState, OdysseyAnimRuntime, OdysseyClipCatalog, select_paired_exchange_clips,
};
use sim::Fade;
use sim::SimId;
use sim::combat::effects::{self, Lasting, Modifies};
use sim::combat::rounds::{Table, UNARMED, feat_swing_candidates};
use sim::combat::saber::SaberState;
use sim::combat::sheet::{Sheet, feats};
use sim::ground_nav::{
    CombatExchange, CombatExchangeKind, WeaponGripStyle, classify_exchange_kind,
};
use sim::hooks::exchange_flags;

/// The feat clips of KOTOR 2's `animations.2da`, whose names end in the
/// letter of the feat's rank, and of KOTOR 1's, which has one for all ranks.
/// Each with its row.
fn feat_clips(tsl: bool) -> Table {
    let mut names: Vec<String> = Vec::new();
    for class in [2, 3, 4] {
        names.push(format!("f{class}a4"));
        for attack in 1..=3 {
            match tsl {
                true => names.extend(["a", "b", "c"].map(|r| format!("f{class}a{attack}{r}"))),
                false => names.push(format!("f{class}a{attack}")),
            }
        }
    }
    if tsl {
        for attack in 1..=3 {
            names.extend(["a", "b", "c"].map(|r| format!("f10a{attack}{r}")));
        }
    }
    let table = |columns: &[&str], cells: Vec<Vec<Vec<u8>>>| TwoDa {
        columns: columns.iter().map(|c| c.as_bytes().to_vec()).collect(),
        row_labels: (0..cells.len())
            .map(|row| row.to_string().into_bytes())
            .collect(),
        cells,
        column_separator: b'\t',
        row_separator: b'\t',
    };
    let named = names.into_iter().map(|name| vec![name.into_bytes()]);
    let animations = table(&["name"], named.collect());
    let combat = table(&["hit1"], Vec::new());
    session::rounds_from_tables(Some(&animations), Some(&combat))
}

/// The three feats a player queues, by the number in their clips' names.
const FEATS: [(u8, [u16; 3], CombatExchangeKind); 3] = [
    (
        1,
        feats::CRITICAL_STRIKE,
        CombatExchangeKind::CriticalStrike,
    ),
    (2, feats::FLURRY_RANKS, CombatExchangeKind::Flurry),
    (3, feats::POWER_ATTACK, CombatExchangeKind::PowerAttack),
];

#[test]
fn feat_attacks_swing_their_own_clip_in_both_games() {
    for tsl in [false, true] {
        let table = feat_clips(tsl);
        for (attack, ranks, kind) in FEATS {
            for (feat, letter) in ranks.into_iter().zip(["a", "b", "c"]) {
                for (class, grip) in [
                    (2, WeaponGripStyle::SingleSaber),
                    (3, WeaponGripStyle::DoubleSaber),
                    (4, WeaponGripStyle::DualSaber),
                ] {
                    let letter = if tsl { letter } else { "" };
                    let want = format!("f{class}a{attack}{letter}");
                    let row = table.feat_row(feat, class).expect("a feat clip");
                    assert_eq!(Some(row), table.row(&want), "feat {feat}, {want}");
                    let sent = SimCmdPlayCombatExchange {
                        swing_row: row,
                        answer_row: sim::combat::rounds::NONE,
                        ..Default::default()
                    };
                    let classified = classify_exchange_kind(&sent, grip, grip, Some(&table));
                    assert_eq!(classified, kind, "{want}");
                }
            }
            let bare = table.feat_row(ranks[0], UNARMED);
            assert_eq!(bare, table.row(&format!("f10a{attack}a")), "bare hands");
        }
        assert_eq!(
            table.feat_row(feats::FORCE_JUMP[0], 2),
            table.row("f2a4"),
            "Force Jump"
        );
    }
    let baton = |feat| feat_swing_candidates(feat, 1);
    assert_eq!(baton(feats::FLURRY_RANKS[0]), ["g1a2"]);
    assert_eq!(baton(feats::POWER_ATTACK[0]), ["g1a1"]);
    let unarmed = feat_swing_candidates(feats::FLURRY_RANKS[2], UNARMED);
    assert!(unarmed.contains(&"g8a1".to_string()));
}

#[test]
fn odyssey_anim_prefers_table_rows_damage_first_and_keeps_own_attack() {
    let mut attacker_cat = OdysseyClipCatalog::from_names(["f2a2", "f2a2c", "g2a1", "pause1"]);
    attacker_cat.insert_animation(row_animation(42, false), "f2a2c");
    // A script's constant with the number of the swing's row is no swing.
    attacker_cat.insert_animation(42, "pause1");
    let mut defender_cat = OdysseyClipCatalog::from_names(["g2g1", "g2d1", "pause1"]);
    defender_cat.insert_animation(row_animation(77, false), "g2d1");

    let ex = CombatExchange {
        exchange_id: 1,
        kind: CombatExchangeKind::Flurry,
        attacker: SimId(1),
        defender: Some(SimId(2)),
        swing_row: 42,
        answer_row: 77,
        attacker_grip: WeaponGripStyle::SingleSaber,
        defender_grip: WeaponGripStyle::SingleSaber,
        start_tick: 10,
        start_ms: 100,
        hit_ms: 250,
        duration_ms: 1000,
        flags: exchange_flags::ANSWER_HURT,
        bolt_style: 0,
        bolt_color: 0,
    };
    let picked = select_paired_exchange_clips(&ex, &attacker_cat, Some(&defender_cat));
    assert_eq!(picked.attacker_clip.unwrap().clip, "f2a2c");
    assert_eq!(picked.defender_clip.unwrap().clip, "g2d1");

    // Without answer_row, ANSWER_HURT still prefers damage (`g2d1`) over dodge (`g2g1`).
    let ex_no_row = CombatExchange {
        swing_row: sim::combat::rounds::NONE,
        answer_row: sim::combat::rounds::NONE,
        ..ex
    };
    let fallback = select_paired_exchange_clips(&ex_no_row, &attacker_cat, Some(&defender_cat));
    assert_eq!(fallback.defender_clip.unwrap().clip, "g2d1");

    // Active own MeleeStrike is not preempted by a newer incoming enemy exchange.
    let incoming = CombatExchange {
        exchange_id: 2,
        kind: CombatExchangeKind::MeleeStrike,
        attacker: SimId(2),
        defender: Some(SimId(1)),
        swing_row: sim::combat::rounds::NONE,
        answer_row: sim::combat::rounds::NONE,
        attacker_grip: WeaponGripStyle::SingleSaber,
        defender_grip: WeaponGripStyle::SingleSaber,
        start_tick: 12,
        start_ms: 150,
        hit_ms: 250,
        duration_ms: 1000,
        flags: exchange_flags::ANSWER_HURT,
        bolt_style: 0,
        bolt_color: 0,
    };
    let mut rt = OdysseyAnimRuntime::new(true, true);
    let state = OdysseyActorState {
        entity_id: SimId(1),
        grip: WeaponGripStyle::SingleSaber,
        alive: true,
        in_combat: true,
        ..OdysseyActorState::default()
    };
    let peers = BTreeMap::from([(SimId(2), defender_cat.clone())]);
    let chosen = rt
        .resolve_actor_clip(&state, &[ex, incoming], &attacker_cat, &peers, 200)
        .expect("chosen clip");
    assert_eq!(chosen.exchange_id, Some(1));
    assert_eq!(chosen.clip, "f2a2c");
}

#[test]
fn knockdown_saturates_and_effects_remove_clears_hold_and_knockdown() {
    let mut saber = SaberState::default();
    saber.knock_down(500, u64::MAX);
    assert_eq!(saber.hand_until, u64::MAX);

    let mut fighter = sim::combat::Fighter::of(&Sheet::dev_soldier());
    fighter.force.stunned_until = 5000;
    effects::add_with_rules(
        &mut fighter,
        Lasting {
            modifies: Modifies::Hold,
            amount: 0,
            of: 0,
            until: 5000,
            spell: 1,
            by: 2,
            id: 99,
            at: 100,
            third: 0,
            subtype: Default::default(),
        },
        100,
        &rules::DEFAULTS,
    );
    fighter.knock_down(100, 4000);
    effects::add_with_rules(
        &mut fighter,
        Lasting {
            modifies: Modifies::Knockdown,
            amount: 0,
            of: 0,
            until: 4100,
            spell: 2,
            by: 2,
            id: 100,
            at: 100,
            third: 0,
            subtype: Default::default(),
        },
        100,
        &rules::DEFAULTS,
    );
    effects::remove(&mut fighter, Some(99), 200);
    assert_eq!(fighter.force.stunned_until, 200);
    assert!(
        fighter.saber.floored(),
        "unrelated knockdown stays until removed"
    );
    effects::remove(&mut fighter, Some(100), 250);
    assert!(!fighter.saber.floored());
}

#[test]
fn fade_holds_black_ignores_unelapsed_fade_out_from_clear_screen() {
    let blank = Fade {
        start_ms: 0,
        wait_ms: 0,
        length_ms: 0,
        colour: [0.0; 3],
        out: false,
        from: 0.0,
        locked: false,
        conversation: false,
    };
    let delayed_out = Fade {
        start_ms: 100,
        wait_ms: 500,
        length_ms: 1000,
        out: true,
        from: 0.0,
        ..blank
    };
    assert!(!delayed_out.holds_black(300));
    assert!(delayed_out.holds_black(600));

    let full_wait_in = Fade {
        start_ms: 100,
        wait_ms: 500,
        length_ms: 1000,
        out: false,
        from: 1.0,
        ..blank
    };
    assert!(full_wait_in.holds_black(300));
    assert!(!full_wait_in.holds_black(600));
}
