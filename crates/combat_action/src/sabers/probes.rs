//! Pure unit probes for real-time lightsaber rules (`combat_action::sabers`).
//!
//! These checks do not depend on `sim`'s `SimWorld`, `Level`, or `Snapshot`
//! test harness. They run alongside the in-world saber probes in `sim` through
//! `launcher::sim_probes` and `approved_tests`.

use sim_core::{SimId, SimRng};
use sim_world::combat::sheet::{Delivery, SaberShape, Sheet, Weapon, feats};
use sim_world::combat::{Fighter, Missile};
use sim_world::math;
use sim_world::motion::{Anim, AnimInfo, AnimTable, Animator, MotionState, Parts, play_flags};
use sim_world::saber::blades::Posed;
use sim_world::saber::{DuelPace as Pace, Move};
use sim_world::skeleton::Met;

use super::defence::{duel_bolt_block_with_rules, shots};
use super::duel_rules::parry_met;
use super::exchange::{self, Exchange, Guard, Kicked, PLAIN_BLOCK_COST, Side, Took, resolve};
use super::kick;
use super::posed::PosedActionExt as _;

pub type Checks = Vec<(&'static str, Result<String, String>)>;

fn check(ok: bool, detail: String) -> Result<String, String> {
    if ok { Ok(detail) } else { Err(detail) }
}

fn rule_rows<I: std::fmt::Debug + Copy, O: std::fmt::Debug + PartialEq>(
    rows: &[(I, O)],
    ask: impl Fn(I) -> O,
) -> (bool, String) {
    let mut right = true;
    let mut said = Vec::new();
    for &(input, ref want) in rows {
        let got = ask(input);
        let ok = got == *want;
        right &= ok;
        let wrong = if ok {
            String::new()
        } else {
            format!(" (want {want:?})")
        };
        said.push(format!("{input:?} -> {got:?}{wrong}"));
    }
    (right, said.join("; "))
}

fn side(points: i32, guard: Guard) -> Side {
    Side {
        npc: false,
        points,
        chance: 500,
        critical: false,
        heavy: false,
        heavy_break: false,
        power: 1,
        attacking: false,
        faking: false,
        kata: false,
        unblockable: false,
        lunge: false,
        super_break: false,
        guard,
        block_cost_permille: PLAIN_BLOCK_COST,
    }
}

fn attack(more: fn(&mut Side)) -> Side {
    let mut s = Side {
        attacking: true,
        ..side(100, Guard::None)
    };
    more(&mut s);
    s
}

/// Pure unit checks belonging to the `duel rules` probe group.
pub fn duel_probes() -> Checks {
    vec![
        ("arc_by_tier", arc_by_tier()),
        ("bolt_price_by_tier", bolt_price_by_tier()),
        ("wild_deflection_is_free", wild_deflection_is_free()),
        ("unknown_shooter_way", unknown_shooter_way()),
        ("split_kick_posed_slowed", split_kick_posed_slowed()),
        (
            "saber_clips_play_at_their_speed",
            saber_clips_play_at_their_speed(),
        ),
        (
            "hit_confirm_cuts_only_the_tail",
            hit_confirm_cuts_only_the_tail(),
        ),
        ("spin_kick_turns_all_around", spin_kick_turns_all_around()),
        ("npc_kick_rolls", npc_kick_rolls()),
        ("npc_kick_guards", npc_kick_guards()),
        ("critical_doubles_the_cost", critical_doubles_the_cost()),
        (
            "saber_throw_from_low_ready_and_unlit",
            saber_throw_from_low_ready_and_unlit(),
        ),
    ]
}

/// Pure unit checks belonging to the `duelling` probe group.
pub fn duelling_probes() -> Checks {
    vec![
        ("late_grace_edges", late_grace_edges()),
        ("late_press_needs_a_stopped_blow", late_upgradeable()),
        ("idle_guard_decisions", idle_guard_decisions()),
        ("empty_block_outcomes", empty_block_outcomes()),
        (
            "npc_heavy_parry_exchange_parity",
            npc_heavy_parry_exchange_parity(),
        ),
        ("both_swing_stamina_parity", both_swing_stamina_parity()),
    ]
}

/// Pure unit checks belonging to the `stance sets` probe group.
pub fn stance_probes() -> Checks {
    vec![("parry_directions", parry_directions())]
}

fn arc_at((tier, degrees): (u8, i32)) -> bool {
    let (sin, cos) = math::sin_cos_deg(degrees as f32);
    shots::in_arc(tier, [1.0, 0.0, 0.0], [cos, sin, 0.0])
}

fn arc_by_tier() -> Result<String, String> {
    let mut rows = vec![((0, 0), false)];
    for (tier, edge) in [(1u8, 60), (2, 90), (3, 120)] {
        for side in [1, -1] {
            rows.extend([
                ((tier, side * (edge - 1)), true),
                ((tier, side * edge), true),
                ((tier, side * (edge + 1)), false),
            ]);
        }
        rows.push(((tier, 180), false));
    }
    let (right, said) = rule_rows(&rows, arc_at);
    check(right, format!("advanced: {said}"))
}

fn bolt_price_by_tier() -> Result<String, String> {
    let rows = [
        ((20, 1, 0), 17),
        ((20, 3, 0), 11),
        ((20, 3, 3), 8),
        ((20, 3, 8), 3),
        ((20, 3, 20), 2),
        ((1, 3, 0), 1),
    ];
    let (right, said) = rule_rows(&rows, |(cost, tier, deflect)| {
        shots::bolt_price(cost, tier, deflect)
    });
    check(right, format!("advanced: {said}"))
}

fn wild_deflection_is_free() -> Result<String, String> {
    let saber = Weapon {
        delivery: Delivery::Saber(SaberShape::Single),
        ..Weapon::UNARMED
    };
    let ps = MotionState::standing([0.0, 0.0, 0.0], 0.0);
    let bolt = Missile {
        owner: SimId(1),
        weapon: Weapon::UNARMED,
        cadence_ms: 1000,
        share: 1000,
        base: [100.0, 0.0, 0.0],
        from_ms: 0,
        velocity: [-900.0, 0.0, 0.0],
        half_size: 2.0,
        blockable: true,
        until_ms: 2000,
        lob: None,
        held: None,
        scripted: false,
        power: false,
    };
    let mut rng = SimRng::new(7, 0);
    let mut results = Vec::new();
    for &feat in &[feats::JEDI_DEFENSE[0], feats::JEDI_DEFENSE[2]] {
        let mut sheet = Sheet::commoner();
        sheet.level = 10;
        sheet.weapons[0] = Some(saber);
        sheet.feats = sheet.feats.with(feat);
        let mut fighter = Fighter::of(&sheet);
        fighter.saber.on = true;
        fighter.saber.duel.points = 50;
        let fate = duel_bolt_block_with_rules(
            true,
            &mut fighter,
            &ps,
            &sheet,
            &bolt,
            [10.0, 0.0, 0.0],
            true,
            (Some([100.0, 0.0, 0.0]), 0),
            (100, 1),
            &mut rng,
            &rules::DEFAULTS,
        );
        results.push((fate.is_some(), fighter.saber.duel.points));
    }
    let right = rules::duel::bolts::WILD == [0, 0] && results == [(true, 50), (true, 50)];
    check(
        right,
        format!(
            "advanced: wild={:?}, results={results:?}",
            rules::duel::bolts::WILD
        ),
    )
}

fn unknown_shooter_way() -> Result<String, String> {
    let rows = [
        (
            (Some([300.0, 0.0, 0.0]), [-900.0, 0.0, 0.0]),
            [1.0, 0.0, 0.0],
        ),
        ((None, [-900.0, 0.0, 0.0]), [1.0, 0.0, 0.0]),
        ((None, [0.0, 450.0, 0.0]), [0.0, -1.0, 0.0]),
    ];
    let (right, said) = rule_rows(&rows, |(shooter, velocity)| {
        let mut way = shots::to_shooter([0.0; 3], shooter, velocity);
        math::normalize(&mut way);
        way
    });
    check(right, format!("advanced: {said}"))
}

fn split_kick_posed_slowed() -> Result<String, String> {
    let table = AnimTable::from_lookup(|_| {
        Some(AnimInfo {
            first_frame: 1,
            frames: 20,
            frame_lerp: 50,
            feet: None,
            looping: false,
        })
    });
    let speeds = |anim| {
        let mut ps = MotionState::standing([0.0; 3], 0.0);
        ps.legs.anim = anim;
        ps.torso.anim = anim;
        let mut pose = Posed::default();
        pose.follow(&ps, &table, None, 1000);
        [pose.legs, pose.torso].map(|part| part.map_or(0.0, |s| s.playback.speed))
    };
    let side = speeds(Anim::BOTH_A7_KICK_R);
    let split = speeds(Anim::BOTH_A7_KICK_RL);
    let want = f32::from(rules::duel::kicks::SPLIT_SPEED_PCT) / 100.0;
    let slowed = (0..2).all(|i| side[i] > 0.0 && (split[i] / side[i] - want).abs() < 0.01);
    check(
        slowed,
        format!(
            "the posed split kick plays legs and torso at {split:?}, a side kick at {side:?}; want {want}×"
        ),
    )
}

/// A saber move whose speed set its timer plays its clip at that speed on
/// the legs and the torso alike, so a fast-style spin turns the whole body
/// at 1.5 times the clip's rate. A move held for its clip's whole length
/// plays at the clip's own rate, whatever speed it was asked for
/// (`Part::speed`). A medium swing at 0.85 that a mod style makes take 1.5
/// times as long shows as much of its clip before its timer runs out as the
/// unchanged swing does.
fn saber_clips_play_at_their_speed() -> Result<String, String> {
    let table = AnimTable::from_lookup(|_| {
        Some(AnimInfo {
            first_frame: 1,
            frames: 20,
            frame_lerp: 50,
            feet: None,
            looping: false,
        })
    });
    let animator = Animator {
        table: &table,
        sent_legs: Anim::BOTH_STAND1,
        sent_torso: Anim::BOTH_STAND1,
    };
    let played = |set: u8, speed: f32, clip_speed: f32| {
        let mut ps = MotionState::standing([0.0; 3], 0.0);
        let anim = Anim::BOTH_T1__R__L;
        animator.play_paced(&mut ps, Parts::WHOLE, anim, set, speed, clip_speed);
        let mut pose = Posed::default();
        pose.follow(&ps, &table, None, 1000);
        let speeds = [pose.legs, pose.torso].map(|part| part.map_or(0.0, |s| s.playback.speed));
        (speeds, ps.torso.timer)
    };
    let own = played(play_flags::HOLD_FULL, 1.0, 1.0).0[1];
    let move_hold = play_flags::OVER_ANY | play_flags::HOLD_FULL | play_flags::HOLD_MOVE;
    let (spin, _) = played(move_hold, 1.5, 1.5);
    let (whole, _) = played(play_flags::HOLD_FULL, 1.4, 1.4);
    let at = |speeds: [f32; 2], want: f32| speeds.iter().all(|s| (s / own - want).abs() < 0.01);
    // The clip's own milliseconds a part shows before its timer runs out.
    let shown = |(speeds, timer): ([f32; 2], i32)| speeds[1] / own * timer as f32;
    let plain = shown(played(move_hold, 0.85, 0.85));
    let slow = shown(played(move_hold, 2.0 - 1.5 * (2.0 - 0.85), 0.85 / 1.5));
    check(
        own > 0.0 && at(spin, 1.5) && at(whole, 1.0) && (slow / plain - 1.0).abs() < 0.01,
        format!(
            "a whole-body spin at 1.5× plays legs and torso at {spin:?}, a move held for its whole clip at {whole:?}; the clip's own rate is {own}. A swing at 0.85 shows {plain:.0} ms of its clip, and the same swing made 1.5 times as long shows {slow:.0} ms"
        ),
    )
}

/// A 1000 ms swing that hits 200 ms in ends at 750 ms (its last quarter
/// cut), not at 600 ms (half of what was left). A second hit 300 ms later,
/// or on a second foe in the same tick, cuts nothing more. A hit 700 ms in
/// halves what is left.
fn hit_confirm_cuts_only_the_tail() -> Result<String, String> {
    let hits = &rules::DEFAULTS.duel.hits;
    let whole = 1000;
    let tail = whole * hits.confirm_tail as i32 / 100;
    let early = super::confirmed_wait(800, 800, whole, hits);
    let same_tick = super::confirmed_wait(early, 800, whole, hits);
    let again = super::confirmed_wait(early - 300, 500, whole, hits);
    let late = super::confirmed_wait(300, 300, whole, hits);
    let halved = (300.0 * hits.confirm) as i32;
    check(
        200 + early == whole - tail
            && same_tick == early
            && again == early - 300
            && late == halved.max(300 - tail),
        format!(
            "a hit 200 ms into a {whole} ms swing leaves {early} ms, a second foe in the same tick {same_tick} ms, a hit 300 ms later {again} ms; a hit 700 ms in leaves {late} ms"
        ),
    )
}

fn spin_kick_turns_all_around() -> Result<String, String> {
    let table = AnimTable::from_lookup(|_| {
        Some(AnimInfo {
            first_frame: 1,
            frames: 34,
            frame_lerp: 50,
            feet: Some([[0.0, 6.0], [0.0, -6.0]]),
            looping: false,
        })
    });
    let mut ps = MotionState::standing([0.0; 3], 0.0);
    ps.legs.anim = Anim::BOTH_A7_KICK_S;
    let length = table.get(ps.legs.anim).length_ms();
    let ways: Vec<[f32; 3]> = (0..length)
        .step_by(20)
        .filter_map(|played| {
            ps.legs.timer = length - played;
            kick::kick(&ps, &table, 0).map(|k| k.direction)
        })
        .collect();
    let toward = |want: [f32; 3]| ways.iter().any(|d| d[0] * want[0] + d[1] * want[1] > 0.9);
    let around = [
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
    ]
    .map(toward);
    check(
        around == [true; 4],
        format!("the spin kick strikes ahead, behind, left and right: {around:?}"),
    )
}

fn npc_kick_rolls() -> Result<String, String> {
    use rules::duel::kicks::{DOWN_CHANCE, GUARD_BREAK};
    type Row = (bool, bool, bool, bool, Option<i32>, Kicked);
    let (guard, [fresh, tired]) = (Some(GUARD_BREAK), DOWN_CHANCE.map(Some));
    let rows: [Row; 8] = [
        (true, true, false, true, None, Kicked::Absorbed),
        (true, false, true, true, None, Kicked::Absorbed),
        (false, true, false, true, guard, Kicked::GuardBroken),
        (false, true, true, false, guard, Kicked::Absorbed),
        (false, false, false, true, fresh, Kicked::Down),
        (false, false, false, false, fresh, Kicked::Absorbed),
        (false, false, true, true, tired, Kicked::Down),
        (false, false, true, false, tired, Kicked::Absorbed),
    ];
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|&(kick_guard, guards, tired, forced, asked, want)| {
            let mut drawn = None;
            let got = exchange::npc_kicked(kick_guard, guards, tired, |percent| {
                drawn = Some(percent);
                forced
            });
            ((got, drawn) != (want, asked)).then(|| {
                format!(
                    "kick guard {kick_guard}, guarding {guards}, tired {tired}, roll {forced}: \
                     {got:?} drawn at {drawn:?}"
                )
            })
        })
        .collect();
    check(
        wrong.is_empty() && (GUARD_BREAK, DOWN_CHANCE) == (60, [25, 60]),
        match wrong.is_empty() {
            true => format!(
                "all {} rows: guard break {GUARD_BREAK}%, fresh knockdown {}%, tired knockdown {}%",
                rows.len(),
                DOWN_CHANCE[0],
                DOWN_CHANCE[1]
            ),
            false => wrong.join("; "),
        },
    )
}

