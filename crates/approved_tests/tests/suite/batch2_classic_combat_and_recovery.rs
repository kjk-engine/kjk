use std::collections::BTreeMap;

use session::odyssey_anim::{
    OdysseyActorState, OdysseyAnimRuntime, OdysseyClipCatalog, select_paired_exchange_clips,
};
use sim::Fade;
use sim::SimId;
use sim::combat::effects::{self, Lasting, Modifies};
use sim::combat::rounds::{Table, UNARMED, feat_swing_candidates};
use sim::combat::saber::SaberState;
use sim::combat::sheet::{Sheet, feats};
use sim::ground_nav::{CombatExchange, CombatExchangeKind, WeaponGripStyle};
use sim::hooks::exchange_flags;

#[test]
fn feat_swing_candidates_distinguish_tiers_and_fall_back_for_k1() {
    assert_eq!(
        feat_swing_candidates(feats::FLURRY_RANKS[0], 2),
        vec!["f2a2"]
    );
    assert_eq!(
        feat_swing_candidates(feats::FLURRY_RANKS[1], 2),
        vec!["f2a2b", "f2a2"]
    );
    assert_eq!(
        feat_swing_candidates(feats::FLURRY_RANKS[2], 2),
        vec!["f2a2c", "f2a2b", "f2a2"]
    );
    assert_eq!(
        feat_swing_candidates(feats::POWER_ATTACK[2], 3),
        vec!["f3a3c", "f3a3b", "f3a3"]
    );
    assert_eq!(
        feat_swing_candidates(feats::CRITICAL_STRIKE[1], 4),
        vec!["f4a1b", "f4a1"]
    );
    let unarmed = feat_swing_candidates(feats::FLURRY_RANKS[2], UNARMED);
    assert_eq!(unarmed[0], "f10a2c");
    assert!(unarmed.contains(&"g8a1".to_string()));
    assert_eq!(
        feat_swing_candidates(feats::FLURRY_RANKS[0], 1),
        vec!["g1a2"]
    );
    assert_eq!(
        feat_swing_candidates(feats::POWER_ATTACK[0], 1),
        vec!["g1a1"]
    );

    // K1 table (only `f2a2`) falls back cleanly; TSL table picks `f2a2c`.
    let k1 = Table {
        rows: BTreeMap::from([("f2a2".into(), 10)]),
        answers: BTreeMap::new(),
    };
    let tsl = Table {
        rows: BTreeMap::from([
            ("f2a2".into(), 10),
            ("f2a2b".into(), 11),
            ("f2a2c".into(), 12),
        ]),
        answers: BTreeMap::new(),
    };
    let side = sim::combat::rounds::Side {
        sheet: &Sheet::dev_jedi(),
        creature: false,
    };
    assert_eq!(
        k1.swing((side, side), Some(feats::FLURRY_RANKS[2]), |_| 1),
        Some(10)
    );
    assert_eq!(
        tsl.swing((side, side), Some(feats::FLURRY_RANKS[2]), |_| 1),
        Some(12)
    );
}

#[test]
fn odyssey_anim_prefers_table_rows_damage_first_and_keeps_own_attack() {
    let mut attacker_cat = OdysseyClipCatalog::from_names(["f2a2", "f2a2c", "g2a1", "pause1"]);
    attacker_cat.insert_row(42, "f2a2c");
    let mut defender_cat = OdysseyClipCatalog::from_names(["g2g1", "g2d1", "pause1"]);
    defender_cat.insert_row(77, "g2d1");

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
