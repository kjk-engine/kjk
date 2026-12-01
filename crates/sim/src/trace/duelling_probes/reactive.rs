//! The probes of the Advanced - Reactive Guard rules (`kjk sim probes
//! --only duelling`, `SaberRules::DuelReactive`).
//!
//! Seat 1 is a player's character with a lightsaber. Seat 0 stands far
//! away and does nothing, so no blow ever reaches seat 1. Each fight first
//! lights both blades and lets them settle, then plays seat 1's keys.
//!
//! Under the Reactive Guard rules, a press of block opens the perfect block
//! window. The window closes after its time, and the block held on is an
//! ordinary block. The press that made no perfect block costs
//! `perfect::MISS_COST` Stamina. A press of attack while block is held opens
//! the window again. Under the Advanced rules a press of block opens no
//! window.
//!
//! A swing that winds up is cancelled into a block when block is held, and
//! the cancel costs `costs::SWING` Stamina. Under the Advanced rules the
//! same keys let the swing go on into its attack. A swing whose attack has
//! begun holds no block through its attack and its return. The block that
//! follows is ordinary, since block was held down, not pressed. A
//! transition between chained attacks holds no block for as long as the
//! first attack's return would have lasted. After that it may be cancelled.

use super::super::duels::play;
use crate::Seat;
use crate::combat::saber::duel::exchange::Guard;
use crate::combat::{Fighter, Outcome};
use crate::probe::{Checks, check};
use crate::snapshot::Snapshot;
use rules::duel::{costs, perfect, reactive};

pub(super) fn probes() -> Checks {
    vec![
        (
            "reactive_block_press_opens_window",
            press_opens("reactive-guard", true),
        ),
        (
            "advanced_block_press_opens_no_window",
            press_opens("advanced", false),
        ),
        ("reactive_window_ends_in_ordinary_block", window_ends()),
        (
            "reactive_attack_press_opens_window_again",
            attack_press_reopens(),
        ),
        (
            "reactive_wind_up_cancelled_into_block",
            wind_up("reactive-guard", true),
        ),
        ("advanced_wind_up_not_cancelled", wind_up("advanced", false)),
        ("reactive_cancel_shows_forward_pose", cancel_pose()),
        ("reactive_repeated_presses_halve_window", repeated_presses()),
        (
            "reactive_repeated_attack_clicks_halve_window",
            attack_presses(),
        ),
        ("reactive_perfect_block_forgets_presses", perfect_forgets()),
        ("reactive_attack_and_return_not_cancelled", committed()),
        ("reactive_transition_end_lag_not_cancelled", transition()),
    ]
}

/// The steps that light both blades and let them settle before seat 1's
/// keys.
const SETTLE: usize = 200;

/// The steps seat 1 holds its keys after a swing's first key. The made-up
/// skeleton's animations last up to about 2.6 s each (`duels::duel_anims`),
/// so this is long enough for a swing's start, attack and return to end.
const HOLD: usize = 1000;

/// The sim's step (ms).
const STEP_MS: u64 = 8;

/// The fight under `rules`, with seat 1 playing `keys` after `SETTLE`
/// steps. `ticks[SETTLE]` is the state after the first step of `keys`.
fn fight(rules: &str, keys: &str) -> Result<Vec<Snapshot>, String> {
    let text = format!(
        "scenario probe\nrules {rules}\nseed 7\n\
         fighter 0 medium x=0 hp=40000\n\
         fighter 1 medium x=400 yaw=180 defence=2 tiers=2 fp=100 hp=40000\n\
         sheet 1 level=20\nbegin\ntick 1 b1=attack\ntick {}\n{keys}\n",
        SETTLE - 1
    );
    let ticks = play(&text)?;
    if ticks.len() <= SETTLE {
        return Err(format!("the fight played only {} steps", ticks.len()));
    }
    Ok(ticks)
}

/// Seat 1's fighter in `snapshot`.
fn seat(snapshot: &Snapshot) -> Option<Fighter> {
    snapshot.own(Seat(1)).and_then(|entity| entity.fighter)
}