fn npc_kick_guards() -> Result<String, String> {
    use rules::duel::kicks::{DOWN_CHANCE, GUARD_BREAK};
    let rows = [
        (
            "fresh, ready",
            false,
            Move::READY,
            GUARD_BREAK,
            Kicked::GuardBroken,
        ),
        (
            "fresh, swinging",
            false,
            Move::A_T2B,
            DOWN_CHANCE[0],
            Kicked::Down,
        ),
        (
            "fresh, bouncing",
            false,
            Move::B1__R,
            DOWN_CHANCE[0],
            Kicked::Down,
        ),
        (
            "fresh, staggered",
            false,
            Move::H1_TR,
            DOWN_CHANCE[0],
            Kicked::Down,
        ),
        (
            "tired, ready",
            true,
            Move::READY,
            DOWN_CHANCE[1],
            Kicked::Down,
        ),
    ];
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|&(name, tired, mv, asked, want)| {
            let mut drawn = None;
            let guards = exchange::guards_kick(true, tired, mv);
            let got = exchange::npc_kicked(false, guards, tired, |percent| {
                drawn = Some(percent);
                true
            });
            ((got, drawn) != (want, Some(asked))).then(|| {
                format!("{name}: {got:?} drawn at {drawn:?}, expected {want:?} at {asked}")
            })
        })
        .collect();
    check(
        wrong.is_empty(),
        match wrong.is_empty() {
            true => format!("all {} NPCs kicked as expected", rows.len()),
            false => wrong.join("; "),
        },
    )
}

