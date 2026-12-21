//! Pure unit probes for real-time blade pacing (`combat_action::mind::pace`).

use rules::ai::duelling::reach as out_of;
use sim_core::SimId;
use sim_world::math::Vec3;
use sim_world::saber::{Move, Style};

use super::pace::{
    Approach, Arms, BACKING_MS, Breaker, Charge, Dice, Ending, Fallback, Keys, Pace as Pacing,
    PaceActionExt as _, Reach, Reaction, Sight, Special, TIP, Tier, WALK_WITHIN, Way,
    ai_may_special, aimed_at, approach_gun, bolt_incoming, breaker, ending, fallback, found_tier,
    holds_for_bolts, is_boss_tag, may_charge, moving_away, power_allowed, reach, react, specials,
    tier, walks,
};

fn check(ok: bool, detail: impl Into<String>) -> Result<String, String> {
    if ok {
        Ok(detail.into())
    } else {
        Err(detail.into())
    }
}

/// The tiers, in order.
const TIERS: [Tier; 3] = [Tier::Ordinary, Tier::Skilled, Tier::Boss];

/// A creature keeps 40 Stamina back from a special move of its own choice.
fn ai_keeps_forty() -> Result<String, String> {
    let (enough, short) = (ai_may_special(65, 25), ai_may_special(64, 25));
    check(
        enough && !short,
        format!("with 65 Stamina and a cost of 25 {enough}; with 64 {short}"),
    )
}

/// Whether an AI fighter walks near a blade and not near a blaster.
fn walks_near_a_blade() -> Result<String, String> {
    let rows = [
        (100.0, false, true),
        (130.0, false, false),
        (100.0, true, false),
    ];
    let got = rows.map(|(gap, ranged, _)| walks(gap, ranged, 0, false));
    let want = rows.map(|(.., walk)| walk);
    check(
        got == want,
        format!("walks within {WALK_WITHIN} for {rows:?}: {got:?}, the rules ask {want:?}"),
    )
}

/// A target that has backed away for longer than the limit is run after,
/// until it is within reach.
fn runs_after_a_backing_target() -> Result<String, String> {
    let rows = [
        (BACKING_MS + 100, false, false),
        (BACKING_MS + 100, true, true),
        (BACKING_MS, false, true),
    ];
    let got = rows.map(|(ms, reach, _)| walks(100.0, false, ms, reach));
    let want = rows.map(|(.., walk)| walk);
    check(
        got == want,
        format!("walks after (ms, in reach) {rows:?}: {got:?}, the rules ask {want:?}"),
    )
}

/// A melee target `apart` units away (centre to centre) that does not
/// move, seen by a creature that holds its place.
fn duel_sight(apart: f32) -> Sight {
    Sight {
        foe: SimId(2),
        gap: apart - TIP,
        in_view: true,
        closing: None,
        arms: Arms::Saber { lit: true },
        swinging: false,
        grounded: true,
        moving: false,
        coming: 0.0,
        facing: 1.0,
        busy: false,
        ally: false,
        duel: true,
        ranged: false,
        receding: false,
        blocking: false,
        tired: false,
        reeling: false,
        facing_away: false,
        special: false,
        foe_bounced: false,
        own_points: 100,
        tier: Tier::Ordinary,
        own_lock: false,
        own_ducked: false,
        own_ready: true,
        own_free: true,
        own_kicking: false,
        style: None,
        kata_cost: Some(25),
        lunge_cost: 25,
        knows_push: false,
        push_reach: 0.0,
        aware: true,
        own_swinging: false,
        other_charging: false,
        deflects: false,
        shot_at: 0,
        bolt_incoming: false,
        health: 100.0,
        health_share: 0.5,
        saber_move: 0,
        bounced: false,
        broken: false,
        parried: false,
        pain_until: 0,
        veteran: false,
        restrained: false,
        older: 0,
        pool: 0,
        side_cost: 10,
        can_jump: true,
        grenade: None,
        own_running: false,
        own_rolling: false,
        own_drawn: true,
        foe_away: 0.0,
        foe_around: 0.0,
        foe_disabled: false,
        foe_hit_at: 0,
    }
}

/// The way and the keys of `count` thinks, 100 ms apart, of a fresh pace
/// that sees `sight(look)` on each.
fn looks(sight: impl Fn(u64) -> Sight, count: u64) -> Vec<(Way, Keys)> {
    (looked(sight, count).into_iter())
        .map(|(way, _, keys)| (way, keys))
        .collect()
}

/// The same with the reaction of each think.
fn looked(sight: impl Fn(u64) -> Sight, count: u64) -> Vec<(Way, Reaction, Keys)> {
    let mut pace = Pacing::default();
    let id = SimId(1);
    let mut kicked = false;
    (0..count)
        .map(|look| {
            let now = 1000 + look * 100;
            let mut seen = sight(look);
            seen.own_kicking |= kicked;
            let sight = &seen;
            let mut dice = Dice::new(now, id);
            let clear = |_: i8, _: i8| true;
            let (way, reaction) = pace.decide(sight, now, &mut dice, &clear);
            let keys = Keys {
                forward: match way {
                    Way::Advance => 127,
                    Way::Retreat => -127,
                    Way::Hold => 0,
                },
                ..Keys::default()
            };
            let keys = pace.finish(keys, sight, reaction, now, &mut dice, &clear, 0.0, 1.0);
            kicked = keys.kick;
            (way, reaction, keys)
        })
        .collect()
}

/// A creature keeps a sidestep for half a second or longer: over 20 looks
/// its side key changes at most twice.
fn sidestep_is_kept() -> Result<String, String> {
    let looked = looks(|_| duel_sight(80.0), 20);
    let sides: Vec<i8> = looked.iter().map(|(_, keys)| keys.right.signum()).collect();
    let runs: Vec<usize> = sides
        .chunk_by(|a, b| a == b)
        .filter(|run| run[0] != 0)
        .map(<[i8]>::len)
        .collect();
    let kept = runs
        .split_last()
        .is_some_and(|(_, earlier)| earlier.iter().all(|&len| len >= 5));
    check(
        !runs.is_empty() && kept,
        format!("runs of a side key in 20 looks: {runs:?}, sides {sides:?}"),
    )
}

/// Whether a creature that sees a target 36 units beyond its reach, moving
/// with `velocity(look)` away from it along x, still walks on look 20 (2.1 s
/// in), and whether it walked on look 5.
fn walks_after_backing(velocity: impl Fn(u64) -> Vec3) -> (bool, bool) {
    let looked = looks(
        |look| {
            let mut sight = duel_sight(0.0);
            sight.gap = 36.0;
            sight.receding = moving_away(velocity(look), [1.0, 0.0, 0.0]);
            sight
        },
        21,
    );
    (looked[5].1.walk, looked[20].1.walk)
}