/// Seat 1's fighter on every step from `from` on, with the step's time.
fn seat_from(ticks: &[Snapshot], from: usize) -> Vec<(u64, Fighter)> {
    (ticks[from..].iter())
        .filter_map(|t| seat(t).map(|f| (t.time_ms, f)))
        .collect()
}

/// Seat 1's moves on `seat`'s steps, each with how many steps it lasted,
/// and `+block` where it held a block for all of them: what a failed check
/// shows of the swing.
fn timeline(seat: &[(u64, Fighter)]) -> String {
    let mut runs: Vec<(String, usize, bool)> = Vec::new();
    for (_, f) in seat {
        let name = format!("{:?}", f.saber.current_move);
        let blocked = f.saber.duel.block_held;
        match runs.last_mut() {
            Some((last, steps, held)) if *last == name => {
                *steps += 1;
                *held &= blocked;
            }
            _ => runs.push((name, 1, blocked)),
        }
    }
    (runs.iter())
        .map(|(name, steps, held)| {
            let block = if *held { "+block" } else { "" };
            format!("{name}x{steps}{block}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Seat 1's Stamina just before its keys begin.
fn points_before(ticks: &[Snapshot]) -> Result<i32, String> {
    seat(&ticks[SETTLE - 1])
        .map(|f| i32::from(f.saber.duel.points))
        .ok_or_else(|| "seat 1 has no fighter".into())
}

/// Seat 1 presses block and holds it for 5 steps. Under the Reactive Guard
/// rules the press opens the window, under the Advanced rules it does not.
fn press_opens(rules: &str, opens: bool) -> Result<String, String> {
    let ticks = fight(rules, "tick 5 h1=block")?;
    let seat = seat_from(&ticks, SETTLE);
    let (now, first) = *seat.first().ok_or("seat 1 has no fighter")?;
    let open = first.saber.duel.perfect_until > now;
    let held = seat.iter().all(|(_, f)| f.saber.duel.block_held);
    check(
        held && open == opens,
        format!(
            "under {rules}, at {now} ms seat 1 blocks {held}, and the window runs until {} ms, \
             open {open}, expected {opens}",
            first.saber.duel.perfect_until
        ),
    )
}

/// Seat 1 presses block and holds it for 100 steps, longer than any window.
/// The window closes, the block goes on as an ordinary block, and the press
/// costs `perfect::MISS_COST` Stamina.
fn window_ends() -> Result<String, String> {
    let ticks = fight("reactive-guard", "tick 100 h1=block")?;
    let from = points_before(&ticks)?;
    let seat = seat_from(&ticks, SETTLE);
    let (now, last) = *seat.last().ok_or("seat 1 has no fighter")?;
    let to = (seat.iter())
        .map(|(_, f)| i32::from(f.saber.duel.points))
        .min()
        .unwrap_or(from);
    let guard = last.saber.duel.guard(now);
    check(
        guard == Guard::Held && from - to == perfect::MISS_COST,
        format!(
            "after 100 steps of block, seat 1's guard is {guard:?}, expected Held; its \
             Stamina went from {from} to {to}, a cost of {}, expected {}",
            from - to,
            perfect::MISS_COST
        ),
    )
}

/// Seat 1 holds block for 100 steps, then presses attack once. The press
/// opens the window again.
fn attack_press_reopens() -> Result<String, String> {
    let ticks = fight(
        "reactive-guard",
        "tick 100 h1=block\ntick 1 h1=block b1=attack\ntick 2 h1=block",
    )?;
    let seat = seat_from(&ticks, SETTLE + 100);
    let (now, pressed) = *seat.first().ok_or("seat 1 has no fighter")?;
    let duel = pressed.saber.duel;
    check(
        duel.guard(now) == Guard::Perfect,
        format!(
            "at the press of attack, at {now} ms, the window runs until {} ms and the guard is \
             {:?}, expected Perfect",
            duel.perfect_until,
            duel.guard(now)
        ),
    )
}

/// Seat 1 presses attack for one step, which starts a swing's wind-up, and
/// then holds block for `HOLD` steps. Under the Reactive Guard rules the wind-up
/// is cancelled into a block on the first step of block, the attack never
/// begins, and the cancel costs `costs::SWING` Stamina. Under the Advanced
/// rules the swing goes on into its attack.
fn wind_up(rules: &str, cancels: bool) -> Result<String, String> {
    let ticks = fight(rules, &format!("tick 1 b1=attack\ntick {HOLD} h1=block"))?;
    let from = points_before(&ticks)?;
    let seat = seat_from(&ticks, SETTLE);
    let (_, swung) = *seat.first().ok_or("seat 1 has no fighter")?;
    let started = swung.saber.current_move;
    if !started.start() {
        return Err(format!(
            "seat 1's press of attack began {started:?}, not a wind-up"
        ));
    }
    let (_, blocked) = *seat.get(1).ok_or("seat 1 has no fighter")?;
    let attacked = seat.iter().any(|(_, f)| f.saber.current_move.attack());
    let cancelled = blocked.saber.duel.block_held && !blocked.saber.current_move.start();
    let cost = from - i32::from(blocked.saber.duel.points);
    let right = if cancels {
        cancelled && !attacked && cost == costs::SWING
    } else {
        !cancelled && attacked
    };
    check(
        right,
        format!(
            "under {rules}, seat 1 began {started:?}, then on the first step of block plays {:?} \
             and blocks {}, and reaches an attack {attacked}; the cancel cost {cost} Stamina \
             (expected cancelled {cancels}, and a cost of {} when cancelled); moves {}",
            blocked.saber.current_move,
            blocked.saber.duel.block_held,
            costs::SWING,
            timeline(&seat)
        ),
    )
}

/// Seat 1 presses block three times, each 3 steps (24 ms) after the one
/// before, then waits 80 steps (640 ms) and presses block once more. The
/// first press opens a window of normal length. The second and third are
/// repeated presses (`reactive::REPEAT_MS`), and each opens a window
/// `reactive::REPEAT_PERCENT` as long as the one before it. The last press
/// comes after a longer gap, and opens a window of normal length again.
fn repeated_presses() -> Result<String, String> {
    let ticks = fight(
        "reactive-guard",
        "tick 1 h1=block\ntick 2\ntick 1 h1=block\ntick 2\ntick 1 h1=block\ntick 80\n\
         tick 1 h1=block",
    )?;
    four_windows(&ticks, [0, 3, 6, 87], "presses of block")
}

/// Seat 1 holds block for 100 steps, then clicks attack three times, each
/// 3 steps after the one before, then waits 80 steps and clicks attack
/// once more. A press of attack while holding block counts as a press as a
/// press of block does: the windows are of normal length, then
/// `reactive::REPEAT_PERCENT` of the one before twice, then of normal
/// length again after the longer gap. The first click comes long after the
/// press of block that began the block, so it is not a repeated press.
fn attack_presses() -> Result<String, String> {
    let ticks = fight(
        "reactive-guard",
        "tick 100 h1=block\ntick 1 h1=block b1=attack\ntick 2 h1=block\n\
         tick 1 h1=block b1=attack\ntick 2 h1=block\ntick 1 h1=block b1=attack\n\
         tick 80 h1=block\ntick 1 h1=block b1=attack",
    )?;
    four_windows(&ticks, [100, 103, 106, 187], "clicks of attack")
}

/// The windows the presses on `steps` (after `SETTLE`) of `ticks` opened:
/// the first of normal length, the second and third each
/// `reactive::REPEAT_PERCENT` of the one before, and the last of normal
/// length again.
fn four_windows(ticks: &[Snapshot], steps: [usize; 4], what: &str) -> Result<String, String> {
    let window_at = |step: usize| {
        let snapshot = ticks.get(SETTLE + step)?;
        let f = seat(snapshot)?;
        Some(f.saber.duel.perfect_until.saturating_sub(snapshot.time_ms))
    };
    let windows: Vec<u64> = steps.iter().filter_map(|&at| window_at(at)).collect();
    let [first, second, third, after] = windows[..] else {
        return Err(format!("only {} of the 4 {what} were seen", windows.len()));
    };
    let shorter = |window: u64| window * reactive::REPEAT_PERCENT / 100;
    check(
        first > 0 && second == shorter(first) && third == shorter(second) && after == first,
        format!(
            "the windows of the four {what} lasted {first}, {second}, {third} and {after} ms \
             (expected {first}, {}, {} and {first})",
            shorter(first),
            shorter(shorter(first))
        ),
    )
}

/// Seat 0 stands close to seat 1 and swings at it, and seat 1 holds block.
/// A first fight finds the step on which seat 0's first blow meets seat 1's
/// block. The fight is then played again. This time seat 1 lets go of block
/// for a step and presses it again, 20 and 10 steps before the blow, and
/// clicks attack 3 steps before it. The click is the third press in a row,
/// so it opens a window a quarter as long as normal (two repeated presses),
/// which still covers the blow. On the step of the perfect block, the
/// repeated presses are forgotten: none is counted, and no earlier press is
/// kept.
fn perfect_forgets() -> Result<String, String> {
    let hold = "h1=block s1=0 s0=1 b0=attack r0=-1";
    let tap = "s1=0 s0=1 b0=attack r0=-1";
    let close = |keys: String| {
        format!(
            "scenario probe\nrules reactive-guard\nseed 7\n\
             fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=40000\n\
             fighter 1 medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=40000\n\
             sheet 1 level=20\nbegin\ntick 1 b0=attack b1=attack\ntick {}\n{keys}",
            SETTLE - 1
        )
    };
    let held = play(&close(format!("tick 300 {hold}\n")))?;
    let parried = |f: &Fighter| f.newest().any(|event| event.result == Outcome::Parried);
    let blow = (seat_from(&held, SETTLE).iter())
        .position(|(_, f)| parried(f))
        .ok_or("seat 0's blow never met seat 1's held block")?;
    if blow < 22 {
        return Err(format!(
            "seat 0's first blow came {blow} steps in, too soon to press before"
        ));
    }
    let ticks = play(&close(format!(
        "tick {} {hold}\ntick 1 {tap}\ntick 9 {hold}\ntick 1 {tap}\ntick 7 {hold}\n\
         tick 1 {hold} b1=attack\ntick 60 {hold}\n",
        blow - 21
    )))?;
    let seat = seat_from(&ticks, SETTLE);
    let click = seat.get(blow - 3).map(|&(at, f)| {
        let duel = f.saber.duel;
        (duel.repeats, duel.perfect_until.saturating_sub(at))
    });
    let perfect = seat.iter().find(|(_, f)| f.saber.duel.perfect_at != 0);
    let Some(&(at, f)) = perfect else {
        return Err(format!(
            "seat 1 made no perfect block; at the click (repeated presses, window ms) {click:?}"
        ));
    };
    let duel = f.saber.duel;
    check(
        click.is_some_and(|(repeats, _)| repeats == 2)
            && duel.repeats == 0
            && duel.block_pressed_at == 0,
        format!(
            "at the click of attack, seat 1 had (repeated presses, window ms) {click:?}, expected \
             2 repeated presses; at its perfect block, at {at} ms, it has {} repeated presses and \
             its last press is kept at {} (expected 0 and 0)",
            duel.repeats, duel.block_pressed_at
        ),
    )
}

/// Seat 1 cancels a wind-up into a block, as `wind_up` does, and holds
/// block for 20 steps while walking forward. The block shows the forward
/// perfect block pose (`Duel::from_cancel`) on every one of those steps.
/// Seat 1 then lets go of block for 5 steps and presses it again. That
/// block began with a press, not a cancel, so it shows the ordinary pose.
fn cancel_pose() -> Result<String, String> {
    let ticks = fight(
        "reactive-guard",
        "tick 1 b1=attack\ntick 20 h1=block f1=1\ntick 5\ntick 5 h1=block f1=1",
    )?;
    let seat = seat_from(&ticks, SETTLE);
    let flagged = |range: std::ops::Range<usize>| {
        (seat.get(range).unwrap_or_default().iter())
            .map(|(_, f)| f.saber.duel.block_held && f.saber.duel.from_cancel)
            .collect::<Vec<_>>()
    };
    let cancelled = flagged(1..21);
    let pressed = flagged(26..31);
    let right = cancelled.len() == 20
        && cancelled.iter().all(|&on| on)
        && pressed.len() == 5
        && pressed.iter().all(|&on| !on);
    check(
        right,
        format!(
            "after the cancel, the forward pose shows on {} of 20 steps; after a new press of \
             block, on {} of {} steps (expected 0); moves {}",
            cancelled.iter().filter(|&&on| on).count(),
            pressed.iter().filter(|&&on| on).count(),
            pressed.len(),
            timeline(&seat)
        ),
    )
}

/// How many steps seat 1 must hold `keys`, after the fight settles and the
/// `before_steps` steps of `before` have played, so that the first step on
/// which `reached` holds of its move is the last step `keys` are held,
/// under the Reactive Guard rules.
fn steps_until(
    before: &str,
    before_steps: usize,
    keys: &str,
    reached: fn(crate::combat::saber::Move) -> bool,
) -> Result<usize, String> {
    let ticks = fight(
        "reactive-guard",
        &format!("{before}tick {} {keys}", 2 * HOLD),
    )?;
    let seat = seat_from(&ticks, SETTLE + before_steps);
    (seat.iter())
        .position(|(_, f)| reached(f.saber.current_move))
        .map(|at| at + 1)
        .ok_or_else(|| {
            format!(
                "seat 1's swing never reached the move looked for; moves {}",
                timeline(&seat)
            )
        })
}

/// Seat 1 holds attack until its swing's attack begins, then lets go of
/// attack and holds block. It holds no block through the attack and the
/// return, which play in full. The block that follows is ordinary: no
/// window opens, because block was held down through the swing.
fn committed() -> Result<String, String> {
    let held = steps_until("", 0, "b1=attack", |mv| mv.pure_attack())?;
    let ticks = fight(
        "reactive-guard",
        &format!("tick {held} b1=attack\ntick {HOLD} h1=block"),
    )?;
    let seat = seat_from(&ticks, SETTLE + held - 1);
    let swinging = |f: &Fighter| f.saber.current_move.attack() || f.saber.current_move.ret();
    let returned = seat.iter().any(|(_, f)| f.saber.current_move.ret());
    let blocked_in_swing = (seat.iter()).any(|(_, f)| swinging(f) && f.saber.duel.block_held);
    let blocked_after = seat.last().is_some_and(|(_, f)| f.saber.duel.block_held);
    let window = seat.iter().any(|(_, f)| f.saber.duel.perfect_until != 0);
    check(
        returned && !blocked_in_swing && blocked_after && !window,
        format!(
            "after its attack began, seat 1 played its return {returned}, blocked during the \
             attack or return {blocked_in_swing}, blocked once the swing was over \
             {blocked_after}, and had a window open {window} (expected true, false, true, false); \
             attack held {held} steps; moves {}",
            timeline(&seat)
        ),
    )
}

/// The keys seat 1 holds with attack, once its first attack has begun, to
/// chain its next attack from another side. Each gives another transition,
/// and the made-up skeleton gives each transition its own length, so that
/// some are shorter than the return they stand in for and some longer.
const CHAINS: [&str; 8] = [
    "r1=1",
    "r1=-1",
    "f1=1",
    "f1=-1",
    "f1=1 r1=1",
    "f1=1 r1=-1",
    "f1=-1 r1=1",
    "f1=-1 r1=-1",
];

/// Seat 1's chained attacks' transitions, with block held from each
/// transition's first step. Each chain is made by holding attack with one
/// of `CHAINS`' keys once the first attack has begun. The keys may change
/// which attack plays before the transition, so each chain's end lag is
/// measured on its own (`end_lag`). A transition holds no block for as long
/// as that return lasts, and is cancelled into a block within two steps
/// after that, if it lasts so long. A transition shorter than the return is
/// never cancelled. Keys that make no transition are skipped. At least one
/// transition must last long enough to be cancelled, so that both cases are
/// seen.
fn transition() -> Result<String, String> {
    let attack = steps_until("", 0, "b1=attack", |mv| mv.pure_attack())?;
    let first = format!("tick {attack} b1=attack\n");
    let mut seen = Vec::new();
    let (mut all_right, mut any_cancelled) = (true, false);
    for keys in CHAINS {
        let chain = format!("b1=attack {keys}");
        let Ok(chained) = steps_until(&first, attack, &chain, |mv| mv.transition()) else {
            seen.push(format!("[{keys}] no transition"));
            continue;
        };
        let (end_lag, returned) = end_lag(&first, attack, &chain, chained)?;
        let (right, cancelled, told) = chained_block(&first, attack, &chain, chained, end_lag)?;
        all_right &= right;
        any_cancelled |= cancelled;
        seen.push(format!(
            "[{keys}] the return lasts {end_lag} ms ({returned}); {told}"
        ));
    }
    check(
        all_right && any_cancelled,
        format!(
            "every transition right {all_right}, one cancelled {any_cancelled}: {}",
            seen.join("; ")
        ),
    )
}

/// How long the return of the attack before a chain's transition lasts
/// (ms). Seat 1 plays `first`, then holds `chain` until the step before its
/// transition would begin, while the attack before it still plays. It then
/// lets go of every key, so that the attack ends in its own return, which
/// is the return the transition stands in for.
fn end_lag(
    first: &str,
    attack: usize,
    chain: &str,
    chained: usize,
) -> Result<(u64, String), String> {
    if chained < 2 {
        return Err(format!(
            "[{chain}] the transition began on the chain's first step"
        ));
    }
    let ticks = fight(
        "reactive-guard",
        &format!("{first}tick {} {chain}\ntick {HOLD}", chained - 1),
    )?;
    let seat = seat_from(&ticks, SETTLE + attack + chained - 2);
    if !seat
        .first()
        .is_some_and(|(_, f)| f.saber.current_move.pure_attack())
    {
        return Err(format!(
            "[{chain}] no attack plays on the step before the transition; moves {}",
            timeline(&seat)
        ));
    }
    let returns = (seat.iter())
        .filter(|(_, f)| f.saber.current_move.ret())
        .count() as u64;
    if returns == 0 {
        return Err(format!(
            "[{chain}] the attack before the transition played no return; moves {}",
            timeline(&seat)
        ));
    }
    let played = seat.len().min(
        seat.iter()
            .position(|(_, f)| f.saber.current_move.ret())
            .unwrap_or(0)
            + returns as usize
            + 1,
    );
    Ok((returns * STEP_MS, timeline(&seat[..played])))
}

/// One chain of `transition`: seat 1 plays `first` (its first attack), then
/// holds `chain` for `chained` steps, until its transition begins, then
/// holds block alone. Whether the transition did what it must, whether it
/// was cancelled, and what was seen.
fn chained_block(
    first: &str,
    attack: usize,
    chain: &str,
    chained: usize,
    end_lag: u64,
) -> Result<(bool, bool, String), String> {
    let ticks = fight(
        "reactive-guard",
        &format!("{first}tick {chained} {chain}\ntick {HOLD} h1=block"),
    )?;
    let seat = seat_from(&ticks, SETTLE + attack + chained - 1);
    let in_transition = (seat.iter())
        .take_while(|(_, f)| f.saber.current_move.transition())
        .count() as u64;
    let after = seat.get(in_transition as usize).map(|(_, f)| *f);
    let Some(after) = after else {
        return Err("the transition never ended".into());
    };
    let lasted = in_transition * STEP_MS;
    let blocked_in_lag = (seat.iter())
        .take(in_transition as usize)
        .any(|(_, f)| f.saber.duel.block_held);
    let cancelled = after.saber.duel.block_held && !after.saber.current_move.attack();
    let right = !blocked_in_lag
        && if cancelled {
            lasted + STEP_MS >= end_lag && lasted <= end_lag + 2 * STEP_MS
        } else {
            after.saber.current_move.attack() && lasted < end_lag + 2 * STEP_MS
        };
    let told = format!(
        "the transition lasted {lasted} ms, then {:?}, cancelled {cancelled}, blocked during \
         it {blocked_in_lag}, right {right}; moves {}",
        after.saber.current_move,
        timeline(&seat[..seat.len().min(in_transition as usize + 2)])
    );
    Ok((right, cancelled, told))
}