fn critical_doubles_the_cost() -> Result<String, String> {
    let plain = exchange::blocked_cost(10, 500, false);
    let critical = exchange::blocked_cost(10, 500, true);
    check(
        critical == 2 * plain,
        format!("advanced: plain {plain}, critical {critical}"),
    )
}

fn late_grace_edges() -> Result<String, String> {
    let grace = rules::duel::perfect::LATE_GRACE_MS;
    let rows = [(0, false), (1, true), (grace, true), (grace + 1, false)];
    let got = rows.map(|(ms, _)| (ms, exchange::in_late_grace(ms)));
    check(got == rows, format!("late grace edges: {got:?}"))
}

fn late_upgradeable() -> Result<String, String> {
    let plain = attack(|_| {});
    let held = side(100, Guard::Held);
    let tired = side(rules::duel::meters::TIRED, Guard::Held);
    let swinging = Side {
        attacking: true,
        ..held
    };
    let rows = [
        ("plain at a held block", plain, held, false, true),
        ("plain at a tired held block", plain, tired, false, true),
        (
            "lunge past a tired held block",
            attack(|s| s.lunge = true),
            tired,
            false,
            false,
        ),
        (
            "lunge at a held block",
            attack(|s| s.lunge = true),
            held,
            false,
            true,
        ),
        ("two swings meet", plain, swinging, true, false),
        (
            "unblockable at a held block",
            attack(|s| s.unblockable = true),
            held,
            false,
            false,
        ),
    ];
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|&(name, a, d, met, want)| {
            let x = resolve(&a, &d, met);
            let got = exchange::late_upgradeable(&a, &d, met, &x);
            (got != want).then(|| format!("{name}: {got}, expected {want}"))
        })
        .collect();
    check(
        wrong.is_empty(),
        match wrong.is_empty() {
            true => format!("all {} blocks as expected", rows.len()),
            false => wrong.join("; "),
        },
    )
}

