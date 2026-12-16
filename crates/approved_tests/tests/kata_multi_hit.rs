use combat_action::sabers::sweep::{self, Swing, SwingActionExt};
use sim::SimId;
use sim::combat::saber::Move;

fn kata_swing(mv: Move, hold_ms: u32) -> Swing {
    Swing::begin(&Swing::default(), mv, false, hold_ms, 750, 1000)
}

#[test]
fn continuous_spin_delivers_multiple_hits() {
    let mut swing = kata_swing(Move::DUAL_SPIN_PROTECT, 4000);
    let victim = SimId(2);
    let mut hits = Vec::new();
    // Blade stays inside the target every 8 ms tick for ~880 ms (no exit at all).
    for step in 0..112u64 {
        let now = 1000 + step * 8;
        swing.touch(victim, 30.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], now);
        hits.extend(swing.due(now, false));
    }
    assert!(
        hits.len() >= 6,
        "continuous spinning contact must deliver periodic hits, got {}",
        hits.len()
    );
    let total: u32 = hits.iter().map(|d| u32::from(d.share)).sum();
    assert!(total <= u32::from(swing.budget()));
    assert!(hits.iter().all(|d| d.share > 0));
}

#[test]
fn one_tick_flicker_does_not_double_hit() {
    let mut swing = kata_swing(Move::A2_SPECIAL, 2750);
    let victim = SimId(2);
    let mut hits = Vec::new();
    // Touch at 1000, miss 1008, touch 1016, then exit cleanly.
    swing.touch(victim, 80.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1000);
    hits.extend(swing.due(1000, false));
    hits.extend(swing.due(1008, false));
    swing.touch(victim, 80.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1016);
    hits.extend(swing.due(1016, false));
    for step in 3..10u64 {
        let now = 1000 + step * 8;
        hits.extend(swing.due(now, false));
    }
    assert_eq!(
        hits.len(),
        1,
        "one-tick flicker within PASS_EXIT_MS must stay a single pass"
    );
}

#[test]
fn alternating_dual_blades_within_50ms_both_register() {
    let mut swing = kata_swing(Move::SPINATTACK_DUAL, 2000);
    let victim = SimId(2);
    let mut hits = Vec::new();
    // Blade 0 sweeps at 1000..1016, Blade 1 sweeps at 1060..1076 (only 44 ms later).
    for now in [1000u64, 1008, 1016] {
        swing.touch(victim, 60.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], now);
        hits.extend(swing.due(now, false));
    }
    for step in 3..30u64 {
        let now = 1000 + step * 8;
        if (1060..=1076).contains(&now) {
            swing.touch(victim, 60.0, [1.0, 0.0, 1.0], [0.0, -1.0, 0.0], now);
        }
        hits.extend(swing.due(now, false));
    }
    assert_eq!(
        hits.len(),
        2,
        "rapid alternating dual blades must both register hits instead of merging into one"
    );
}

#[test]
fn flailing_spreads_damage_across_many_hits_within_budget() {
    let mut swing = kata_swing(Move::A2_SPECIAL, 2750);
    let victim = SimId(2);
    let mut hits = Vec::new();
    // Simulate 10 vigorous flailing passes spaced 150 ms apart.
    for pass in 0..10u64 {
        let t0 = 1000 + pass * 150;
        for dt in [0u64, 8, 16] {
            swing.touch(victim, 80.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], t0 + dt);
            hits.extend(swing.due(t0 + dt, false));
        }
        for dt in [24u64, 32, 40, 48, 56] {
            hits.extend(swing.due(t0 + dt, false));
        }
    }
    hits.extend(swing.due(3000, true));
    assert!(
        hits.len() >= 9,
        "flailing passes must keep registering hits instead of hitting a zero-damage cliff, got {}",
        hits.len()
    );
    let total: u32 = hits.iter().map(|d| u32::from(d.share)).sum();
    assert!(total <= u32::from(swing.budget()));
    assert!(
        total >= u32::from(swing.budget()) * 9 / 10,
        "10 full passes should utilize at least 90% of the kata budget ({total} of {})",
        swing.budget()
    );
    assert_eq!(swing.budget() as u32, sweep::KATA_BUDGET);
}