/// A target that backs away for longer than 1.5 seconds is run after, at any
/// speed and with a short pause; one that only crosses in front is not.
fn backing_is_run_after() -> Result<String, String> {
    type Case = (&'static str, fn(u64) -> Vec3, bool);
    let cases: [Case; 4] = [
        ("straight backer", |_| [60.0, 0.0, 0.0], false),
        ("strafer", |_| [0.0, 60.0, 0.0], true),
        (
            "back, pause 100 ms, back",
            |look| {
                if look == 8 {
                    [0.0; 3]
                } else {
                    [60.0, 0.0, 0.0]
                }
            },
            false,
        ),
        ("slow backer", |_| [6.0, 0.0, 0.0], false),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|&(name, velocity, walks_at_end)| {
            let got = walks_after_backing(velocity);
            (got != (true, walks_at_end)).then(|| format!("{name}: walks at 5 and 20 {got:?}"))
        })
        .collect();
    check(
        wrong.is_empty(),
        format!("{} cases; wrong: {wrong:?}", cases.len()),
    )
}

/// A choice to advance, retreat or stand is kept for half a second: a
/// target that jumps from far away to inside the creature's reach changes
/// the way only on the sixth look.
fn choice_is_kept() -> Result<String, String> {
    let looked = looks(|look| duel_sight(if look < 5 { 400.0 } else { 0.0 }), 7);
    let ways: Vec<Way> = looked.iter().map(|(way, _)| *way).collect();
    check(
        ways[..5].iter().all(|way| *way == ways[0]) && ways[5] != ways[0],
        format!("the ways of 7 looks: {ways:?}"),
    )
}

/// A creature within a blade's reach of a melee target walks while it
/// swings.
fn swings_at_a_walk() -> Result<String, String> {
    let looked = looks(|_| duel_sight(80.0), 20);
    let swings: Vec<&Keys> = (looked.iter().map(|(_, keys)| keys))
        .filter(|keys| keys.attack)
        .collect();
    check(
        !swings.is_empty() && swings.iter().all(|keys| keys.walk),
        format!(
            "{} of {} swinging looks walk",
            swings.iter().filter(|keys| keys.walk).count(),
            swings.len()
        ),
    )
}

/// A duelling sight of a target 80 units away (within reach), changed by `edit`.
fn seen(edit: impl Fn(&mut Sight)) -> Sight {
    let mut sight = duel_sight(80.0);
    edit(&mut sight);
    sight
}

/// What `react` makes of `sight` for a creature of `tier` with `points`
/// Stamina, resting or not, whose target has blocked for `block_ms` and which
/// won a lock `lock_ms` ago.
fn reaction(
    sight: &Sight,
    tier: Tier,
    points: i32,
    (rested, backing_off): (bool, bool),
    (block_ms, lock_ms): (u64, Option<u64>),
) -> Reaction {
    let tired = points <= 20;
    react(
        sight,
        tired,
        points,
        tier,
        rested,
        backing_off,
        block_ms,
        lock_ms,
    )
}

/// A creature with plenty of Stamina and nothing special to read.
fn calm(sight: &Sight, tier: Tier) -> Reaction {
    reaction(sight, tier, 100, (false, false), (0, None))
}

/// A tired target is pressed.
fn presses_a_tired_target() -> Result<String, String> {
    let tired = calm(&seen(|s| s.tired = true), Tier::Skilled);
    let fresh = calm(&seen(|_| {}), Tier::Skilled);
    check(
        tired == Reaction::Press && fresh == Reaction::None,
        format!("tired target {tired:?}, fresh target {fresh:?}"),
    )
}

/// A target that is staggered, knocked aside or has its guard broken is
/// swung at at once, by every tier.
fn swings_at_a_reeling_target() -> Result<String, String> {
    let got = [Tier::Ordinary, Tier::Skilled, Tier::Boss]
        .map(|tier| calm(&seen(|s| s.reeling = true), tier));
    check(
        got == [Reaction::SwingNow; 3],
        format!("a reeling target, by tier: {got:?}"),
    )
}

/// A swing that bounced off the block is answered at once by a Skilled
/// fighter or a boss, and not by an Ordinary one.
fn skilled_swings_out_of_a_parry() -> Result<String, String> {
    let got = [Tier::Ordinary, Tier::Skilled, Tier::Boss]
        .map(|tier| calm(&seen(|s| s.foe_bounced = true), tier) == Reaction::SwingNow);
    check(
        got == [false, true, true],
        format!("swings at once after a bounce, Ordinary, Skilled, Boss: {got:?}"),
    )
}

/// A won lock is pressed for 2 seconds, and in that time there is no
/// sidestep: a creature that was sidestepping holds its side key at zero for
/// the whole window.
fn presses_a_won_lock() -> Result<String, String> {
    let at = |ms| {
        reaction(
            &seen(|_| {}),
            Tier::Skilled,
            100,
            (false, false),
            (0, Some(ms)),
        )
    };
    let edge = (at(1999), at(2000));
    let looked = looked(
        |look| {
            seen(|s| {
                s.own_lock = look == 10;
                s.reeling = look == 11;
            })
        },
        31,
    );
    let sides: Vec<i8> = looked[12..].iter().map(|(.., keys)| keys.right).collect();
    let pressed = looked[12..]
        .iter()
        .all(|(_, reaction, _)| *reaction == Reaction::SwingNow);
    check(
        edge == (Reaction::SwingNow, Reaction::None)
            && pressed
            && sides.iter().all(|&side| side == 0),
        format!("at 1999 and 2000 ms {edge:?}; pressed {pressed}; side keys {sides:?}"),
    )
}

/// A target that swings during the won-lock window is guarded against: the
/// creature does not drop its guard for the whole window.
fn guards_during_a_won_lock() -> Result<String, String> {
    let looked = looked(
        |look| {
            seen(|s| {
                s.own_lock = look == 0;
                s.reeling = look == 1;
                s.swinging = look >= 2;
                s.gap = -20.0;
            })
        },
        6,
    );
    let swings: Vec<bool> = looked[2..].iter().map(|(.., keys)| keys.attack).collect();
    check(
        swings.iter().any(|attack| !attack),
        format!("attack key while the target swings in the window: {swings:?}"),
    )
}

/// The looks of a creature that has sidestepped for 1 second (a melee target
/// 80 units off), then sees `late(look)` for `count` looks: the way, reaction
/// and keys of the looks after the first 10.
fn after_sidestep(
    late: impl Fn(Tier) -> Sight,
    tier: Tier,
    count: u64,
) -> Vec<(Way, Reaction, Keys)> {
    let early = |look| {
        let mut sight = if look < 10 {
            duel_sight(80.0)
        } else {
            late(tier)
        };
        sight.tier = tier;
        sight
    };
    looked(early, 10 + count).split_off(10)
}

/// An Ordinary or Skilled fighter steps away from a kata 120 units off at a
/// run, and not from one 130 units off. An Ordinary fighter holds no side key
/// while it does, even after a sidestep. A boss does not step away. A Skilled
/// fighter that may escape rolls to a side instead (`ai.choices.escapes`).
fn steps_away_from_a_kata() -> Result<String, String> {
    let kata = |apart: f32| Sight {
        special: true,
        ..duel_sight(apart)
    };
    let got = [Tier::Ordinary, Tier::Skilled, Tier::Boss]
        .map(|tier| (calm(&kata(120.0), tier), calm(&kata(130.0), tier)));
    let want = [
        (Reaction::StepAway, Reaction::None),
        (Reaction::StepAway, Reaction::None),
        (Reaction::Guard, Reaction::None),
    ];
    let run = after_sidestep(|_| kata(120.0), Tier::Ordinary, 5);
    let backs = run.iter().all(|(way, _, keys)| {
        *way == Way::Retreat && keys.forward < 0 && !keys.walk && keys.right == 0
    });
    let escape = after_sidestep(|_| kata(120.0), Tier::Skilled, 1);
    let rolls = escape
        .iter()
        .all(|(_, _, keys)| keys.right != 0 && keys.forward == 0 && !keys.attack);
    check(
        got == want && backs && rolls,
        format!(
            "120 and 130 units by tier {got:?}; backs away at a run, no side key {backs}: {run:?}; a Skilled fighter rolls aside {rolls}: {escape:?}"
        ),
    )
}

/// A boss near a kata that may not escape (its scripts set it to attack
/// only) stands still with its guard up, and its other reads still work: a
/// kata that leaves its target reeling is swung at.
fn boss_guards_against_a_kata() -> Result<String, String> {
    let kata = |reeling| Sight {
        special: true,
        restrained: true,
        reeling,
        ..duel_sight(120.0)
    };
    let held = after_sidestep(|_| kata(false), Tier::Boss, 5);
    let stands = held.iter().all(|(way, reaction, keys)| {
        *way == Way::Hold
            && *reaction == Reaction::Guard
            && keys.forward == 0
            && keys.right == 0
            && !keys.attack
    });
    let swings = calm(&kata(true), Tier::Boss);
    check(
        stands && swings == Reaction::SwingNow,
        format!("a boss near a kata: {held:?}; reeling too: {swings:?}"),
    )
}

/// The moves a stagger, a knocked-aside blow and an empty block play count as
/// reeling, and a ready stance or a bounce does not.
fn reeling_moves() -> Result<String, String> {
    use Move::*;
    let reeling = [
        H1_T_, H1_TR, H1_TL, H1_BL, H1_B_, H1_BR, K1_T_, K1_BL, V1_BR, V1_T_,
    ];
    let steady = [READY, B1_BL, B1_T_, PARRY_UP];
    let wrong: Vec<Move> = (reeling.iter().filter(|m| !m.reeling()))
        .chain(steady.iter().filter(|m| m.reeling()))
        .copied()
        .collect();
    check(wrong.is_empty(), format!("moves read wrongly: {wrong:?}"))
}

/// A target with its back turned is swung at at once.
fn swings_at_a_turned_back() -> Result<String, String> {
    let got = calm(&seen(|s| s.facing_away = true), Tier::Ordinary);
    check(got == Reaction::SwingNow, format!("a turned back: {got:?}"))
}

/// A block held for 2 seconds is broken, and one held for less is not: seen
/// by a pace, the first think after the 2 seconds breaks it.
fn breaks_a_long_block() -> Result<String, String> {
    let at = |ms| {
        reaction(
            &seen(|s| s.blocking = true),
            Tier::Skilled,
            100,
            (false, false),
            (ms, None),
        )
    };
    let edge = (at(1999), at(2000));
    let looked = looked(|_| seen(|s| s.blocking = true), 22);
    let first = looked
        .iter()
        .position(|(_, reaction, _)| *reaction == Reaction::BreakBlock);
    check(
        edge == (Reaction::None, Reaction::BreakBlock) && first == Some(20),
        format!("at 1999 and 2000 ms {edge:?}; a pace breaks it on look {first:?} (of 22)"),
    )
}

/// The reactions of a creature of `tier` that sees `points(look)` Stamina in
/// itself on each of `count` looks.
fn tiring(tier: Tier, points: impl Fn(u64) -> i32, count: u64) -> Vec<Reaction> {
    let looks = looked(
        |look| {
            seen(|s| {
                s.tier = tier;
                s.own_points = points(look);
            })
        },
        count,
    );
    looks.into_iter().map(|(_, reaction, _)| reaction).collect()
}

/// A tired fighter backs off, and keeps backing off until it has 40 Stamina.
fn backs_off_when_tired() -> Result<String, String> {
    let stamina = [15, 25, 39, 40, 41];
    let got = tiring(Tier::Skilled, |look| stamina[look as usize], 5);
    let want = [
        Reaction::BackOff,
        Reaction::BackOff,
        Reaction::BackOff,
        Reaction::None,
        Reaction::None,
    ];
    check(got == want, format!("with {stamina:?} Stamina: {got:?}"))
}

/// A boss backs off once in a fight; a Skilled fighter every time.
fn boss_rests_once() -> Result<String, String> {
    let stamina = [15, 40, 15];
    let reactions = |tier| tiring(tier, |look| stamina[look as usize], 3);
    let (boss, skilled) = (reactions(Tier::Boss), reactions(Tier::Skilled));
    check(
        boss == [Reaction::BackOff, Reaction::None, Reaction::None]
            && skilled == [Reaction::BackOff, Reaction::None, Reaction::BackOff],
        format!("boss {boss:?}, skilled {skilled:?}"),
    )
}

/// A tired fighter against a target with a gun does not back off, and does not
/// start to.
fn tired_against_a_gun_does_not_back_off() -> Result<String, String> {
    let sight = seen(|s| {
        s.ranged = true;
        s.own_points = 10;
        s.tier = Tier::Skilled;
    });
    let mut pace = Pacing::default();
    let mut dice = Dice::new(1000, SimId(1));
    let (way, reaction) = pace.decide(&sight, 1000, &mut dice, &|_, _| true);
    check(
        reaction != Reaction::BackOff && !pace.backing_off,
        format!(
            "tired against a gun: {way:?} {reaction:?}, backing off {}",
            pace.backing_off
        ),
    )
}

/// A creature's tier comes from its sheet, a boss from its tag, and a forced
/// tier overrides both.
fn tier_is_found() -> Result<String, String> {
    let rows = [
        (tier(false, 0, false, None), Tier::Ordinary),
        (tier(true, 0, false, None), Tier::Skilled),
        (tier(false, 1, false, None), Tier::Skilled),
        (tier(true, 3, true, None), Tier::Boss),
        (tier(true, 3, true, Some(Tier::Ordinary)), Tier::Ordinary),
    ];
    check(
        rows.iter().all(|(got, want)| got == want),
        format!("tiers: {rows:?}"),
    )
}

/// The keys of `count` thinks of a creature 45 units from a target that holds
/// block throughout, as `tweak(look, sight)` sets what the creature sees.
fn kick_looks_by(count: u64, tweak: impl Fn(u64, &mut Sight)) -> Vec<Keys> {
    let sight = |look| {
        let mut sight = duel_sight(45.0);
        sight.blocking = true;
        tweak(look, &mut sight);
        sight
    };
    looked(sight, count)
        .into_iter()
        .map(|(_, _, keys)| keys)
        .collect()
}

/// The same, but for the looks `released` holds, as `free(look)` says whether
/// the creature may start a kick.
fn kick_looks(count: u64, released: u64, free: impl Fn(u64) -> bool) -> Vec<Keys> {
    kick_looks_by(count, |look, sight| {
        sight.blocking = look != released;
        sight.own_free = free(look);
    })
}

/// A creature that cannot start a kick (floored, locked or off the ground)
/// when it sets out to break a block does not stand still: it swings within
/// 1 second, and it presses no kick while it cannot.
fn refused_kick_does_not_stall() -> Result<String, String> {
    let (from, until) = (20, 40);
    let keys = kick_looks(50, u64::MAX, |look| !(from..until).contains(&look));
    let kicked = keys[from as usize..until as usize].iter().any(|k| k.kick);
    let swung = keys[from as usize..until as usize]
        .iter()
        .position(|k| k.attack);
    check(
        !kicked && swung.is_some_and(|look| look <= 11),
        format!(
            "kicked while unable: {kicked}; first swing {swung:?} looks after the 2 seconds (asked for 11 or fewer)"
        ),
    )
}

/// A creature kicks twice at a block that is held, never on two thinks in a
/// row, and then swings; when the block is let go and held again it kicks
/// twice more.
fn kicks_are_bounded() -> Result<String, String> {
    let keys = kick_looks(100, 60, |_| true);
    let presses: Vec<usize> = (0..keys.len()).filter(|&i| keys[i].kick).collect();
    let apart = presses.windows(2).all(|w| w[1] > w[0] + 1);
    let swings = keys[30..60].iter().any(|k| k.attack);
    check(
        presses.len() == 4 && presses[..2].iter().all(|&i| i < 30) && apart && swings,
        format!(
            "kicks on looks {presses:?} (two before look 30, two after look 60, none on neighbours); swung before the release: {swings}"
        ),
    )
}

/// A creature whose swing is still under way when its target's block turns
/// long waits for the swing to end, and then kicks before it swings again.
fn swing_is_waited_out_before_a_kick() -> Result<String, String> {
    let busy_until: usize = 35;
    let keys = kick_looks_by(60, |look, sight| sight.busy = look < busy_until as u64);
    let first = |pick: fn(&Keys) -> bool| keys.iter().position(pick);
    let kick = first(|k| k.kick);
    let swing = keys[20..]
        .iter()
        .position(|k| k.attack)
        .map(|look| look + 20);
    check(
        kick.is_some_and(|look| look >= busy_until) && swing.is_none_or(|look| Some(look) > kick),
        format!(
            "busy until look {busy_until}: first kick on look {kick:?}, first swing on look {swing:?}"
        ),
    )
}

/// A kick key press that starts no kick (the creature is never seen
/// kicking) is not counted: it presses more than twice before it swings.
fn swallowed_kick_is_not_counted() -> Result<String, String> {
    let mut pace = Pacing::default();
    let id = SimId(1);
    let presses = (0..60u64)
        .filter(|look| {
            let now = 1000 + look * 100;
            let mut sight = duel_sight(45.0);
            sight.blocking = true;
            let sight = &sight;
            let mut dice = Dice::new(now, id);
            let clear = |_: i8, _: i8| true;
            let (_, reaction) = pace.decide(sight, now, &mut dice, &clear);
            let keys = pace.finish(
                Keys::default(),
                sight,
                reaction,
                now,
                &mut dice,
                &clear,
                0.0,
                1.0,
            );
            keys.kick
        })
        .count();
    check(
        presses > 2,
        format!("kick presses that started no kick: {presses} (more than 2 asked for)"),
    )
}

/// The charge's distances: from 4 to 8 meters against a melee target, from 4
/// to 12 meters against a blaster.
fn charge_distances() -> Result<String, String> {
    let rows = [
        (150.0, false, false),
        (157.0, false, true),
        (315.0, false, true),
        (320.0, false, false),
        (470.0, true, true),
        (475.0, true, false),
    ];
    let got = rows.map(|(gap, ranged, _)| may_charge(true, gap, ranged, 0, 0, false));
    let want = rows.map(|(.., may)| may);
    check(
        got == want,
        format!("may_charge for (gap, ranged) {rows:?}: {got:?}, the rules ask {want:?}"),
    )
}

/// A creature that is not Skilled, that waits for its next charge or whose
/// target is charged at by another does not charge.
fn charge_waits() -> Result<String, String> {
    let rows = [
        ("ready", true, 5_000, 5_000, false, true),
        ("waiting", true, 4_999, 5_000, false, false),
        ("another charges", true, 5_000, 5_000, true, false),
        ("not skilled", false, 5_000, 5_000, false, false),
    ];
    let got = rows.map(|(_, skilled, now, again, other, _)| {
        may_charge(skilled, 200.0, false, now, again, other)
    });
    let want = rows.map(|(.., may)| may);
    check(
        got == want,
        format!("may_charge for {rows:?}: {got:?}, the rules ask {want:?}"),
    )
}

/// The fast style with the Stamina ends a charge with the lunge, everyone
/// else with a swing at a run.
fn charge_endings() -> Result<String, String> {
    let rows = [
        (Some(Style::Fast), true, Ending::Lunge),
        (Some(Style::Fast), false, Ending::RunningSwing),
        (Some(Style::Medium), true, Ending::RunningSwing),
        (None, true, Ending::RunningSwing),
    ];
    let got = rows.map(|(style, enough, _)| ending(style, enough));
    let want = rows.map(|(.., end)| end);
    check(
        got == want,
        format!("ending for (style, enough Stamina) {rows:?}: {got:?}, the rules ask {want:?}"),
    )
}

/// The pace of a Skilled creature that sees `sight(look)` on `count` thinks,
/// 100 ms apart from 1000 ms on: its pace and its keys after each.
fn charging_looks(
    sight: impl Fn(u64) -> Sight,
    count: u64,
    way_clear: bool,
) -> Vec<(Pacing, Keys)> {
    let mut pace = Pacing::default();
    (0..count)
        .map(|look| {
            let now = 1000 + look * 100;
            let mut sight = sight(look);
            sight.tier = Tier::Skilled;
            let mut dice = Dice::new(now, SimId(1));
            let clear = |_: i8, _: i8| way_clear;
            let (way, reaction) = pace.decide(&sight, now, &mut dice, &clear);
            let forward = if way == Way::Advance { 127 } else { 0 };
            let keys = Keys {
                forward,
                ..Keys::default()
            };
            let keys = pace.finish(keys, &sight, reaction, now, &mut dice, &clear, 0.0, 1.0);
            (pace, keys)
        })
        .collect()
}

/// A charge that does not reach its target (here `way_clear` says no, as it
/// does at a wall or a ledge: it stands still against it) ends 3 seconds
/// after its run began,
/// and its creature then waits 8 to 15 seconds before the next.
fn blocked_charge_gives_up() -> Result<String, String> {
    let looked = charging_looks(|_| duel_sight(250.0), 150, false);
    let run = looked
        .iter()
        .position(|(pace, _)| pace.charge == Charge::Run);
    let over = looked.iter().position(|(pace, _)| pace.again_at > 0);
    let again = over
        .and_then(|at| looked.get(at))
        .map(|(pace, _)| pace.again_at)
        .unwrap_or(0);
    let restarted = looked
        .iter()
        .enumerate()
        .skip(over.unwrap_or(0))
        .any(|(look, (pace, _))| 1000 + 100 * (look as u64) < again && pace.charge != Charge::None);
    let [least, most] = rules::ai::duelling::charge::AGAIN_MS;
    check(
        matches!((run, over), (Some(run), Some(over)) if over - run == 30)
            && (1000 + 100 * over.unwrap_or(0) as u64 + least
                ..=1000 + 100 * over.unwrap_or(0) as u64 + most)
                .contains(&again)
            && !restarted,
        format!(
            "the run began on look {run:?}, the charge ended on look {over:?}; it may charge again at {again} ms; restarted too early {restarted}"
        ),
    )
}

/// What `approach_gun` makes of a fighter (`deflects`, `tired`) that may or may
/// not charge (`may`), `gap` units from a target with a blaster.
fn approach_is(
    (deflects, tired, gap, may): (bool, bool, f32, bool),
    want: Approach,
) -> Result<String, String> {
    let got = approach_gun(deflects, tired, gap, may);
    check(
        got == want,
        format!(
            "deflects {deflects}, tired {tired}, {gap} units, may charge {may}: {got:?}, the rules ask {want:?}"
        ),
    )
}

/// A creature stands while a bolt is on its way and for 400 ms after the last
/// shot, and walks on at 400 ms.
fn holds_while_bolts_come() -> Result<String, String> {
    let rows = [(true, 5_000, true), (false, 399, true), (false, 400, false)];
    let got = rows.map(|(incoming, since, _)| holds_for_bolts(incoming, since));
    let want = rows.map(|(.., hold)| hold);
    check(
        got == want,
        format!(
            "holds_for_bolts for (bolt in flight, ms since the shot) {rows:?}: {got:?}, the rules ask {want:?}"
        ),
    )
}

/// A bolt is headed at a body when it flies toward it along a line that passes
/// within the lane, seen from above.
fn bolt_is_headed_at() -> Result<String, String> {
    let rows = [
        (
            "straight at it",
            [0.0, 0.0, 40.0],
            [0.0, 1000.0, 0.0],
            500,
            [0.0, 800.0, 0.0],
            true,
        ),
        (
            "passed it",
            [0.0, 0.0, 40.0],
            [0.0, 1000.0, 0.0],
            1_000,
            [0.0, 800.0, 0.0],
            false,
        ),
        (
            "wide of it",
            [0.0, 0.0, 40.0],
            [0.0, 1000.0, 0.0],
            100,
            [100.0, 800.0, 0.0],
            false,
        ),
        (
            "fired away",
            [0.0, 0.0, 40.0],
            [0.0, -1000.0, 0.0],
            100,
            [0.0, 800.0, 0.0],
            false,
        ),
    ];
    let got = rows.map(|(_, base, velocity, ms, at, _)| bolt_incoming(base, velocity, 0, ms, at));
    let want = rows.map(|(.., headed)| headed);
    check(
        got == want,
        format!("bolt_incoming {rows:?}: {got:?}, the rules ask {want:?}"),
    )
}

/// A creature that deflects and walks at a shooter stands from each shot
/// until 400 ms after it and while its bolt is on the way, walks forward in the
/// pauses, and begins its charge from 8 meters: a shooter fires every 2
/// seconds from 900 units away, and each bolt is on its way for 300 ms.
fn advances_between_shots() -> Result<String, String> {
    let mut pace = Pacing::default();
    let mut gap = 900.0;
    let mut moved_in_a_hold = false;
    let mut walked = 0;
    let mut charged_from = None;
    for look in 0..200u64 {
        let now = 1000 + look * 100;
        let since_shot = (now + 500) % 2000;
        let in_flight = since_shot < 300;
        let held = holds_for_bolts(in_flight, since_shot);
        let mut sight = duel_sight(gap);
        sight.ranged = true;
        sight.deflects = true;
        sight.tier = Tier::Skilled;
        sight.bolt_incoming = in_flight;
        sight.shot_at = now - since_shot;
        let mut dice = Dice::new(now, SimId(1));
        let clear = |_: i8, _: i8| true;
        let (way, reaction) = pace.decide(&sight, now, &mut dice, &clear);
        if pace.charge != Charge::None {
            charged_from = Some(gap);
            break;
        }
        let forward = if way == Way::Advance { 127 } else { 0 };
        let keys = Keys {
            forward,
            ..Keys::default()
        };
        let keys = pace.finish(keys, &sight, reaction, now, &mut dice, &clear, 0.0, 1.0);
        moved_in_a_hold |= held && keys.forward != 0;
        if keys.forward != 0 && keys.walk {
            walked += 1;
            gap -= 10.0;
        }
    }
    check(
        !moved_in_a_hold && walked > 20 && charged_from.is_some_and(|gap| gap <= 320.0),
        format!(
            "moved while holding: {moved_in_a_hold}; looks walked {walked}; began its charge at {charged_from:?} units"
        ),
    )
}

/// A creature that deflects and walks at a shooter, with no shot or bolt about,
/// walks forward straight (no side key), with its guard up.
fn guarded_walk_keys() -> Result<String, String> {
    let sight = seen(|s| {
        *s = duel_sight(600.0);
        s.ranged = true;
        s.deflects = true;
        s.tier = Tier::Skilled;
    });
    let mut pace = Pacing::default();
    let mut dice = Dice::new(1000, SimId(1));
    let clear = |_: i8, _: i8| true;
    let (way, reaction) = pace.decide(&sight, 1000, &mut dice, &clear);
    let keys = Keys {
        forward: 127,
        ..Keys::default()
    };
    let keys = pace.finish(keys, &sight, reaction, 1000, &mut dice, &clear, 0.0, 1.0);
    check(
        way == Way::Advance && keys.forward > 0 && keys.walk && pace.guard_until > 1000,
        format!("{way:?} {keys:?}, guard up until {}", pace.guard_until),
    )
}

/// Only a shot aimed at a creature makes it stand: a shooter aiming along a line
/// that passes within the lane of it counts, one aiming elsewhere does not.
fn aim_is_at_it() -> Result<String, String> {
    let rows = [
        ("straight at it", [0.0, 1.0, 0.0], true),
        ("at an ally 400 units aside", [0.7, 0.7, 0.0], false),
        ("away from it", [0.0, -1.0, 0.0], false),
    ];
    let got = rows.map(|(_, forward, _)| aimed_at([0.0, 0.0, 0.0], forward, [0.0, 800.0, 0.0]));
    let want = rows.map(|(.., aimed)| aimed);
    check(
        got == want,
        format!("aimed_at {rows:?}: {got:?}, the rules ask {want:?}"),
    )
}

/// The pace and the keys after each of `count` thinks, 100 ms apart, of a
/// fresh pace that sees `sight(look)`. When `swings` its own swing is under way
/// for 4 thinks after it presses attack; else no swing ever begins.
fn drive(count: u64, swings: bool, sight: impl Fn(u64) -> Sight) -> Vec<(Pacing, Keys)> {
    let mut pace = Pacing::default();
    let mut swinging_until = 0;
    (0..count)
        .map(|look| {
            let now = 1000 + look * 100;
            let mut seen = sight(look);
            seen.own_swinging = swings && look < swinging_until;
            seen.own_ducked = pace.keys.up < 0;
            let mut dice = Dice::new(now, SimId(1));
            let clear = |_: i8, _: i8| true;
            let (way, reaction) = pace.decide(&seen, now, &mut dice, &clear);
            let keys = Keys {
                forward: match way {
                    Way::Advance => 127,
                    Way::Retreat => -127,
                    Way::Hold => 0,
                },
                ..Keys::default()
            };
            let keys = pace.finish(keys, &seen, reaction, now, &mut dice, &clear, 0.0, 1.0);
            if swings && !seen.own_swinging && keys.attack {
                swinging_until = look + 4;
            }
            (pace, keys)
        })
        .collect()
}

/// A creature of `tier` and `style` with `points` Stamina, with a target 60
/// units away.
fn tiered(tier: Tier, style: Option<Style>, points: i32) -> Sight {
    let mut sight = duel_sight(60.0);
    sight.tier = tier;
    sight.style = style;
    sight.own_points = points;
    sight
}

/// `sight` with its target stunned, so that the long special moves are open
/// too (`pace::long_allowed`).
fn disabled(sight: Sight) -> Sight {
    Sight {
        foe_disabled: true,
        ..sight
    }
}

/// The special moves a drive pressed the keys of, in the order it began them.
fn begun(run: &[(Pacing, Keys)]) -> Vec<Special> {
    let before = std::iter::once(0).chain(run.iter().map(|(pace, _)| pace.special));
    before
        .zip(run.iter().map(|(pace, _)| pace.special))
        .filter(|&(was, now)| was == 0 && now != 0)
        .filter_map(|(_, now)| Special::of_mark(now))
        .collect()
}

/// A tag is a boss's by the list, in any case, and a party member is never
/// one.
fn companion_is_never_a_boss() -> Result<String, String> {
    let rows = [
        (found_tier(true, 0, ("darthsion", false), None), Tier::Boss),
        (found_tier(true, 0, ("DarthSion", false), None), Tier::Boss),
        (
            found_tier(true, 0, ("darthsion", true), None),
            Tier::Skilled,
        ),
        (found_tier(false, 0, ("kreia", true), None), Tier::Ordinary),
        (
            found_tier(true, 0, ("g_darkjedi01", false), None),
            Tier::Skilled,
        ),
    ];
    check(
        rows.iter().all(|(got, want)| got == want) && !is_boss_tag("g_darkjedi01"),
        format!("tiers (tag, in the party): {rows:?}"),
    )
}

/// An Ordinary creature starts no charge and no special move over a minute
/// of fighting, of whatever style, with the target near and far.
fn ordinary_stays_plain() -> Result<String, String> {
    let run = drive(600, true, |look| {
        let apart = if look % 40 < 20 { 60.0 } else { 200.0 };
        let mut sight = tiered(Tier::Ordinary, Some(Style::Fast), 100);
        sight.gap = apart - TIP;
        sight
    });
    let charged = run.iter().any(|(pace, _)| pace.charge != Charge::None);
    let special = run
        .iter()
        .any(|(pace, keys)| pace.special != 0 || keys.alt || keys.up != 0);
    let swings = run.iter().filter(|(_, keys)| keys.attack).count();
    check(
        !charged && !special && swings > 5,
        format!(
            "charged {charged}, pressed a special move {special}, looks pressing attack {swings}"
        ),
    )
}

/// A boss starts the special moves of its style, and a style names them. Its
/// target is stunned, so that the long moves are open too.
fn boss_uses_its_style() -> Result<String, String> {
    let has = |style: Style, wanted: &[Special]| {
        wanted
            .iter()
            .all(|special| specials(Some(style)).contains(special))
    };
    let table = has(Style::Fast, &[Special::Lunge])
        && has(Style::Medium, &[Special::FlipSlash, Special::Leap])
        && has(Style::Staff, &[Special::JumpAttack, Special::Spin])
        && specials(None).is_empty();
    let styles = [
        Style::Fast,
        Style::Medium,
        Style::Strong,
        Style::Dual,
        Style::Staff,
    ];
    let seen: Vec<(Style, Vec<Special>)> = styles
        .into_iter()
        .map(|style| {
            let run = drive(600, true, |_| {
                disabled(tiered(Tier::Boss, Some(style), 100))
            });
            (style, begun(&run))
        })
        .collect();
    let own = seen
        .iter()
        .all(|(style, moves)| moves.iter().all(|m| specials(Some(*style)).contains(m)));
    let many = seen.iter().filter(|(_, moves)| moves.len() >= 4).count() >= 3;
    check(
        table && own && many,
        format!(
            "style table {table}; every move its style's {own}; counts {:?}",
            seen.iter().map(|(s, m)| (*s, m.len())).collect::<Vec<_>>()
        ),
    )
}

/// A boss that cannot start a special move (too little Stamina, no style, a
/// kata its style lacks) swings plainly on the same look and presses no special
/// keys.
fn special_falls_back() -> Result<String, String> {
    let cases: [(&str, Sight); 3] = [
        ("50 Stamina", tiered(Tier::Boss, Some(Style::Medium), 50)),
        ("no style", tiered(Tier::Boss, None, 100)),
        ("a style with no kata and no Stamina for the rest", {
            let mut sight = tiered(Tier::Boss, Some(Style::Dual), 55);
            sight.kata_cost = None;
            sight
        }),
    ];
    let got: Vec<(&str, bool, bool)> = cases
        .iter()
        .map(|(name, sight)| {
            let run = drive(300, true, |_| *sight);
            let plain = run
                .iter()
                .any(|(_, keys)| keys.attack && keys.up == 0 && !keys.alt);
            let special = run
                .iter()
                .any(|(pace, keys)| pace.special != 0 || keys.alt || keys.up != 0);
            (*name, plain, special)
        })
        .collect();
    check(
        got.iter().all(|&(_, plain, special)| plain && !special),
        format!("(case, swung plainly, pressed special keys): {got:?}"),
    )
}

/// A special move the sim never starts (its swing does not begin) is given up
/// within 8 thinks, and the creature then swings plainly: it never stands
/// pressing keys.
fn refused_special_gives_up() -> Result<String, String> {
    let run = drive(300, false, |_| tiered(Tier::Boss, Some(Style::Medium), 100));
    let pressed = |keys: &Keys| keys.alt || keys.up != 0;
    let longest = run
        .chunk_by(|a, b| pressed(&a.1) == pressed(&b.1))
        .filter(|chunk| pressed(&chunk[0].1))
        .map(<[_]>::len)
        .max()
        .unwrap_or(0);
    let tried = !begun(&run).is_empty();
    let plain = run
        .iter()
        .filter(|(_, keys)| keys.attack && !pressed(keys))
        .count();
    check(
        tried && longest <= 8 && plain > 20,
        format!(
            "tried a special move {tried}; longest run of its keys {longest} thinks (8 at most); plain swings pressed {plain}"
        ),
    )
}

/// A boss never starts the same special move twice in a row when its style has
/// more than one. Its target is stunned, so that the long moves are open too.
fn no_special_twice() -> Result<String, String> {
    let run = drive(1200, true, |_| {
        disabled(tiered(Tier::Boss, Some(Style::Staff), 100))
    });
    let moves = begun(&run);
    let twice = moves.windows(2).any(|pair| pair[0] == pair[1]);
    check(
        moves.len() >= 6 && !twice,
        format!(
            "{} special moves begun, the same one twice in a row: {twice}",
            moves.len()
        ),
    )
}

/// A creature in its rest between attacks swings at once at a reeling target
/// and not at a target that stands.
fn reads_beat_the_rest() -> Result<String, String> {
    let resting = |reeling: bool| {
        let mut pace = Pacing {
            rest_until: 10_000,
            ..Pacing::default()
        };
        let mut sight = tiered(Tier::Skilled, None, 100);
        sight.reeling = reeling;
        let mut dice = Dice::new(1000, SimId(1));
        let clear = |_: i8, _: i8| true;
        let (_, reaction) = pace.decide(&sight, 1000, &mut dice, &clear);
        pace.finish(
            Keys::default(),
            &sight,
            reaction,
            1000,
            &mut dice,
            &clear,
            0.0,
            1.0,
        )
        .attack
    };
    let (reeling, standing) = (resting(true), resting(false));
    check(
        reeling && !standing,
        format!(
            "swung in its rest at a reeling target {reeling}, at a target that stands {standing}"
        ),
    )
}

/// A creature rests between attacks for its tier's time: the thinks between
/// the end of one swing and the start of the next.
fn rests_between_attacks() -> Result<String, String> {
    let bounds = [
        (
            rules::ai::duelling::tiers::rest_ms::ORDINARY[0],
            rules::ai::duelling::tiers::rest_ms::ORDINARY[1],
        ),
        (
            rules::ai::duelling::tiers::rest_ms::SKILLED[0],
            rules::ai::duelling::tiers::rest_ms::SKILLED[1],
        ),
        (
            rules::ai::duelling::tiers::rest_ms::BOSS[0],
            rules::ai::duelling::tiers::rest_ms::BOSS[1],
        ),
    ];
    let got: Vec<(Tier, u64, u64)> = TIERS
        .into_iter()
        .map(|tier| {
            let run = drive(600, true, |_| tiered(tier, None, 100));
            let presses: Vec<u64> = (0..run.len() as u64)
                .filter(|&look| {
                    run[look as usize].1.attack
                        && look
                            .checked_sub(1)
                            .is_none_or(|before| !run[before as usize].1.attack)
                })
                .collect();
            let gaps: Vec<u64> = presses
                .windows(2)
                .map(|pair| (pair[1] - pair[0]) * 100 - 400)
                .collect();
            (
                tier,
                gaps.iter().copied().min().unwrap_or(0),
                gaps.iter().copied().max().unwrap_or(0),
            )
        })
        .collect();
    check(
        got.iter()
            .zip(bounds)
            .all(|(&(_, least, most), (low, high))| least + 100 >= low && most <= high + 200),
        format!("(tier, least rest, most rest) in ms: {got:?}; asked {bounds:?} (100 ms of slack)"),
    )
}

/// A breaker by tier.
fn breakers_by_tier() -> Result<String, String> {
    let got = [
        breaker(Tier::Ordinary, true, true),
        breaker(Tier::Skilled, true, true),
        breaker(Tier::Skilled, false, true),
        breaker(Tier::Boss, false, true),
        breaker(Tier::Boss, true, false),
        breaker(Tier::Boss, false, false),
    ];
    let want = [
        Breaker::Kick,
        Breaker::Push,
        Breaker::Kick,
        Breaker::Special,
        Breaker::Push,
        Breaker::Kick,
    ];
    check(got == want, format!("breakers {got:?}, asked {want:?}"))
}

/// A Force power starts only with no swing of its own playing, the target outside
/// its weapon's reach and its wait over.
fn power_waits_for_a_gap() -> Result<String, String> {
    let rows = [
        ((true, false, 1000, 0), false),
        ((false, true, 1000, 0), false),
        ((false, false, 1000, 2000), false),
        ((false, false, 2000, 2000), true),
        ((false, false, 1000, 0), true),
    ];
    let bad: Vec<_> = rows
        .iter()
        .filter(|((swing, reach, now, at), want)| {
            power_allowed(false, *swing, *reach, *now, *at) != *want
        })
        .collect();
    check(bad.is_empty(), format!("wrong answers: {bad:?}"))
}

/// The wait after a power is 6 to 10 seconds, and 4 to 7 seconds for a Boss.
fn power_wait_by_tier() -> Result<String, String> {
    let waits = |boss: bool| -> Vec<u64> {
        (0..200u64)
            .map(|now| {
                let mut pace = Pacing::default();
                pace.start_power(boss, now * 1000, &mut Dice::new(now * 1000, SimId(3)));
                pace.power_at - now * 1000
            })
            .collect()
    };
    let spread = |waits: &[u64]| {
        (
            waits.iter().min().copied().unwrap_or(0),
            waits.iter().max().copied().unwrap_or(0),
        )
    };
    let (ordinary, boss) = (spread(&waits(false)), spread(&waits(true)));
    check(
        ordinary.0 >= 6000
            && ordinary.1 <= 10_000
            && ordinary.1 - ordinary.0 > 3000
            && boss.0 >= 4000
            && boss.1 <= 7000
            && boss.1 - boss.0 > 2000,
        format!("waits {ordinary:?} ms and, for a Boss, {boss:?} ms"),
    )
}

fn reach_table() -> Result<String, String> {
    let rows = [
        (reach(true, 200.0, 0.0, true, true, 0), Reach::Floor),
        (reach(false, -5.0, 30.0, true, true, 0), Reach::Blade),
        (
            reach(false, 40.0, out_of::JUMP_RISE, true, false, 0),
            Reach::Jump,
        ),
        (reach(false, 40.0, 90.0, true, true, 0), Reach::ForceJump),
        (reach(false, 40.0, 90.0, true, false, 0), Reach::Not),
        (reach(false, 40.0, 20.0, false, true, 0), Reach::Not),
        (reach(false, 40.0, 20.0, true, true, 2), Reach::Not),
        (reach(false, 40.0, 100.0, true, true, 0), Reach::Not),
    ];
    let wrong: Vec<_> = rows.iter().filter(|(got, want)| got != want).collect();
    check(
        wrong.is_empty(),
        format!("wrong answers (got, wanted): {wrong:?}"),
    )
}

fn fallback_table() -> Result<String, String> {
    let rows = [
        (fallback(Tier::Skilled, true, false), Fallback::Push),
        (fallback(Tier::Boss, true, true), Fallback::Push),
        (fallback(Tier::Ordinary, true, true), Fallback::Ranged),
        (fallback(Tier::Ordinary, false, false), Fallback::Hide),
        (fallback(Tier::Boss, false, false), Fallback::Hide),
    ];
    let wrong: Vec<_> = rows.iter().filter(|(got, want)| got != want).collect();
    check(
        wrong.is_empty(),
        format!("wrong answers (got, wanted): {wrong:?}"),
    )
}

fn powers_are_free() -> Result<String, String> {
    let (held, free) = (
        power_allowed(false, true, true, 0, 99_000),
        power_allowed(true, true, true, 0, 99_000),
    );
    check(
        !held && free,
        format!(
            "a power mid-swing, in reach, before its wait is over: {held}; out of reach: {free}"
        ),
    )
}

/// A weak character's rating of a new enemy goes by the share of its
/// vitality it has left, for an ally and an enemy, against all four kinds of
/// weapon. With all of its 30 points it advances on a lightsaber, a blade or
/// a gun nearby (Aggression 6 or more), and it does not run from a gun far
/// away (4 or more). A nearly dead ally can still back away. A character with
/// 400 points rates as it did before the share counted.
fn rate_scales_with_max_hp() -> Result<String, String> {
    let mut failures = Vec::new();
    let arms = [
        ("saber", Arms::Saber { lit: true }, 100.0, 6i8),
        ("near_gun", Arms::Gun { firing: false }, 120.0, 6i8),
        ("far_gun", Arms::Gun { firing: false }, 400.0, 4i8),
        ("melee", Arms::Other, 100.0, 6i8),
    ];
    for ally in [true, false] {
        for (label, weapon, gap, min_full) in arms {
            // Full HP (e.g. level-3 30/30 -> 1.0)
            let mut pace = Pacing::default();
            let mut sight = duel_sight(gap);
            sight.ally = ally;
            sight.arms = weapon;
            (sight.health, sight.health_share) = (30.0, 1.0);
            let mut dice = Dice::new(1000, SimId(1));
            let (way, _) = pace.decide(&sight, 1000, &mut dice, &|_, _| true);
            if pace.aggression < min_full {
                failures.push(format!(
                    "ally={ally} {label} full HP: aggr {} < {min_full}",
                    pace.aggression
                ));
            }
            if label == "far_gun" && way == Way::Retreat {
                failures.push(format!(
                    "ally={ally} far_gun full HP retreated (aggr {})",
                    pace.aggression
                ));
            }
            if label != "far_gun" && way != Way::Advance {
                failures.push(format!(
                    "ally={ally} {label} full HP did not advance: {way:?} (aggr {})",
                    pace.aggression
                ));
            }
            // Low HP (e.g. level-3 3/30 -> 0.1): melee/saber drops below full-HP aggression
            let mut low = Pacing::default();
            (sight.health, sight.health_share) = (3.0, 0.1);
            let mut dice = Dice::new(1000, SimId(2));
            let _ = low.decide(&sight, 1000, &mut dice, &|_, _| true);
            if label != "far_gun" && low.aggression >= pace.aggression {
                failures.push(format!(
                    "ally={ally} {label} low HP aggr {} not below full HP {}",
                    low.aggression, pace.aggression
                ));
            }
        }
    }
    // 1 HP ally can still drop to Aggression < back_below (4) and retreat when broken.
    let mut hurt = Pacing::default();
    let mut sight = duel_sight(20.0);
    sight.ally = true;
    sight.arms = Arms::Saber { lit: true };
    (sight.health, sight.health_share) = (1.0, 1.0 / 30.0);
    let mut dice = Dice::new(1000, SimId(3));
    let _ = hurt.decide(&sight, 1000, &mut dice, &|_, _| true);
    sight.saber_move = 1;
    sight.broken = true;
    let (way, _) = hurt.decide(&sight, 1600, &mut dice, &|_, _| true);
    if hurt.aggression >= rules::ai::blades::distance::BACK_BELOW || way != Way::Retreat {
        failures.push(format!(
            "hurt ally did not retreat after guard break: aggr {}, way {way:?}",
            hurt.aggression
        ));
    }
    // An enemy with all of its 400 points that meets a lightsaber with
    // Aggression 3: (2 x 6 + 7 + 3) / 3 rounds up to 8.
    let mut veteran = Pacing {
        aggression: 3,
        weighed: 99,
        // No rise is due, so the think only rates the enemy.
        rise_due: 60_000,
        ..Pacing::default()
    };
    let mut vet_sight = duel_sight(100.0);
    vet_sight.foe = SimId(2);
    vet_sight.ally = false;
    vet_sight.arms = Arms::Saber { lit: true };
    (vet_sight.health, vet_sight.health_share) = (400.0, 1.0);
    let mut dice = Dice::new(1000, SimId(4));
    let (vet_way, _) = veteran.decide(&vet_sight, 1000, &mut dice, &|_, _| true);
    if veteran.aggression != 8 || vet_way != Way::Advance {
        failures.push(format!(
            "high-level non-boss vs saber: aggr {} (want 8), way {vet_way:?}",
            veteran.aggression
        ));
    }
    check(
        failures.is_empty(),
        if failures.is_empty() {
            "all 4 weapon classes x ally/hostile at full & low HP + hurt ally retreat + high-level enemy".into()
        } else {
            failures.join("; ")
        },
    )
}

pub fn probes() -> Vec<(&'static str, Result<String, String>)> {
    vec![
        ("companion_is_never_a_boss", companion_is_never_a_boss()),
        ("ordinary_stays_plain", ordinary_stays_plain()),
        ("boss_uses_its_style", boss_uses_its_style()),
        ("special_falls_back", special_falls_back()),
        ("refused_special_gives_up", refused_special_gives_up()),
        ("no_special_twice", no_special_twice()),
        ("reads_beat_the_rest", reads_beat_the_rest()),
        ("rests_between_attacks", rests_between_attacks()),
        ("breakers_by_tier", breakers_by_tier()),
        ("power_waits_for_a_gap", power_waits_for_a_gap()),
        ("power_wait_by_tier", power_wait_by_tier()),
        ("advances_between_shots", advances_between_shots()),
        ("guarded_walk_keys", guarded_walk_keys()),
        ("aim_is_at_it", aim_is_at_it()),
        ("holds_while_bolts_come", holds_while_bolts_come()),
        ("bolt_is_headed_at", bolt_is_headed_at()),
        (
            "deflector_walks_guarded",
            approach_is((true, false, 400.0, true), Approach::WalkGuarded),
        ),
        (
            "deflector_charges_from_eight_meters",
            approach_is((true, false, 300.0, true), Approach::Charge),
        ),
        (
            "tired_deflector_charges",
            approach_is((true, true, 450.0, true), Approach::Charge),
        ),
        (
            "tired_deflector_runs_when_far",
            approach_is((true, true, 500.0, false), Approach::Run),
        ),
        (
            "blade_runs_at_a_gun",
            approach_is((false, false, 400.0, false), Approach::Run),
        ),
        ("charge_distances", charge_distances()),
        ("charge_waits", charge_waits()),
        ("charge_endings", charge_endings()),
        ("blocked_charge_gives_up", blocked_charge_gives_up()),
        ("refused_kick_does_not_stall", refused_kick_does_not_stall()),
        ("kicks_are_bounded", kicks_are_bounded()),
        (
            "swing_is_waited_out_before_a_kick",
            swing_is_waited_out_before_a_kick(),
        ),
        (
            "swallowed_kick_is_not_counted",
            swallowed_kick_is_not_counted(),
        ),
        ("walks_near_a_blade", walks_near_a_blade()),
        ("runs_after_a_backing_target", runs_after_a_backing_target()),
        ("sidestep_is_kept", sidestep_is_kept()),
        ("choice_is_kept", choice_is_kept()),
        ("backing_is_run_after", backing_is_run_after()),
        ("swings_at_a_walk", swings_at_a_walk()),
        ("tier_is_found", tier_is_found()),
        ("presses_a_tired_target", presses_a_tired_target()),
        ("swings_at_a_reeling_target", swings_at_a_reeling_target()),
        (
            "skilled_swings_out_of_a_parry",
            skilled_swings_out_of_a_parry(),
        ),
        ("presses_a_won_lock", presses_a_won_lock()),
        ("steps_away_from_a_kata", steps_away_from_a_kata()),
        ("boss_guards_against_a_kata", boss_guards_against_a_kata()),
        ("reeling_moves", reeling_moves()),
        ("guards_during_a_won_lock", guards_during_a_won_lock()),
        ("swings_at_a_turned_back", swings_at_a_turned_back()),
        ("breaks_a_long_block", breaks_a_long_block()),
        ("backs_off_when_tired", backs_off_when_tired()),
        ("boss_rests_once", boss_rests_once()),
        (
            "tired_against_a_gun_does_not_back_off",
            tired_against_a_gun_does_not_back_off(),
        ),
        ("ai_keeps_forty", ai_keeps_forty()),
        ("reach_table", reach_table()),
        ("fallback_table", fallback_table()),
        ("powers_are_free_out_of_reach", powers_are_free()),
        ("rate_scales_with_max_hp", rate_scales_with_max_hp()),
    ]
}