type Decided = (bool, bool, bool, [Took; 2], [i32; 2]);

fn decided(x: Exchange) -> Decided {
    (x.passed, x.forced_lock, x.stopped, x.took, x.points)
}

fn idle_guard_decisions() -> Result<String, String> {
    use rules::duel::{block, meters};
    let plain = attack(|_| {});
    let fake = attack(|s| s.faking = true);
    let unblockable = attack(|s| s.unblockable = true);
    let lunge = attack(|s| s.lunge = true);
    let idle = side(100, Guard::None);
    let npc = Side { npc: true, ..idle };
    let swinging = Side {
        attacking: true,
        ..idle
    };
    let wound_up = Side {
        unblockable: true,
        ..idle
    };
    let held = side(100, Guard::Held);
    let tired = side(meters::TIRED, Guard::Held);
    let (unblocked, knocked) = (-block::UNBLOCKED, -block::UNBLOCKABLE);
    let nothing = [Took::Nothing; 2];
    let aside = [Took::Nothing, Took::KnockedAside];
    let parried = [Took::Bounce(Pace::Parried), Took::Parry];
    let passed = |points| (true, false, false, nothing, [0, points]);
    let rows: [(&str, Side, Side, Decided); 11] = [
        ("plain at a player", plain, idle, passed(unblocked)),
        (
            "plain at a player in an unblockable move",
            plain,
            wound_up,
            (
                true,
                false,
                false,
                [Took::HeavyStagger, Took::Nothing],
                [0, unblocked],
            ),
        ),
        ("plain at an NPC", plain, npc, passed(unblocked)),
        ("fake at a player", fake, idle, passed(unblocked)),
        ("fake at an NPC", fake, npc, passed(unblocked)),
        (
            "unblockable at a player",
            unblockable,
            idle,
            (true, false, false, aside, [0, knocked]),
        ),
        (
            "unblockable at a swinging player",
            unblockable,
            swinging,
            (false, false, false, aside, [0, knocked]),
        ),
        (
            "plain at a held block",
            plain,
            held,
            (false, false, true, parried, [-block::BLOCKED, -block::HELD]),
        ),
        (
            "fake at a held block",
            fake,
            held,
            (false, true, false, nothing, [0, 0]),
        ),
        (
            "unblockable at a held block",
            unblockable,
            held,
            (false, false, false, aside, [0, knocked]),
        ),
        (
            "lunge past a tired held block",
            lunge,
            tired,
            (
                false,
                false,
                false,
                [Took::AttackBounce, Took::Stagger],
                [-block::BLOCKED, unblocked],
            ),
        ),
    ];
    let mut right = true;
    let mut said = Vec::new();
    for (name, a, d, want) in rows {
        let got = decided(resolve(&a, &d, true));
        right &= got == want;
        let wrong = if got == want {
            String::new()
        } else {
            format!(", expected {want:?}")
        };
        said.push(format!("{name}: {got:?}{wrong}"));
    }
    check(right, said.join("; "))
}