#[test]
fn ending_flushes_final_pass_even_before_cooldown() {
    let mut swing = kata_swing(Move::BUTTERFLY_RIGHT, 2750);
    let victim = SimId(2);
    let mut hits = Vec::new();
    swing.touch(victim, 160.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1000);
    hits.extend(swing.due(1032, false));
    assert_eq!(hits.len(), 1);
    // Final swing lands 30 ms later and the move ends immediately.
    swing.touch(victim, 160.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1062);
    hits.extend(swing.due(1070, true));
    assert_eq!(hits.len(), 2);
}

#[test]
fn ja_turned_pass_resets_for_next_kata_swing() {
    let mut swing = kata_swing(Move::A1_SPECIAL, 2800);
    let victim = SimId(2);
    // Pass 1 turned at t=1000; blades stay clashing until t=1016.
    swing.turn(victim, [1.0, 0.0, 1.0], 1000);
    assert_eq!(swing.verdict_at(victim, 1008), Some(true));
    assert_eq!(swing.verdict_at(victim, 1016), Some(true));
    // Still within exit_ms at t=1032 -> still turned.
    assert!(swing.due(1032, false).is_empty());
    assert_eq!(swing.verdict(victim), Some(true));
    // Past exit_ms at t=1048 -> cleared for next pass!
    assert!(swing.due(1048, false).is_empty());
    assert_eq!(swing.verdict(victim), None);
    // Pass 2 hits cleanly.
    swing.touch(victim, 160.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1200);
    let hits = swing.due(1232, false);
    assert_eq!(hits.len(), 1);
}

#[test]
fn single_swing_still_delivers_once_on_exit() {
    let mut swing = Swing::begin(&Swing::default(), Move::A_L2R, false, 400, 750, 1000);
    let victim = SimId(2);
    swing.touch(victim, 160.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1000);
    assert!(swing.due(1000, false).is_empty());
    let hits = swing.due(1008, false);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].share, 1000);
    // Second touch in same single swing cannot exceed budget (1000).
    swing.touch(victim, 160.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1100);
    assert!(swing.due(1108, false).is_empty());
}

#[test]
fn staff_spin_spreads_damage_across_left_and_right_whirls() {
    let mut swing = Swing::begin(&Swing::default(), Move::SPINATTACK, false, 2249, 750, 1000);
    let victim = SimId(2);
    let mut shares = Vec::new();
    // 10 rapid whirls across left and right sides (every 128 ms) at typical
    // fast-spin sweep depth (~60% of nominal).
    for i in 0..10u64 {
        let t = 1100 + i * 128;
        swing.touch(victim, 100.0, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], t);
        for d in swing.due(t + 32, false) {
            shares.push(d.share);
        }
    }
    assert_eq!(shares.len(), 10, "expected all 10 spin whirls to register");
    // Even the 8th hit (well into the right-side spin) should still deal a
    // substantial share, not collapse to tiny crumbs.
    assert!(
        shares[7] >= 150,
        "8th spin hit should still deal real damage, got shares={shares:?}"
    );
    // And even a 50% graze (half of pass_share) must clear the 600‰ flinch
    // threshold once scaled by pace(2249 ms).
    let pace_permille = 4u64 * 2249 * 1000 / 3000;
    let graze_effective = (u64::from(swing.pass_share()) / 2) * pace_permille / 1000;
    assert!(
        graze_effective >= 600,
        "spin hits should flinch even on a graze, got effective={graze_effective}‰"
    );
    let total: u32 = shares.iter().map(|&s| u32::from(s)).sum();
    assert!(total <= swing.budget() as u32);
}