fn empty_block_outcomes() -> Result<String, String> {
    use Took::{Disarm, KnockedDown, Stagger};
    struct Blow {
        points: i32,
        heavy: bool,
        critical: bool,
        lunge: bool,
    }
    let blow = |points, heavy, critical, lunge| Blow {
        points,
        heavy,
        critical,
        lunge,
    };
    let rows = [
        (blow(0, false, false, false), true, Some(Stagger)),
        (blow(3, false, false, false), true, Some(Stagger)),
        (blow(0, true, false, false), true, Some(KnockedDown)),
        (blow(0, false, true, false), true, Some(Disarm)),
        (blow(0, true, true, false), true, Some(Disarm)),
        (blow(50, false, false, false), true, None),
        (blow(50, true, false, false), true, None),
        (blow(50, false, true, false), true, None),
        (blow(10, false, false, false), true, None),
        (blow(10, false, false, true), false, None),
    ];
    let mut right = true;
    let mut said = Vec::new();
    for (blow, stopped, wanted) in rows {
        let attack = Side {
            heavy: blow.heavy,
            critical: blow.critical,
            lunge: blow.lunge,
            attacking: true,
            ..side(100, Guard::None)
        };
        let x = resolve(&attack, &side(blow.points, Guard::Held), false);
        let empty = x.stopped && matches!(x.took[1], Stagger | KnockedDown | Disarm);
        let got = empty.then_some(x.took[1]);
        let left = blow.points + x.points[1];
        let ok = x.stopped == stopped
            && got == wanted
            && (wanted.is_none() || left == rules::duel::meters::BROKEN_TO);
        right &= ok;
        said.push(format!(
            "{} Stamina, heavy {}, critical {}, lunge {}: stopped {}, blocker {:?}, left {left}{}",
            blow.points,
            blow.heavy,
            blow.critical,
            blow.lunge,
            x.stopped,
            x.took[1],
            if ok { "" } else { " (wrong)" }
        ));
    }
    check(right, said.join("; "))
}

fn npc_heavy_parry_exchange_parity() -> Result<String, String> {
    let heavy = Side {
        heavy: true,
        attacking: true,
        ..side(100, Guard::None)
    };
    let npc = Side {
        npc: true,
        ..side(60, Guard::Npc)
    };
    let player = side(60, Guard::Held);
    let (npc_x, player_x) = (resolve(&heavy, &npc, true), resolve(&heavy, &player, true));
    check(
        npc_x.points[1] < 0 && npc_x.points[1] == player_x.points[1],
        format!(
            "heavy blow vs NPC guard moved Stamina {} (player held {})",
            npc_x.points[1], player_x.points[1]
        ),
    )
}

fn both_swing_stamina_parity() -> Result<String, String> {
    let att = Side {
        attacking: true,
        ..side(100, Guard::None)
    };
    let npc_swing = Side {
        npc: true,
        attacking: true,
        ..side(80, Guard::Npc)
    };
    let player_swing = Side {
        attacking: true,
        ..side(80, Guard::None)
    };
    let npc_x = resolve(&att, &npc_swing, true);
    let player_x = resolve(&att, &player_swing, true);
    check(
        npc_x.points == player_x.points,
        format!(
            "both-swing points npc={:?} player={:?}",
            npc_x.points, player_x.points
        ),
    )
}

fn parry_directions() -> Result<String, String> {
    const EYE: f32 = 50.0;
    let rows: [([f32; 3], bool, Met); 11] = [
        ([20.0, -20.0, 10.0], true, Met::Right),
        ([20.0, 20.0, 10.0], true, Met::Left),
        ([20.0, 2.0, 10.0], true, Met::Centre),
        ([20.0, -4.0, -10.0], true, Met::Right),
        ([20.0, -1.0, -10.0], true, Met::Centre),
        ([20.0, 4.0, -10.0], true, Met::Left),
        ([20.0, 1.0, -30.0], true, Met::LowLeft),
        ([20.0, 0.0, -30.0], true, Met::LowRight),
        ([-20.0, -1.0, 0.0], true, Met::Behind),
        ([-20.0, -1.0, 0.0], false, Met::Centre),
        ([-20.0, -20.0, 0.0], false, Met::Right),
    ];
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|&([x, y, height], behind, expected)| {
            let found = parry_met([0.0; 3], EYE, 0.0, [x, y, EYE + height], behind);
            (found != expected).then(|| {
                format!(
                    "A blow met at {x}, {y}, {height} returned {found:?}, expected {expected:?}."
                )
            })
        })
        .collect();
    check(
        wrong.is_empty(),
        match wrong.is_empty() {
            true => format!(
                "All {} meeting points matched their expected parry direction.",
                rows.len()
            ),
            false => wrong.join("; "),
        },
    )
}

/// Pressing or holding Throw Lightsaber from an unlit double-bladed saber in
/// low ready (`holds::LOWERED`) or `Sheath::Fight` ignites and launches the
/// throw immediately without entering a `DRAW`/`PUTAWAY` oscillation loop,
/// while insufficient Force points or an armor-barred throw never ignites or
/// spins the hilt.
fn saber_throw_from_low_ready_and_unlit() -> Result<String, String> {
    use sim_world::combat::fighter::Sheath;
    use sim_world::combat::spells::FORCE_POWER_LIGHT_SABER_THROW;
    use sim_world::hooks::MoveSite;
    use sim_world::input::{Command, buttons, holds};
    use sim_world::motion::{ActionMotion, Arms, MotionStepCtx, events};
    use sim_world::saber::{Kit, SaberRules, Style};

    let empty_world = collision::LevelBuilder::new().build();
    let anims = AnimTable::stand_in();
    let driver = crate::motion::ActionMotionDriver;
    let mut sheet = Sheet::dev_jedi();
    sheet.weapons[0] = Some(Weapon {
        delivery: Delivery::Saber(SaberShape::Staff),
        ..Weapon::UNARMED
    });
    sheet.powers.insert(FORCE_POWER_LIGHT_SABER_THROW);

    let run = |sheath: Sheath,
               lowered: bool,
               fp: i32,
               barred: bool,
               cost: Option<i32>,
               fight: bool,
               ticks: usize|
     -> (Fighter, MotionState, bool) {
        let mut kit = Kit::of(&sheet);
        kit.resolve_throw(barred, cost);
        let mut fighter = Fighter::fresh(10_000, 100);
        fighter.sheath = sheath;
        fighter.saber.on = false;
        fighter.saber.style = Some(Style::Staff);
        fighter.fp = fp;
        if fight {
            fighter.target = Some(SimId(2));
            fighter.combat_until = 60_000;
        }
        let mut ps = MotionState::standing([0.0; 3], 0.0);
        let mut rng = SimRng::new(1, 0);
        let hostile = |_: u32| false;
        let mut saw_draw_or_putaway = false;
        for step in 0..ticks {
            let mut cmd = Command {
                buttons: buttons::FORCE_POWER,
                holds: if lowered { holds::LOWERED } else { 0 },
                force: FORCE_POWER_LIGHT_SABER_THROW,
                ..Command::default()
            };
            let raw = cmd;
            let mut ctx = MotionStepCtx {
                ps: &mut ps,
                cmd: &mut cmd,
                raw,
                angles_before: [0; 3],
                animator: Animator {
                    table: &anims,
                    sent_legs: Anim::BOTH_STAND1,
                    sent_torso: Anim::BOTH_STAND1,
                },
                collision: &empty_world,
                rules: &::rules::DEFAULTS,
                time_ms: 1_000 + step as u64 * 16,
                ms: 16,
                seconds: 0.016,
                mins: [-15.0, -15.0, -24.0],
                maxs: [15.0, 15.0, 40.0],
            };
            let mut arms = Arms {
                fighter: &mut fighter,
                kit: &kit,
                player: true,
                keyed: true,
                others: &[],
                is_hostile: &hostile,
                rng: &mut rng,
                enemy: None,
                at_rest: false,
                drew: false,
                rules: SaberRules::DuelAdvanced,
                targeted: true,
                id: SimId(1),
                moves: MoveSite::none(),
                motion_out: None,
                action: Some(&driver),
            };
            driver.weapon_step(&mut ctx, &mut arms, false);
            if matches!(arms.fighter.saber.current_move, Move::DRAW | Move::PUTAWAY) {
                saw_draw_or_putaway = true;
            }
        }
        (fighter, ps, saw_draw_or_putaway)
    };

    // 1. Held across 20 ticks in low-ready with 27 FP (report 111028): ignites
    //    and launches throw without ever entering DRAW/PUTAWAY oscillation.
    let (held_f, held_ps, held_spun) = run(Sheath::Drawn, true, 2700, false, Some(20), false, 20);
    let held_ok = held_f.saber.on
        && held_f.saber.thrown.is_some()
        && held_ps.events & events::SABER_ON != 0
        && !held_spun;

    // 2. Single-tick tap from unlit Sheath::Fight with module cost 10 FP and 15 FP available.
    let (tap_f, tap_ps, tap_spun) = run(Sheath::Fight, false, 1500, false, Some(10), false, 1);
    let tap_ok = tap_f.saber.on
        && tap_f.saber.thrown.is_some()
        && tap_f.fp == 500
        && tap_ps.events & events::SABER_ON != 0
        && !tap_spun;

    // 2b. The same tap in a fight, where the blade would otherwise light with
    //     its draw flourish and the tap would be over before it ended.
    let (fight_f, _, fight_spun) = run(Sheath::Fight, false, 1500, false, Some(10), true, 1);
    let fight_ok = fight_f.saber.on && fight_f.saber.thrown.is_some() && !fight_spun;

    // 3. Insufficient FP in low-ready: never ignites or spins the hilt.
    let (low_fp_f, _, low_fp_spun) = run(Sheath::Drawn, true, 500, false, Some(20), false, 5);
    let low_fp_ok = !low_fp_f.saber.on && low_fp_f.saber.thrown.is_none() && !low_fp_spun;

    // 4. Armor-barred throw: never ignites or spins the hilt.
    let (barred_f, _, barred_spun) = run(Sheath::Drawn, true, 5000, true, Some(10), false, 5);
    let barred_ok = !barred_f.saber.on && barred_f.saber.thrown.is_none() && !barred_spun;

    // 5. Mid-PUTAWAY flourish in low-ready: cuts PUTAWAY cleanly (no stale
    //    PUTAWAY move left behind), ignites, and launches throw on tick 1.
    let putaway_ok = {
        let mut kit = Kit::of(&sheet);
        kit.resolve_throw(false, Some(20));
        let mut fighter = Fighter::fresh(10_000, 100);
        fighter.sheath = Sheath::Fight;
        fighter.saber.on = false;
        fighter.saber.style = Some(Style::Staff);
        fighter.saber.current_move = Move::PUTAWAY;
        fighter.weapon_wait_ms = 300;
        fighter.fp = 2700;
        let mut ps = MotionState::standing([0.0; 3], 0.0);
        ps.torso.timer = 300;
        let mut rng = SimRng::new(1, 0);
        let hostile = |_: u32| false;
        let mut cmd = Command {
            buttons: buttons::FORCE_POWER,
            holds: holds::LOWERED,
            force: FORCE_POWER_LIGHT_SABER_THROW,
            ..Command::default()
        };
        let raw = cmd;
        let mut ctx = MotionStepCtx {
            ps: &mut ps,
            cmd: &mut cmd,
            raw,
            angles_before: [0; 3],
            animator: Animator {
                table: &anims,
                sent_legs: Anim::BOTH_STAND1,
                sent_torso: Anim::BOTH_STAND1,
            },
            collision: &empty_world,
            rules: &::rules::DEFAULTS,
            time_ms: 1_000,
            ms: 16,
            seconds: 0.016,
            mins: [-15.0, -15.0, -24.0],
            maxs: [15.0, 15.0, 40.0],
        };
        let mut arms = Arms {
            fighter: &mut fighter,
            kit: &kit,
            player: true,
            keyed: true,
            others: &[],
            is_hostile: &hostile,
            rng: &mut rng,
            enemy: None,
            at_rest: false,
            drew: false,
            rules: SaberRules::DuelAdvanced,
            targeted: true,
            id: SimId(1),
            moves: MoveSite::none(),
            motion_out: None,
            action: Some(&driver),
        };
        driver.weapon_step(&mut ctx, &mut arms, false);
        fighter.saber.on
            && fighter.saber.thrown.is_some()
            && fighter.saber.current_move != Move::PUTAWAY
    };

    // 6. Active non-put-away weapon wait (e.g. roll/kick recovery): respects
    //    `weapon_wait_ms` and neither ignites nor throws early.
    let wait_ok = {
        let mut kit = Kit::of(&sheet);
        kit.resolve_throw(false, Some(20));
        let mut fighter = Fighter::fresh(10_000, 100);
        fighter.sheath = Sheath::Drawn;
        fighter.saber.on = false;
        fighter.saber.style = Some(Style::Staff);
        fighter.saber.current_move = Move::READY;
        fighter.weapon_wait_ms = 200;
        fighter.fp = 2700;
        let mut ps = MotionState::standing([0.0; 3], 0.0);
        let mut rng = SimRng::new(1, 0);
        let hostile = |_: u32| false;
        let mut cmd = Command {
            buttons: buttons::FORCE_POWER,
            holds: holds::LOWERED,
            force: FORCE_POWER_LIGHT_SABER_THROW,
            ..Command::default()
        };
        let raw = cmd;
        let mut ctx = MotionStepCtx {
            ps: &mut ps,
            cmd: &mut cmd,
            raw,
            angles_before: [0; 3],
            animator: Animator {
                table: &anims,
                sent_legs: Anim::BOTH_STAND1,
                sent_torso: Anim::BOTH_STAND1,
            },
            collision: &empty_world,
            rules: &::rules::DEFAULTS,
            time_ms: 1_000,
            ms: 16,
            seconds: 0.016,
            mins: [-15.0, -15.0, -24.0],
            maxs: [15.0, 15.0, 40.0],
        };
        let mut arms = Arms {
            fighter: &mut fighter,
            kit: &kit,
            player: true,
            keyed: true,
            others: &[],
            is_hostile: &hostile,
            rng: &mut rng,
            enemy: None,
            at_rest: false,
            drew: false,
            rules: SaberRules::DuelAdvanced,
            targeted: true,
            id: SimId(1),
            moves: MoveSite::none(),
            motion_out: None,
            action: Some(&driver),
        };
        driver.weapon_step(&mut ctx, &mut arms, false);
        !fighter.saber.on && fighter.saber.thrown.is_none()
    };

    check(
        held_ok && tap_ok && fight_ok && low_fp_ok && barred_ok && putaway_ok && wait_ok,
        format!(
            "held={held_ok} (on={} thrown={} spun={held_spun}), tap={tap_ok} (on={} thrown={} fp={} spun={tap_spun}), tap in a fight={fight_ok} (on={} thrown={} spun={fight_spun}), low_fp={low_fp_ok}, barred={barred_ok}, putaway={putaway_ok}, wait={wait_ok}",
            held_f.saber.on,
            held_f.saber.thrown.is_some(),
            tap_f.saber.on,
            tap_f.saber.thrown.is_some(),
            tap_f.fp,
            fight_f.saber.on,
            fight_f.saber.thrown.is_some(),
        ),
    )
}
